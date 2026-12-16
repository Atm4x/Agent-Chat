"""Verify fixture emitted by cargo test with AGENT_CHAT_TEST_MESSAGE_SIGNING_FIXTURE set."""
import copy, json, sys
from verify_external_identity import decode, b64
from verify_owner_messages import VerifiedMessages

def run(path):
    f = json.load(open(path, encoding='utf-8'))
    e, now = f['evidence'], f['now']
    r = e['request']
    # Unit-test fixture represents an independently known test pin, not a production pinning flow.
    new = lambda: VerifiedMessages(r, e, trusted_pin=e['pin'], now=now)
    checked = new()
    for m in f['messages']:
        assert checked.verify_message(m['id'], m['text'].encode(), m['receipt'], attachments=m.get('attachments',()), question_answer=m.get('question_answer'), image=m.get('image'), now=now)
    m = f['messages'][0]
    def reject(name, fn):
        try: fn()
        except Exception: print('PASS reject', name)
        else: raise AssertionError(name)
    reject('replay', lambda: checked.verify_message(m['id'], m['text'].encode(), m['receipt'], now=now))
    reject('modified text', lambda: new().verify_message(m['id'], b'wrong', m['receipt'], now=now))
    reject('hour boundary', lambda: new().verify_message(m['id'], m['text'].encode(), m['receipt'], now=r['issued_at']+3600))
    bad = copy.deepcopy(m['receipt']); sig = bytearray(decode(bad['signature'], 64)); sig[0] ^= 1; bad['signature'] = b64(sig)
    reject('modified signature', lambda: new().verify_message(m['id'], m['text'].encode(), bad, now=now))
    bad = copy.deepcopy(m['receipt']); bad['body']['expires_at'] += 1
    reject('modified deadline', lambda: new().verify_message(m['id'], m['text'].encode(), bad, now=now))
    attached = next((x for x in f['messages'] if x.get('attachments')), None)
    if attached:
        reject('omitted path metadata', lambda: new().verify_message(attached['id'], attached['text'].encode(), attached['receipt'], now=now))
        reject('modified path metadata', lambda: new().verify_message(attached['id'], attached['text'].encode(), attached['receipt'], attachments=['other path'], now=now))
    answer = next((x for x in f['messages'] if x.get('question_answer')), None)
    if answer:
        modified = dict(answer['question_answer'], option_index=0)
        reject('modified question correlation', lambda: new().verify_message(answer['id'], answer['text'].encode(), answer['receipt'], question_answer=modified, now=now))
    image = next((x for x in f['messages'] if x.get('image')), None)
    if image:
        changed = dict(image['image'], width=image['image']['width']+1)
        reject('modified image metadata', lambda: new().verify_message(image['id'], image['text'].encode(), image['receipt'], image=changed, now=now))
    print('PASS independent Rust Ed25519 message origin verification, 3600-second fixed lease')

if __name__ == '__main__': run(sys.argv[1])
