"""Native project-context acceptance (Linux/X11, 1440x1000 CPU-rendered Rune).
Start a fresh disposable desktop instance with AGENT_CHAT_PROXY_ROOT unset,
AGENT_CHAT_TERMINAL_BACKEND=sh, and AC23_TEST_DIR pointing to a fresh directory.
Install a fixture-only xdg-open shim in the app's PATH which appends its first
argument to AC23_TEST_DIR/reveal.log. Do not run against live user data.
"""
import json, os, time
from pathlib import Path
from Xlib import X
import pyautogui as pg
from live_v9 import D, wait_window, snap
from http_acceptance import Client
from review_v20 import ok

base=Path(os.environ['AC23_TEST_DIR']).resolve()
assert base.is_dir() and not (base/'reveal.log').exists()
clients=[]
for tag,name in [('one','A · Project One'),('two','B · Project Two')]:
    root=base/tag
    (root/'src').mkdir(parents=True,exist_ok=False)
    (root/'src'/'main.rs').write_text('fn main() {}\n')
    a=Client();a.connect('project-'+tag,name);clients.append(a)
    assert ok(a,'get_project_context')['source']=='none'
    assert not ok(a,'get_terminal_environment')['enabled']
    tree={'type':'file_tree','spec':{'title':'Source files','entries':[{'path':'src/main.rs','status':'modified'}]}}
    text='## Project report\n\n[Open source](src/main.rs)\n\nInline `src/main.rs` and bare src/main.rs.\n\n```rust file="src/main.rs"\nfn main() {}\n```\n\n```agent-ui\n'+json.dumps(tree)+'\n```'
    ok(a,'send_message',text=text,request_id='report')
a,b=clients
w=wait_window()
if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
time.sleep(1)
geo=w.get_geometry();assert (geo.width,geo.height)==(1440,1000), 'Use the fixture viewport'
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.4)
def expect_reveal(n,tag):
    for _ in range(50):
        log=base/'reveal.log';lines=log.read_text().splitlines() if log.exists() else []
        if len(lines)>=n:break
        time.sleep(.1)
    assert len(lines)==n and lines[-1]==str(base/tag/'src'),lines
click(1040,30);click(500,142);pg.write(str(base/'one'),interval=.02);time.sleep(.3);snap('project-edit.png');click(286,188)
assert ok(a,'get_project_context')=={'root':str(base/'one'),'source':'chat','available':True,'detail':None}
assert ok(b,'get_project_context')['root'] is None
assert ok(a,'get_terminal_environment')['root']==str(base/'one')
assert a.tool('get_project_context',root=str(base/'two')).get('isError')
assert b.call('get_project_context',agent_id='project-one',session_token=b.credentials['session_token']).get('isError')
click(501,154);expect_reveal(1,'one')
click(545,183);expect_reveal(2,'one')
click(1160,236);expect_reveal(3,'one')
click(1137,401);expect_reveal(4,'one')
click(103,206);click(1040,30);click(490,142);pg.write(str(base/'two'),interval=.02);click(286,188)
assert ok(b,'get_project_context')['root']==str(base/'two')
click(501,154);expect_reveal(5,'two');assert ok(a,'get_project_context')['root']==str(base/'one')
req=ok(b,'request_terminal',command='pwd; printf "verified workspace\\n"',request_id='show-root')
assert req['call']['root']==str(base/'two') and req['call']['status']=='pending'
time.sleep(.6);click(1230,463);click(1230,493);snap('terminal-review.png');click(550,692)
r=ok(b,'wait_local_tool_result',message_id=req['message_id'],timeout_ms=5000)['call']
assert r['status']=='succeeded' and r['stdout']==str(base/'two')+'\nverified workspace\n',r
snap('terminal-result.png')
one=base/'one';moved=base/'one-moved';one.rename(moved)
try:
    ctx=ok(a,'get_project_context');assert ctx['source']=='chat' and not ctx['available'];assert not ok(a,'get_terminal_environment')['enabled']
    assert a.tool('request_terminal',command='pwd',request_id='missing-root').get('isError')
finally:moved.rename(one)
assert ok(a,'get_project_context')['available']
print('PASS: independent roots, scoped navigation, authenticated context, approved terminal, missing root rejection')
