"""Independent origin verification only; never authorizes tools or registers a key.
Caller owns challenge generation, pin, scope, one-use registration, and live-session checks.
Keep one instance per challenge; do not reconstruct it to reset the replay cursor.
"""
import time
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from verify_external_identity import ordered, compact, decode, b64, sha, require, verify, verify_hello_signature

GRANT_SECONDS = 3600
BODY_V1 = ('version','delegation_id','agent','session','device','app_instance','audience','role','message_id','text_sha256','sequence','signed_at','expires_at')
BODY_V2 = tuple('message_sha256' if k == 'text_sha256' else k for k in BODY_V1)
DOMAIN_V1 = b'agent-chat/owner-message/v1\0'
DOMAIN_V2 = b'agent-chat/owner-message/v2\0'

def message_payload(text, attachments, question_answer, image):
    require(isinstance(attachments, (list, tuple)) and all(type(p) is str for p in attachments), 'Independent attachment path list required')
    if question_answer is not None:
        question_answer = ordered(question_answer, ('question_id','request_id','question','option_index','answer'))
    if image is not None:
        fields = ('name','mime','width','height','size_bytes','sha256')
        if 'local_path' in image: fields += ('local_path',)
        image = ordered(image, fields)
    return compact({'text':text.decode('utf-8'), 'attachments':list(attachments), 'question_answer':question_answer, 'image':image})

class VerifiedMessages:
    def __init__(self, expected_request, evidence, *, trusted_pin, now=None):
        now = int(time.time()) if now is None else now
        require(expected_request['kind']['kind'] == 'delegate_messages' and trusted_pin is not None, 'Not a pinned message delegation')
        verify(expected_request, evidence, trusted_pin=trusted_pin, now=now)
        self.request = dict(expected_request)
        self.request['kind'] = dict(expected_request['kind'])
        self.key = Ed25519PublicKey.from_public_bytes(decode(self.request['kind']['public_key'], 32))
        self.deadline = self.request['issued_at'] + GRANT_SECONDS
        self.sequence = 0
        self.message_id = 0

    def verify_message(self, message_id, text, receipt, *, attachments=(), question_answer=None, image=None, now=None):
        now = int(time.time()) if now is None else now
        r = self.request
        require(type(message_id) is int and isinstance(text, bytes), 'Exact independent message ID and UTF-8 bytes required')
        receipt = ordered(receipt, ('body','signature'))
        version = receipt['body'].get('version')
        require(type(version) is int and version in (1,2), 'Unknown message signature version')
        if version == 1:
            require(not attachments and question_answer is None and image is None, 'Legacy signature does not cover structured metadata')
            body = ordered(receipt['body'], BODY_V1)
            domain = DOMAIN_V1
            binding = {'text_sha256':b64(sha(text))}
        else:
            body = ordered(receipt['body'], BODY_V2)
            domain = DOMAIN_V2
            binding = {'message_sha256':b64(sha(message_payload(text,attachments,question_answer,image)))}
        expected = {'version':version,'delegation_id':r['request_id'],'agent':r['agent_id'],'session':r['agent_session_id'],
                    'device':r['device_id'],'app_instance':r['app_instance_id'],'audience':r['audience'],'role':'user',
                    'message_id':message_id,'expires_at':self.deadline,**binding}
        require(all(type(body[k]) is type(v) and body[k] == v for k,v in expected.items()), 'Message receipt binding mismatch')
        require(type(body['sequence']) is int and self.sequence < body['sequence'] <= 2**32-1 and self.message_id < message_id <= 2**63-1, 'Duplicate or stale receipt')
        require(type(body['signed_at']) is int and r['issued_at'] <= body['signed_at'] <= now < self.deadline, 'Message delegation expired or not yet valid')
        self.key.verify(decode(receipt['signature'], 64), domain + compact(body))
        self.sequence = body['sequence']; self.message_id = message_id
        return True


# Managed-device format: one actual Hello assertion delegates a process-only
# Ed25519 key. Verify against an independently confirmed fingerprint, never
# the untrusted pin included in the response. Caller retains live route, does
# not reboot replay state after reconnect, and checks server-side work policy.
DEVICE_AUTH = ('device_id','instance_id','fingerprint','message_public_key',
               'challenge_nonce','expires_at','lease_expires_at')
DEVICE_BODY = ('version','owner','device_id','app_instance_id','authorization_id',
               'scope','message_sha256','signed_at','expires_at')
DEVICE_SCOPE = ('chat_id','run_id','recipient_role','assignment_id','message_id',
                'revision','project_sha256','execution_epoch','project_write_epoch')
DEVICE_DOMAIN = b'agent-chat/pool/device-message-authorization/v2\0'
MANAGED_DOMAIN = b'agent-chat/managed-owner-message/v1\0'
RESERVATION_DOMAIN = b'agent-chat/managed-owner-message/v2\0'
RESERVATION_SCOPE = ('chat_id','recipient_role','message_id','revision','project_sha256','execution_epoch','project_write_epoch','reservation_id','slot','profile_sha256')

