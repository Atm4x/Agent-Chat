"""Independent origin verification only; never authorizes tools or registers a key.
Caller owns challenge generation, pin, scope, one-use registration, and live-session checks.
Keep one instance per challenge; do not reconstruct it to reset the replay cursor.
"""
import time
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
from verify_external_identity import ordered, compact, decode, b64, sha, require, verify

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
