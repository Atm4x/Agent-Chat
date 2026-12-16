"""MCP output acceptance against an approved operation in a disposable project.
Use a fresh chat, request_terminal for the fixture Git diff and approve in GUI;
pass local test-only credentials in a private JSON file (never archive it).
"""
import base64, hashlib, json, os, sys
from pathlib import Path
from http_acceptance import Client
from review_v20 import ok

def main():
    s=json.loads(Path(sys.argv[1]).read_text()); a=Client();a.credentials=s['credentials'];mid=s['req']['message_id']
    expected=Path(sys.argv[2]).read_bytes(); assert 65536<len(expected)<=2097152
    result=ok(a,'get_local_tool_result',message_id=mid)['call'];assert result['status']=='succeeded' and result['exit_code']==0
    assert result['output']['stdout']['complete'] and result['output']['stdout']['sha256']==hashlib.sha256(expected).hexdigest()
    offset=0; chunks=[]
    while True:
        page=ok(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=offset,limit=32768)
        chunk=page['data'].encode() if page['encoding']=='utf8' else base64.b64decode(page['data']);chunks.append(chunk)
        assert page['next_offset']==offset+len(chunk);offset=page['next_offset']
        if not page['has_more']:break
    assert b''.join(chunks)==expected
    review=ok(a,'prepare_diff_review',title='Exact stored Git output',tool_message_id=mid)
    assert review['storage']=='snapshot';ok(a,'send_message',text=review['text'],request_id='output-snapshot')
    print(f'PASS: exact {len(expected)} byte output, {len(chunks)} MCP pages, SHA-256, snapshot import with {len(review["text"].encode())} byte reference')
    b=Client();b.connect('output-foreign','Other chat');assert b.tool('read_local_tool_output',message_id=mid,stream='stdout').get('isError')
    old=a.credentials.copy();a.connect(old['agent_id'],'Output acceptance',old['resume_token']);assert ok(a,'get_local_tool_result',message_id=mid)['call']['output']==result['output'];assert ok(a,'read_local_tool_output',message_id=mid,stream='stdout',limit=32)['data'].encode()==expected[:32]
    assert a.tool('prepare_diff_review',title='Old session',tool_message_id=mid).get('isError')
    print('PASS: cross-chat isolation, resume outcome and raw bytes, same-session import restriction')
if __name__=='__main__':main()
