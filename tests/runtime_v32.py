"""Disposable Linux X11 acceptance for v0.32, including native XDND.
Run against a fresh GUI with AGENT_CHAT_PROXY_ROOT=AC32_PROJECT_ROOT,
AGENT_CHAT_TERMINAL_BACKEND=sh, DISPLAY/XAUTHORITY, AGENT_CHAT_URL,
AGENT_CHAT_DB and AGENT_CHAT_EVIDENCE configured. Never use a real workspace.
"""
import json, os, time, sqlite3, select
from pathlib import Path
from Xlib import X, protocol
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client
import pyautogui as pg

root = Path(os.environ['AC32_PROJECT_ROOT']).resolve()
assert (root/'fixture.txt').read_bytes() == b'old\n'
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync()
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.35)
def ack(a):
    p=tool(a,'read_inbox');tool(a,'ack_inbox',through_revision=p['inbox_revision']);return p

a=Client();a.connect('sol-fixture','Sol');tool(a,'send_message',text='The project is ready for inspection. I will preserve the current implementation and check the failing tests first.',request_id='seed')
b=Client();b.connect('other-fixture','Other agent');time.sleep(.6);click(80,172);snap('initial.png')
click(600,861);pg.write('Inspect the project and run the existing tests.',interval=.005);pg.press('enter');time.sleep(.5);snap('queued.png')
p=tool(a,'read_inbox');assert p['messages'][0]['content'][0]['text']=='Inspect the project and run the existing tests.';time.sleep(.3);snap('delivered.png');tool(a,'ack_inbox',through_revision=p['inbox_revision']);time.sleep(.3);snap('read.png')
assert a.tool('request_operation_permission',request_id='obsolete',mode='read',title='Read code',reason='Routine operation').get('isError')
r=tool(a,'request_operation_permission',request_id='restart-example',title='Restart the running backend service?',reason='The configuration change requires a restart. Active requests may be interrupted.');assert r['mode']=='sensitive' and r['status']=='pending';assert not tool(b,'list_operation_permissions')['requests'];time.sleep(.4);snap('request.png')
click(1167,800);p=ack(a);assert 'approved' in p['messages'][-1]['content'][0]['text'];assert tool(a,'list_operation_permissions')['effective']['mode']=='disabled';assert a.tool('read_file',path='fixture.txt',request_id='disabled-read').get('isError');snap('approved.png')
click(1363,30);click(1122,85);snap('access-disabled.png');click(1338,129);assert tool(a,'list_operation_permissions')['effective']['mode']=='host';snap('access-enabled.png');pg.press('esc');time.sleep(.25)
assert tool(a,'read_file',path='fixture.txt',request_id='routine-read')['call']['stdout']=='old\n'
p=tool(a,'apply_patch',request_id='routine-patch',patch='*** Begin Patch\n*** Update File: fixture.txt\n@@\n-old\n+new\n*** End Patch');assert p['call']['status']=='succeeded';assert (root/'fixture.txt').read_bytes()==b'new\n'
assert tool(a,'request_terminal',request_id='routine-shell',command='cat fixture.txt',wait_ms=3000)['call']['stdout']=='new\n'
with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:assert db.execute("select count(*) from proxy_calls where status='pending'").fetchone()[0]==0
print('PASS: approvals do not grant access; routine read, patch and shell use direct execution; receipt states')
r=tool(a,'request_operation_permission',request_id='second-example',title='Stop the critical service?',reason='A separate sensitive action is proposed.');assert r['status']=='pending';time.sleep(.4);snap('decline-pending.png');click(1089,799);p=ack(a);assert 'declined' in p['messages'][-1]['content'][0]['text'];assert tool(a,'list_operation_permissions')['effective']['mode']=='host'
# Real Xdnd selection exchange with two non-image files.
paths=[root/'test archive.zip',root/'binary payload.bin']
for p in paths:p.write_bytes(b'\x00\x80\xffnot-uploaded')
root_window=D.screen().root
source=root_window.create_window(1,1,1,1,0,D.screen().root_depth,X.InputOutput,X.CopyFromParent)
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
time.sleep(.35);message('XdndDrop',[source.id,0,X.CurrentTime,0,0]);time.sleep(.5);snap('drop-draft.png')
click(650,855);pg.press('enter');time.sleep(.45);p=ack(a);text=p['messages'][-1]['content'][0]['text'];assert text.startswith('Local file paths (not uploaded):\n');assert [json.loads(v) for v in text.splitlines()[1:] if v]==[str(p) for p in paths];assert 'not-uploaded' not in text;time.sleep(.3);snap('drop-sent.png');source.destroy();D.sync()
print('PASS: native XDND arbitrary file types, exact path-only payload, explicit decline, no access grant')
