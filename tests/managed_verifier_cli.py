"""Offline CLI cross-check on a fresh synthetic no-project receipt."""
import copy
import hashlib
import json
import pathlib
import subprocess
import sys
import time
import uuid
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec, ed25519, rsa, padding
from verify_external_identity import b64, compact, ORIGIN, RP, sha
from verify_owner_messages import DEVICE_DOMAIN, MANAGED_DOMAIN, VerifiedManagedOwner

def fixture(use_rsa=False, device_id=None, stable=False):
    identifier=lambda: str(uuid.uuid4())
    now=int(time.time())
    device, instance, run, chat, assignment=[identifier() for _ in range(5)]
    if device_id is not None:
        device=device_id
    authorization_id=b64(bytes(range(32)))
    hello=rsa.generate_private_key(public_exponent=65537,key_size=2048) if use_rsa else ec.generate_private_key(ec.SECP256R1())
    ephemeral=ed25519.Ed25519PrivateKey.generate()
    public=hello.public_key()
    key=('rsa:'+b64(public.public_numbers().n.to_bytes(256,'big'))+'.AQAB' if use_rsa else
         b64(public.public_bytes(serialization.Encoding.X962,serialization.PublicFormat.UncompressedPoint)))
    pin=dict(device_id=device, credential_id=b64(b"synthetic-token-free-fixture"),
             public_key=key)
    fingerprint=b64(sha(compact(pin)))
    auth=dict(device_id=device, instance_id=instance, fingerprint=fingerprint,
              message_public_key=b64(ephemeral.public_key().public_bytes(serialization.Encoding.Raw,serialization.PublicFormat.Raw)),
              challenge_nonce=authorization_id, expires_at=now+120, lease_expires_at=now+3600)
    client=compact(dict(type="webauthn.get",challenge=b64(sha(DEVICE_DOMAIN+compact(auth))),origin=ORIGIN,crossOrigin=False))
    data=sha(RP.encode())+bytes([5,0,0,0,0])
    signature=(hello.sign(data+sha(client),padding.PKCS1v15(),hashes.SHA256()) if use_rsa else
               hello.sign(data+sha(client),ec.ECDSA(hashes.SHA256())))
    assertion=dict(credential_id=pin["credential_id"],authenticator_data=b64(data),
                   client_data_json=b64(client),signature=b64(signature))
    scope=dict(chat_id=chat,run_id=run,recipient_role="worker",assignment_id=assignment,message_id=2,revision=3,
               project_sha256=None,execution_epoch=0,project_write_epoch=0)
    stable_route={}
    if stable:
        stable_route=dict(reservation_id=identifier(),slot=2,profile_sha256=b64(sha(b"profile")),project_sha256=None,execution_epoch=0,project_write_epoch=0)
        scope.pop("run_id");scope.pop("assignment_id")
        scope.update({k:stable_route[k] for k in ("reservation_id","slot","profile_sha256")})
    payload=dict(text="No project. Точные байты.\n",attachments=[],question_answer=None,image=None)
    body=dict(version=2 if stable else 1,owner="owner",device_id=device,app_instance_id=instance,authorization_id=authorization_id,
              scope=scope,message_sha256=b64(sha(compact(payload))),signed_at=now,expires_at=now+3600)
    proof=dict(verification="signed",current_owner_message=False,
               delegation=dict(authorization=auth,pin=pin,assertion=assertion),
               receipt=dict(body=body,signature=b64(ephemeral.sign((b"agent-chat/managed-owner-message/v2\0" if stable else MANAGED_DOMAIN)+compact(body)))))
    route=dict(device_id=device,app_instance_id=instance,run_id=run,chat_id=chat,assignment_id=assignment,recipient_role="worker",**stable_route)
    return fingerprint,dict(route=route,message_id=2,revision=3,replay_after=dict(message_id=0,revision=0),payload=payload,proof=proof)

def main(path, use_rsa=False, stable=False):
    bundle=pathlib.Path(path).resolve(strict=True)
    host=pathlib.Path(__file__).resolve().parents[1]/"tools"/"native_owner_verifier"/"host-stdin.mjs"
    digest=hashlib.sha256(bundle.read_bytes()).hexdigest()
    pin, data=fixture(use_rsa,stable=stable)
    keys=("reservation_id","slot","profile_sha256","project_sha256","execution_epoch","project_write_epoch")
    reservation={k:data["route"][k] for k in keys} if stable else None
    route={k:v for k,v in data["route"].items() if k not in keys}
    assert VerifiedManagedOwner(pinned_fingerprint=pin,**route).verify_message(
        data["message_id"],data["payload"]["text"].encode(),data["proof"],reservation_scope=reservation,expected_revision=data["revision"])["project_sha256"] is None
    def run(obj, fingerprint=pin):
        # The executable starts with no project cwd; no local input files,
        # MCP, fixture data or Python imports are supplied to its process.
        return subprocess.run(["node",str(host),str(bundle),digest,fingerprint],cwd=bundle.parent,
                              input=compact(obj),capture_output=True,timeout=10)
    r=run(data)
    assert r.returncode==0,r.stderr
    report=json.loads(r.stdout)
    assert report == dict(origin_verified=True, verifier="agent-chat-native-owner-verifier/1",
                          message_id=data["message_id"], revision=data["revision"])
    def reject(obj, fingerprint=pin, code=1):
        result=run(obj,fingerprint)
        assert result.returncode==code and not result.stdout
        assert result.stderr.strip()==b"Owner verification failed"
    for change in (
        lambda x:x["payload"].update(text=x["payload"]["text"].rstrip("\n")),
        lambda x:x["proof"]["receipt"].update(signature=b64(bytes(64))),
    ):
        altered=copy.deepcopy(data); change(altered); reject(altered,code=3)
    for change in (
        lambda x:x["route"].update(**({"reservation_id":"different reservation"} if stable else {"assignment_id":"different assignment"})),
        lambda x:x["replay_after"].update(message_id=2,revision=3),
        lambda x:x["replay_after"].pop("revision"),
        lambda x:x.update(revision=x["revision"]+1),
        lambda x:x.pop("proof"),
        lambda x:x["proof"]["receipt"].update(signature="not canonical base64!"),
        lambda x:x["proof"]["delegation"]["assertion"].update(signature=b64(bytes(1))),
        lambda x:x.update(revision="synthetic-sensitive-input-must-not-be-echoed"),
    ):
        altered=copy.deepcopy(data); change(altered); reject(altered)
    reject(data,b64(bytes(32)))
    wrong_digest=subprocess.run(["node",str(host),str(bundle),"0"*64,pin],input=compact(data),
                                capture_output=True,timeout=10)
    assert wrong_digest.returncode==1 and not wrong_digest.stdout and wrong_digest.stderr.strip()==b"Owner verification failed"
    print("Offline no-project CLI: valid exact receipt accepted; changed bytes, detached signature, assignment, replay and wrong pin rejected.")

if __name__=="__main__":
    main(sys.argv[1])
    main(sys.argv[1], use_rsa=True)
    main(sys.argv[1], stable=True)
