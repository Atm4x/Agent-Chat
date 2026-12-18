"""Synthetic Windows relay checks. Uses local OpenSSL only for ephemeral fixtures."""
import base64
import copy
import hashlib
import json
import pathlib
import subprocess
import sys
import tempfile
import time
import uuid

sha = lambda v: hashlib.sha256(v).digest()
b64 = lambda v: base64.urlsafe_b64encode(v).rstrip(b"=").decode()
compact = lambda v: json.dumps(v, ensure_ascii=False, separators=(",", ":")).encode()
DEVICE_DOMAIN = b"agent-chat/pool/device-message-authorization/v2\0"
MESSAGE_DOMAIN = b"agent-chat/managed-owner-message/v1\0"


def fixture(openssl, directory, algorithm, old=False):
    key, ed, message = [directory / n for n in ("hello.pem", "ed.pem", "signed.bin")]
    def ssl(*args):
        return subprocess.check_output([openssl, *map(str, args)], stderr=subprocess.DEVNULL, timeout=15)

    if algorithm == "es256":
        ssl("genpkey", "-algorithm", "EC", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-out", key)
        public = b64(ssl("pkey", "-in", key, "-pubout", "-outform", "DER")[-65:])
    else:
        ssl("genpkey", "-algorithm", "RSA", "-pkeyopt", "rsa_keygen_bits:2048",
            "-pkeyopt", "rsa_keygen_pubexp:65537", "-out", key)
        modulus = ssl("rsa", "-in", key, "-noout", "-modulus").split(b"=", 1)[1].strip()
        public = f"rs256:{b64(bytes.fromhex(modulus.decode()))}.{b64(bytes([1, 0, 1]))}"
    ssl("genpkey", "-algorithm", "ED25519", "-out", ed)
    verkey = b64(ssl("pkey", "-in", ed, "-pubout", "-outform", "DER")[-32:])

    device, instance, run, chat, assignment = [str(uuid.uuid4()) for _ in range(5)]
    now = int(time.time()) - (7200 if old else 0)
    pin = dict(device_id=device, credential_id=b64(b"synthetic-relay"), public_key=public)
    fingerprint = b64(sha(compact(pin)))
    auth = dict(device_id=device, instance_id=instance, fingerprint=fingerprint,
                message_public_key=verkey, challenge_nonce=b64(bytes(range(32))),
                expires_at=now+120, lease_expires_at=now+3600)
    data = sha(b"agent-chat.local") + bytes([5, 0, 0, 0, 0])
    client = compact(dict(type="webauthn.get", challenge=b64(sha(DEVICE_DOMAIN+compact(auth))),
        origin="https://agent-chat.local", crossOrigin=False))
    message.write_bytes(data+sha(client))
    assertion = dict(credential_id=pin["credential_id"], authenticator_data=b64(data),
        client_data_json=b64(client), signature=b64(ssl("dgst", "-sha256", "-sign", key, message)))
    scope = dict(chat_id=chat, run_id=run, recipient_role="worker", assignment_id=assignment,
        message_id=2, revision=3, project_sha256=None, execution_epoch=0, project_write_epoch=0)
    payload = dict(text="Synthetic receipt\nUnicode: \u043f\u0440\u0438\u0432\u0435\u0442", attachments=[],
        question_answer=None, image=None)
    digest = b64(sha(compact(payload)))
    body = dict(version=1, owner="owner", device_id=device, app_instance_id=instance,
        authorization_id=auth["challenge_nonce"], scope=scope, message_sha256=digest,
        signed_at=now, expires_at=now+3600)
    message.write_bytes(MESSAGE_DOMAIN+compact(body))
    signature = b64(ssl("pkeyutl", "-sign", "-rawin", "-inkey", ed, "-in", message))
    route = dict(device_id=device, app_instance_id=instance, run_id=run, chat_id=chat,
        assignment_id=assignment, recipient_role="worker")
    env = dict(route=route, message_id=2, revision=3, replay_after=dict(message_id=0, revision=0),
        payload=payload, proof=dict(verification="signed", current_owner_message=True,
            delegation=dict(authorization=auth, pin=pin, assertion=assertion),
            receipt=dict(body=body, signature=signature)))
    return fingerprint, digest, env


def run(helper, binary, binary_digest, fingerprint, payload_digest, envelope, expected, success, writer):
    options = dict(expected["route"], message_id=expected["message_id"], revision=expected["revision"],
        after_message_id=expected["replay_after"]["message_id"],
        after_revision=expected["replay_after"]["revision"], fingerprint=fingerprint,
        payload_sha256=payload_digest, verifier=binary, verifier_sha256=binary_digest)
    cmd = [sys.executable, "-B", str(helper)]
    for key, value in options.items():
        cmd.extend(["--"+key.replace("_", "-"), str(value)])
    with subprocess.Popen(cmd, stdout=subprocess.PIPE, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL) as child:
        readiness = json.loads(child.stdout.readline())
        nonce = readiness["nonce"]
        if writer:
            # This compiled adapter receives only *synthetic* test input.
            subprocess.run([writer, nonce], input=compact(envelope), capture_output=True, check=True, timeout=10)
        else:
            with open(r"\\.\pipe\agentchat-owner-verify-" + nonce, "wb", buffering=0) as stream:
                stream.write(compact(envelope))
        out, err = child.communicate(timeout=10)
        assert err == b""
        assert json.loads(out) == {"origin_verified": success}, out
        assert child.returncode == (0 if success else 1)


def main(binary, openssl, writer=None):
    helper = pathlib.Path(__file__).parent.parent / "tools" / "verify_owner_receipt_pipe.py"
    binary_digest = hashlib.file_digest(open(binary, "rb"), "sha256").hexdigest()
    version = subprocess.check_output([binary, "--version"], text=True, timeout=10).strip()
    if version not in ("agent-chat-managed-owner-verifier/2", "agent-chat-managed-owner-verifier/3"):
        raise ValueError(f"Unsupported test verifier version: {version}")
    algorithms = ("es256", "rs256") if version.endswith("/3") else ("es256",)
    with tempfile.TemporaryDirectory(prefix="agentchat-relay-fixture-") as directory:
        for alg in algorithms:
            fingerprint, digest, exact = fixture(openssl, pathlib.Path(directory), alg)
            def test(candidate, ok=False, expected=exact, pinned=fingerprint):
                run(helper, binary, binary_digest, pinned, digest, candidate, expected, ok, writer)
            test(exact, True)
            test(exact, pinned=b64(bytes(32)))  # Wrong independent pin.
            changed = copy.deepcopy(exact)
            changed["payload"]["text"] += " modified"
            test(changed)
            wrong = copy.deepcopy(exact)
            wrong["route"]["assignment_id"] = "different assignment"
            test(wrong)  # Helper rejects different observed route.
            test(wrong, expected=wrong)  # Verifier rejects a route inconsistent with the signed scope.
            replay = copy.deepcopy(exact)
            replay["replay_after"] = {"message_id": 2, "revision": 3}
            test(replay)
            stale_pin, stale_digest, stale = fixture(openssl, pathlib.Path(directory), alg, old=True)
            run(helper, binary, binary_digest, stale_pin, stale_digest, stale, stale, False, writer)
            print(f"{alg}: 1 valid, 6 rejected (pin, payload, route x2, replay, expiry)")


if __name__ == "__main__":
    main(*sys.argv[1:])
