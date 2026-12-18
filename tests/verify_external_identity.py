"""Reference external verifier, not a Dots integration or an authorization API.

The caller must hold the pending challenge/context independently, confirm a new
fingerprint in a trusted channel, and atomically consume its challenge. This
module verifies evidence; it never installs a pin or grants action permissions.
Requires cryptography.
"""
import base64
import hashlib
import json
import re
import time
import uuid
from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, padding, rsa

PURPOSE = 'agent-chat/external-owner/v1'
RP = 'agent-chat.local'
ORIGIN = 'https://agent-chat.local'
REQUEST = ('v','purpose','request_id','audience','verifier_challenge','device_id','app_instance_id','agent_id','agent_session_id','kind','issued_at','expires_at')
PIN = ('device_id','credential_id','public_key')
ASSERTION = ('credential_id','authenticator_data','client_data_json','signature')


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def strict_json(raw):
    def pairs(items):
        obj = {}
        for k, v in items:
            require(k not in obj, 'Duplicate JSON field')
            obj[k] = v
        return obj
    return json.loads(raw, object_pairs_hook=pairs, parse_constant=lambda x: (_ for _ in ()).throw(ValueError('Invalid JSON constant')))


def ordered(obj, keys):
    require(type(obj) is dict and set(obj) == set(keys), 'Unexpected/missing fields')
    return {k: obj[k] for k in keys}


def compact(obj):
    return json.dumps(obj, ensure_ascii=False, separators=(',', ':'), allow_nan=False).encode('utf-8')


def sha(raw):
    return hashlib.sha256(raw).digest()


def b64(raw):
    return base64.urlsafe_b64encode(raw).decode().rstrip('=')


def decode(text, length=None):
    require(type(text) is str and len(text) <= 8192 and re.fullmatch(r'[A-Za-z0-9_-]+', text), 'Invalid base64url')
    raw = base64.urlsafe_b64decode(text + '=' * (-len(text) % 4))
    require(b64(raw) == text and (length is None or len(raw) == length), 'Invalid base64url length/encoding')
    return raw


def verify_hello_signature(pin, signature, signed):
    require(0 < len(decode(pin['credential_id'])) <= 1024, 'Invalid credential')
    key = pin['public_key']
    require(type(key) is str, 'Invalid owner key')
    if key.startswith('rs256:'):
        parts = key[len('rs256:'):].split('.')
        require(len(parts) == 2 and len(parts[0]) <= 683 and len(parts[1]) <= 6,
                'Malformed RS256 pin')
        n, e = (decode(part) for part in parts)
        require(256 <= len(n) <= 512 and n[0] != 0 and
                (len(n) > 256 or n[0] & 0x80) and n[-1] & 1 and
                1 <= len(e) <= 4 and e[0] != 0 and
                (len(e) > 1 or e[0] >= 3) and e[-1] & 1,
                'Invalid RS256 pin components')
        pub = rsa.RSAPublicNumbers(int.from_bytes(e, 'big'), int.from_bytes(n, 'big')).public_key()
        pub.verify(decode(signature), signed, padding.PKCS1v15(), hashes.SHA256())
    else:
        raw = decode(key, 65)
        require(raw[0] == 4, 'Invalid ES256 pin')
        ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), raw).verify(
            decode(signature), signed, ec.ECDSA(hashes.SHA256()))


def canonical_request(obj, now):
    r = ordered(obj, REQUEST)
    require(type(r['v']) is int and r['v'] == 1 and r['purpose'] == PURPOSE, 'Wrong protocol')
    for key in ('request_id','device_id','app_instance_id'):
        require(type(r[key]) is str and str(uuid.UUID(r[key])) == r[key], 'Invalid UUID')
    for key in ('audience','agent_id'):
        require(type(r[key]) is str and re.fullmatch(r'[A-Za-z0-9_.:-]{1,160}', r[key]), 'Invalid identifier')
    for key in ('verifier_challenge','agent_session_id'):
        decode(r[key], 32)
    require(type(r['issued_at']) is int and type(r['expires_at']) is int and 0 <= r['issued_at'] <= now < r['expires_at'] and r['expires_at'] - r['issued_at'] == 120, 'Expired/invalid request')
    require(type(r['kind']) is dict, 'Invalid kind')
    if r['kind'].get('kind') == 'register':
        r['kind'] = ordered(r['kind'], ('kind',))
    elif r['kind'].get('kind') == 'delegate_messages':
        r['kind'] = ordered(r['kind'], ('kind','public_key'))
        decode(r['kind']['public_key'], 32)
    elif r['kind'].get('kind') == 'confirm_message':
        r['kind'] = ordered(r['kind'], ('kind','message_id','text_sha256'))
        require(type(r['kind']['message_id']) is int and 0 < r['kind']['message_id'] <= 2**63-1, 'Invalid message ID')
        decode(r['kind']['text_sha256'], 32)
    else:
        raise ValueError('Unknown kind')
    return r


def verify(expected_request, evidence, *, trusted_pin=None, expected_message=None, now=None):
    """Use a locally retained request validated against the verifier's own challenge.

    expected_message is exact independently received UTF-8 bytes for confirmation.
    Returning a fingerprint does not establish trust. The trusted controller must
    make its own pin/consume decision; registration never confers action rights.
    """
    now = int(time.time()) if now is None else now
    e = ordered(evidence, ('request','pin','assertion'))
    request = canonical_request(expected_request, now)
    require(canonical_request(e['request'], now) == request, 'Unexpected request')
    pin = ordered(e['pin'], PIN)
    require(pin['device_id'] == request['device_id'], 'Wrong device')
    if trusted_pin is not None:
        require(ordered(trusted_pin, PIN) == pin, 'Pinned key mismatch')
    if request['kind']['kind'] == 'delegate_messages':
        require(trusted_pin is not None, 'No independently pinned key')
    if request['kind']['kind'] == 'confirm_message':
        require(trusted_pin is not None, 'No independently pinned key')
        require(isinstance(expected_message, bytes) and b64(sha(expected_message)) == request['kind']['text_sha256'], 'Message hash mismatch')
    fingerprint = b64(sha(compact(pin)))
    challenge = b64(sha(PURPOSE.encode() + b'\0' + compact(request) + b'\0' + fingerprint.encode()))
    a = ordered(e['assertion'], ASSERTION)
    require(a['credential_id'] == pin['credential_id'], 'Wrong credential')
    client = decode(a['client_data_json'])
    require(client == compact({'type':'webauthn.get','challenge':challenge,'origin':ORIGIN,'crossOrigin':False}), 'Wrong client data')
    auth = decode(a['authenticator_data'], 37)
    require(auth[:32] == sha(RP.encode()) and auth[32] & 5 == 5 and not auth[32] & 0xd8, 'Wrong RP/UP/UV/flags')
    verify_hello_signature(pin, a['signature'], auth + sha(client))
    return fingerprint