class VerifiedManagedOwner:
    """Verify one exact live route; does not launch, grant or execute anything."""
    def __init__(self, *, pinned_fingerprint, device_id, app_instance_id, run_id,
                 chat_id, assignment_id, recipient_role):
        decode(pinned_fingerprint,32)
        self.fingerprint = pinned_fingerprint
        self.device = device_id
        self.instance = app_instance_id
        self.route = dict(run_id=run_id, chat_id=chat_id, assignment_id=assignment_id,
                          recipient_role=recipient_role)
        self.last = (0,0)

    def verify_message(self, message_id, text, response, *,
                       attachments=(), question_answer=None, image=None, now=None, reservation_scope=None, expected_revision=None):
        from cryptography.hazmat.primitives import hashes
        from cryptography.hazmat.primitives.asymmetric import ec
        from verify_external_identity import PIN, ASSERTION, ORIGIN, RP
        now = int(time.time()) if now is None else now
        require(type(message_id) is int and isinstance(text,bytes), 'Exact message ID and UTF-8 bytes required')
        require(response.get('verification') == 'signed', 'No live owner receipt')
        evidence = ordered(response['delegation'], ('authorization','pin','assertion'))
        auth = ordered(evidence['authorization'], DEVICE_AUTH)
        pin = ordered(evidence['pin'], PIN)
        fingerprint = b64(sha(compact(pin)))
        require(fingerprint == self.fingerprint == auth['fingerprint'], 'Owner key changed')
        require(pin['device_id'] == auth['device_id'] == self.device and auth['instance_id'] == self.instance,
                'Wrong device or instance')
        decode(auth['challenge_nonce'],32)
        issued = auth['expires_at'] - 120
        require(0 <= issued <= now < auth['lease_expires_at'] <= issued + 24*3600, 'Invalid or expired owner session')
        claim = b64(sha(DEVICE_DOMAIN + compact(auth)))
        assertion = ordered(evidence['assertion'], ASSERTION)
        require(assertion['credential_id'] == pin['credential_id'], 'Wrong owner credential')
        client = decode(assertion['client_data_json'])
        require(client == compact(dict(type='webauthn.get',challenge=claim,origin=ORIGIN,crossOrigin=False)),
                'Wrong Hello challenge')
        signed = decode(assertion['authenticator_data'],37)
        require(signed[:32] == sha(RP.encode()) and signed[32] & 5 == 5 and not signed[32] & 0xd8,
                'Wrong RP/UP/UV/flags')
        verify_hello_signature(pin['public_key'], decode(assertion['signature']), signed + sha(client))

        receipt = ordered(response['receipt'], ('body','signature'))
        body = ordered(receipt['body'], DEVICE_BODY)
        stable = body['version']==2
        scope = body['scope'] = ordered(body['scope'], RESERVATION_SCOPE if stable else DEVICE_SCOPE)
        require(type(body['version']) is int and body['version'] in (1,2) and body['owner']=='owner',
                'Not a signed owner envelope')
        require(body['device_id']==self.device and body['app_instance_id']==self.instance
                and body['authorization_id']==auth['challenge_nonce']
                and body['expires_at']==auth['lease_expires_at']
                and issued <= body['signed_at'] <= now, 'Wrong owner or lease binding')
        if stable:
            require(self.route['recipient_role']=='worker' and reservation_scope is not None, 'Missing current reservation scope')
            keys=('reservation_id','slot','profile_sha256','project_sha256','execution_epoch','project_write_epoch')
            require(all(k in reservation_scope and reservation_scope[k]==scope[k] for k in keys), 'Wrong reservation scope')
            decode(scope['profile_sha256'],32)
            require(type(scope['slot']) is int and 1<=scope['slot']<=33, 'Invalid slot')
            route_keys=('chat_id','recipient_role')
        else:
            route_keys=self.route.keys()
        require(all(scope[k]==self.route[k] for k in route_keys) and scope['message_id']==message_id and (expected_revision is None or expected_revision==scope['revision']),
                'Wrong conversation route')
        require(type(scope['revision']) is int and scope['revision']>self.last[1] and message_id>self.last[0],
                'Replayed or reordered message')
        require(all(type(scope[x]) is int and scope[x]>=0 for x in ('execution_epoch','project_write_epoch')), 'Invalid execution epoch')
        if scope['project_sha256'] is not None: decode(scope['project_sha256'],32)
        require(body['message_sha256']==b64(sha(message_payload(text,attachments,question_answer,image))),
                'Wrong message payload')
        ephemeral_key = Ed25519PublicKey.from_public_bytes(decode(auth['message_public_key'],32))
        ephemeral_key.verify(decode(receipt['signature'],64), (RESERVATION_DOMAIN if stable else MANAGED_DOMAIN) + compact(body))
        self.last = (message_id,scope['revision'])
        return scope
