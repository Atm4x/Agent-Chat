"""Disposable native/MCP acceptance for both authoring frontends and new JSX syntax."""
import json, os, sqlite3, sys, time
from pathlib import Path
from http_acceptance import Client

def checked(result):
    assert not result.get('isError'), result
    return result['structuredContent']

def fence(source):
    return '```agent-ui\n'+source.strip()+'\n```'

def seed(which):
    c=Client();c.connect('jsx-v47-'+which,'JSX '+which)
    source=Path('tests/fixtures/v47_'+which+'.jsx').read_text()
    assert checked(c.tool('validate_message',text=fence(source)))['valid']
    assert not checked(c.tool('validate_message',text=fence('state x=1;<Button onClick={()=>fetch("url")}>bad</Button>')))['valid']
    checked(c.tool('send_message',text=fence(source),request_id='jsx-fixture'))
    from nested_runtime_v46 import window
    window()(which+'-initial.png')
    print('PASS native MCP publication',which,flush=True)

def read_state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
        return json.loads(row[0])[0] if row else {'vars':{},'instance_vars':{},'collections':{}}

def click(x,y,name):
    from visual_v9 import click as native_click
    from live_v9 import snap
    native_click(x,y);snap(name);print(read_state(),flush=True)

def refs():
    a=Client();a.connect('jsx-refs-a','Reference A')
    b=Client();b.connect('jsx-refs-b','Reference B')
    patch='diff --git a/a b/a\nnew file mode 100644\n--- /dev/null\n+++ b/a\n@@ -0,0 +1 @@\n+hello\n'
    result=checked(a.tool('prepare_diff_review',title='Reference',patch=patch,storage='snapshot'))
    key=result.get('snapshot_id') or result.get('node',{}).get('snapshot_id')
    assert key,result
    text=fence(f'ui; <DiffRef snapshotId="{key}"/>')
    assert checked(a.tool('validate_message',text=text))['valid']
    assert not checked(b.tool('validate_message',text=text))['valid']
    assert b.tool('send_message',text=text,request_id='foreign',force=True).get('isError')
    checked(a.tool('send_message',text=text,request_id='owned'))
    print('PASS modern same-chat reference and forced cross-chat rejection',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed(sys.argv[2])
    elif sys.argv[1]=='click':click(int(sys.argv[2]),int(sys.argv[3]),sys.argv[4])
    elif sys.argv[1]=='state':print(read_state())
    elif sys.argv[1]=='refs':refs()
