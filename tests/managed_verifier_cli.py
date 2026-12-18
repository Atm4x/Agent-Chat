"""Offline CLI cross-check on a fresh synthetic no-project receipt."""
import copy
import json
import pathlib
import subprocess
import sys
import time
import uuid
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, padding, rsa
from verify_external_identity import b64, compact, ORIGIN, PURPOSE, RP, sha, verify
from verify_owner_messages import DEVICE_DOMAIN, MANAGED_DOMAIN, VerifiedManagedOwner

def hello_fixture(algorithm):
    if algorithm == 'rs256':
        hello = rsa.generate_private_key(public_exponent=65537, key_size=2048)
        numbers = hello.public_key().public_numbers()
        public_key = f"rs256:{b64(numbers.n.to_bytes(256, 'big'))}.{b64(numbers.e.to_bytes(3, 'big'))}"
        def sign(message): return hello.sign(message, padding.PKCS1v15(), hashes.SHA256())
    else:
        assert algorithm == 'es256'
        hello = ec.generate_private_key(ec.SECP256R1())
        public_key = b64(hello.public_key().public_bytes(serialization.Encoding.X962,serialization.PublicFormat.UncompressedPoint))
        def sign(message): return hello.sign(message, ec.ECDSA(hashes.SHA256()))
    return public_key, sign

def fixture(algorithm='es256'):
    identifier=lambda: str(uuid.uuid4())
    now=int(time.time())
    device, instance, run, chat, assignment=[identifier() for _ in range(5)]
    authorization_id=b64(bytes(range(32)))
    public_key, sign = hello_fixture(algorithm)
    ephemeral=ed25519.Ed25519PrivateKey.generate()
    pin=dict(device_id=device, credential_id=b64(b"synthetic-token-free-fixture"), public_key=public_key)
    fingerprint=b64(sha(compact(pin)))
    auth=dict(device_id=device, instance_id=instance, fingerprint=fingerprint,
              message_public_key=b64(ephemeral.public_key().public_bytes(serialization.Encoding.Raw,serialization.PublicFormat.Raw)),
              challenge_nonce=authorization_id, expires_at=now+120, lease_expires_at=now+3600)
    client=compact(dict(type="webauthn.get",challenge=b64(sha(DEVICE_DOMAIN+compact(auth))),origin=ORIGIN,crossOrigin=False))
    data=sha(RP.encode())+bytes([5,0,0,0,0])
    assertion=dict(credential_id=pin["credential_id"],authenticator_data=b64(data),
                   client_data_json=b64(client),signature=b64(sign(data+sha(client))))
    scope=dict(chat_id=chat,run_id=run,recipient_role="worker",assignment_id=assignment,message_id=2,revision=3,
               project_sha256=None,execution_epoch=0,project_write_epoch=0)
    payload=dict(text="No project. Точные байты.\n",attachments=[],question_answer=None,image=None)
    body=dict(version=1,owner="owner",device_id=device,app_instance_id=instance,authorization_id=authorization_id,
              scope=scope,message_sha256=b64(sha(compact(payload))),signed_at=now,expires_at=now+3600)
    proof=dict(verification="signed",current_owner_message=False,
               delegation=dict(authorization=auth,pin=pin,assertion=assertion),
               receipt=dict(body=body,signature=b64(ephemeral.sign(MANAGED_DOMAIN+compact(body)))))
    route=dict(device_id=device,app_instance_id=instance,run_id=run,chat_id=chat,assignment_id=assignment,recipient_role="worker")
    return fingerprint,dict(route=route,message_id=2,revision=3,replay_after=dict(message_id=0,revision=0),payload=payload,proof=proof)

