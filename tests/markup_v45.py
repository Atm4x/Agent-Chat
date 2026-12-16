"""MCP and native parity fixture for the independent tag authoring frontend."""
import os, sys, time, runpy, json
from pathlib import Path
from http_acceptance import Client

def fence(source):
    return '```agent-ui\n'+source.strip()+'\n```'
def checked(result):
    assert not result.get('isError'),result
    return result['structuredContent']

def seed():
    a=Client();a.connect('scoped-v44','Scoped components')
    source=Path('tests/fixtures/v45_scoped.ui').read_text()
    assert checked(a.tool('validate_message',text=fence(source)))['valid']
    assert checked(a.tool('validate_message',text=fence(Path('tests/fixtures/v45_composition.ui').read_text())))['valid']
    assert not checked(a.tool('validate_message',text=fence('<Value label="X" value={fetch("url")}/>')))['valid']
    a.send('### Scoped reactive components\n\n'+fence(source))
    from live_v9 import D,wait_window,snap
    from Xlib import X
    w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5);snap('initial.png')
    print('PASS native markup compilation and publication',flush=True)

def foreign():
    a=Client();a.connect('v45-refs-a','Reference A')
    b=Client();b.connect('v45-refs-b','Reference B')
    patch='diff --git a/a b/a\nnew file mode 100644\n--- /dev/null\n+++ b/a\n@@ -0,0 +1 @@\n+hello\n'
    result=checked(a.tool('prepare_diff_review',title='Reference',patch=patch,storage='snapshot'))
    print('Snapshot response keys',list(result),flush=True)
    key=result.get('snapshot_id') or result.get('node',{}).get('snapshot_id')
    assert key,result
    text=fence(f'<DiffRef snapshot_id="{key}"/>')
    assert checked(a.tool('validate_message',text=text))['valid']
    assert not checked(b.tool('validate_message',text=text))['valid']
    assert b.tool('send_message',text=text,request_id='foreign',force=True).get('isError')
    assert checked(a.tool('send_message',text=text,request_id='owned'))
    print('PASS same-chat markup diff reference and forced cross-chat rejection',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='foreign':foreign()
    else:runpy.run_path('tests/scoped_runtime_v44.py',run_name='__main__')
