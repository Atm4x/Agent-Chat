"""Disposable Rune/MCP integration test. Start fresh native app in Xvfb, with test root.
Checks real XDND, removals, external send button, correlated answers and chat isolation.
"""
import os,time,select,sqlite3
from pathlib import Path
from Xlib import X,protocol
from live_v9 import D,wait_window,snap,tool
from http_acceptance import Client
import pyautogui as pg

root=Path(os.environ['AC33_PROJECT_ROOT']).resolve()
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.5)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.3)
def ack(a):
    p=tool(a,'read_inbox');tool(a,'ack_inbox',through_revision=p['inbox_revision']);return p['messages']

a=Client();a.connect('composer-fixture','A Composer fixture');tool(a,'send_message',text='I can inspect the attached files and continue with the implementation.',request_id='seed')
b=Client();b.connect('other-composer','B Other chat');time.sleep(.6);click(90,122);snap('initial.png')
paths=[root/'source archive.zip',root/'remove this.bin',root/'notes.md']
for p in paths:p.write_bytes(b'\x00\x80\xffnot-uploaded')
source=D.screen().root.create_window(1,1,1,1,0,D.screen().root_depth,X.InputOutput,X.CopyFromParent)
atom=lambda n:D.intern_atom(n)
uri=atom('text/uri-list');selection=atom('XdndSelection');copy=atom('XdndActionCopy')
source.set_selection_owner(selection,X.CurrentTime);D.sync();assert D.get_selection_owner(selection).id==source.id
x,y=origin.x+680,origin.y+860;pg.moveTo(x,y);time.sleep(.1)
def message(name,data):w.send_event(protocol.event.ClientMessage(window=w,client_type=atom(name),data=(32,data)),event_mask=0);D.flush()
message('XdndEnter',[source.id,5<<24,uri,0,0]);message('XdndPosition',[source.id,0,(x<<16)|y,X.CurrentTime,copy]);deadline=time.monotonic()+3;offered=False
while time.monotonic()<deadline and not offered:
    if not D.pending_events():select.select([D.fileno()],[],[],.1);continue
    e=D.next_event()
    if e.type==X.SelectionRequest:
        req=e.requestor;payload=('\r\n'.join(p.as_uri() for p in paths)+'\r\n').encode();req.change_property(e.property,uri,8,payload);req.send_event(protocol.event.SelectionNotify(time=e.time,requestor=req,selection=e.selection,target=e.target,property=e.property),event_mask=0);D.flush();offered=True
assert offered,'No native XDND selection request'
time.sleep(.35);message('XdndDrop',[source.id,0,X.CurrentTime,0,0]);time.sleep(.6);snap('draft-files.png')
assert tool(a,'read_inbox')['messages']==[]
# Optional native reveal fallback dispatch is intercepted in a disposable PATH shim.
if os.environ.get('AC33_REVEAL_LOG'):
    click(475,807); log=Path(os.environ['AC33_REVEAL_LOG']); deadline=time.monotonic()+8
    while not log.exists() and time.monotonic()<deadline:time.sleep(.1)
    assert log.read_text().strip()==str(root), 'Expected file-manager reveal of parent, never file execution'
    print('PASS: clicking attachment dispatches a native reveal',flush=True)
# Default flow uses the tested 1400x900 layout.
click(822,807);click(90,173);time.sleep(.3);click(90,122);snap('draft-restored.png')
click(650,860);pg.write('Inspect these files.',interval=.01);time.sleep(.2);click(1194,862);time.sleep(.5);snap('sent-files.png')
m=ack(a)[0];assert m['content'][0]['text']=='Inspect these files.';assert m['attachments']==[str(paths[0]),str(paths[2])],m;assert 'not-uploaded' not in str(m);assert tool(b,'read_inbox')['messages']==[]
print('PASS: removable draft file cards, per-chat drafts, external Send button, exact path-only payload and isolation',flush=True)
q=tool(a,'ask_question',request_id='decision',question='Which implementation strategy should we use?',options=['Keep the existing architecture','Replace the storage layer','Run a benchmark first']);assert q['status']=='pending';assert tool(a,'ask_question',request_id='decision',question=q['question'],options=q['options'])==q;time.sleep(.5);snap('question.png')
# The option click is set from the actual native screenshot.
click(750,713);time.sleep(.4);m=ack(a)[0];assert m['question_answer']['question_id']==q['question_id'];assert m['question_answer']['option_index']==1,m;assert m['content'][0]['text']=='Replace the storage layer';snap('option-answer.png')
q=tool(a,'ask_question',request_id='custom',question='What should happen next?',options=['Build the application','Run tests']);time.sleep(.4);snap('custom-question.png')
click(650,860);pg.write('Keep my draft',interval=.01);click(630,799);pg.write('Profile memory first',interval=.01);snap('custom-draft.png');click(1173,799);time.sleep(.4);m=ack(a)[0];assert m['question_answer']['question_id']==q['question_id'];assert m['question_answer']['option_index'] is None;assert m['content'][0]['text']=='Profile memory first';snap('custom-answered.png')
assert tool(a,'list_operation_permissions')['effective']['mode']=='disabled';assert a.tool('read_file',path='notes.md',request_id='no-grant').get('isError')
click(1194,861);time.sleep(.3);assert ack(a)[0]['content'][0]['text']=='Keep my draft'
print('PASS: correlated options and custom answer, preserved ordinary draft, no permission grant',flush=True)
source.destroy();D.sync()