def check(binary, algorithm):
    pin, data=fixture(algorithm)
    assert VerifiedManagedOwner(pinned_fingerprint=pin,**data["route"]).verify_message(
        data["message_id"],data["payload"]["text"].encode(),data["proof"])["project_sha256"] is None
    def run(obj, fingerprint=pin):
        # The executable starts with no project cwd; no local input files,
        # MCP, fixture data or Python imports are supplied to its process.
        return subprocess.run([str(binary),"verify-owner",fingerprint],cwd=binary.parent,
                              input=compact(obj),capture_output=True,timeout=10)
    r=run(data)
    assert r.returncode==0,r.stderr
    report=json.loads(r.stdout)
    assert report == dict(origin_verified=True, verifier="agent-chat-managed-owner-verifier/3",
                          message_id=data["message_id"], revision=data["revision"],
                          scope=data["proof"]["receipt"]["body"]["scope"])
    assert report["scope"]["project_sha256"] is None
    def reject(obj, reason, fingerprint=pin):
        result=run(obj,fingerprint)
        assert result.returncode==1 and not result.stdout and reason in result.stderr, result.stderr
    changed=copy.deepcopy(data);changed["payload"]["text"]=changed["payload"]["text"].rstrip("\n")
    reject(changed,b"payload")
    forged=copy.deepcopy(data);forged["proof"]["receipt"]["signature"]=b64(bytes(64))
    reject(forged,b"detached")
    wrong=copy.deepcopy(data);wrong["route"]["assignment_id"]="different assignment"
    reject(wrong,b"route/revision")
    duplicated=copy.deepcopy(data);duplicated["replay_after"]=dict(message_id=2,revision=3)
    reject(duplicated,b"already seen")
    reject(data,b"pinned owner",b64(bytes(32)))
    bad_hello=copy.deepcopy(data);bad_hello["proof"]["delegation"]["assertion"]["signature"]=b64(bytes(256))
    reject(bad_hello,b"owner signature")
    wrong_credential=copy.deepcopy(data);wrong_credential["proof"]["delegation"]["assertion"]["credential_id"]=b64(b"other")
    reject(wrong_credential,b"Credential differs")
    for flags in (1, 4, 0x0d, 0x15, 0x45, 0x85):
        bad_flags=copy.deepcopy(data)
        bad_flags["proof"]["delegation"]["assertion"]["authenticator_data"]=b64(sha(RP.encode())+bytes([flags,0,0,0,0]))
        reject(bad_flags,b"device-bound flags")
    wrong_rp=copy.deepcopy(data);wrong_rp["proof"]["delegation"]["assertion"]["authenticator_data"]=b64(sha(b"wrong-rp")+bytes([5,0,0,0,0]))
    reject(wrong_rp,b"device-bound flags")
    wrong_challenge=copy.deepcopy(data);wrong_challenge["proof"]["delegation"]["assertion"]["client_data_json"]=b64(b"{}")
    reject(wrong_challenge,b"Client data mismatch")
    switched_algorithm=copy.deepcopy(data)
    other="es256" if algorithm == "rs256" else "rs256"
    _, other_data=fixture(other)
    switched_algorithm["proof"]["delegation"]["pin"]["public_key"]=other_data["proof"]["delegation"]["pin"]["public_key"]
    reject(switched_algorithm,b"pinned owner")
    print(f"Offline no-project CLI ({algorithm}): verified exact signed receipt; rejected 16 altered receipts.")

def check_external(algorithm):
    now = int(time.time())
    public_key, sign = hello_fixture(algorithm)
    pin = dict(device_id=str(uuid.uuid4()),credential_id=b64(b"synthetic-identity-credential"),
               public_key=public_key)
    request = dict(v=1,purpose=PURPOSE,request_id=str(uuid.uuid4()),audience="external-fixture",
                   verifier_challenge=b64(bytes(range(32))),device_id=pin["device_id"],
                   app_instance_id=str(uuid.uuid4()),agent_id="synthetic",agent_session_id=b64(bytes(32)),
                   kind=dict(kind="delegate_messages",public_key=b64(bytes(32))),
                   issued_at=now,expires_at=now+120)
    fingerprint = b64(sha(compact(pin)))
    challenge = b64(sha(PURPOSE.encode() + b'\0' + compact(request) + b'\0' + fingerprint.encode()))
    client=compact(dict(type="webauthn.get",challenge=challenge,origin=ORIGIN,crossOrigin=False))
    data=sha(RP.encode())+bytes([5,0,0,0,0])
    assertion=dict(credential_id=pin["credential_id"],authenticator_data=b64(data),
                   client_data_json=b64(client),signature=b64(sign(data+sha(client))))
    proof=dict(request=request,pin=pin,assertion=assertion)
    assert verify(request,proof,trusted_pin=pin,now=now) == fingerprint
    wrong_pin = dict(pin, credential_id=b64(b"other"))
    for candidate in (None, wrong_pin):
        try:
            verify(request,proof,trusted_pin=candidate,now=now)
        except ValueError:
            pass
        else:
            raise AssertionError("Accepted missing or wrong independent pin")
    print(f"External identity reference ({algorithm}): verified pinned delegation; rejected unpinned and mismatched delegation.")

def main(path):
    binary=pathlib.Path(path).resolve(strict=True)
    for algorithm in ("es256", "rs256"):
        check(binary, algorithm)
        check_external(algorithm)

if __name__=="__main__":
    main(sys.argv[1])
