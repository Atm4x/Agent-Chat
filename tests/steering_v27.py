"""Disposable native Rune/HTTP acceptance. Set DISPLAY, AGENT_CHAT_URL, AGENT_CHAT_DB,
AC27_PROJECT_ROOT (fresh disposable directory containing fixture.txt = old\n),
and AGENT_CHAT_EVIDENCE. Requires a fresh app/DB with native owner review enabled.
"""
import os,time,sqlite3,concurrent.futures,uuid
from pathlib import Path
from Xlib import X
import pyautogui as pg
from live_v9 import D,wait_window,snap,tool
from http_acceptance import Client

root=Path(os.environ['AC27_PROJECT_ROOT']).resolve(); db=os.environ['AGENT_CHAT_DB']; target=root/'fixture.txt'
assert target.read_text()=='old\n'
w=wait_window()
if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
w.configure(width=1200,height=850);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.4)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.35)
def send(text):
    click(500,762);pg.write(text,interval=.005);pg.press('enter');time.sleep(.5)
def status(client):return tool(client,'inbox_status')
def raw(client,name,**kwargs):return client.tool(name,**kwargs)
patch='*** Begin Patch\n*** Update File: fixture.txt\n@@\n-old\n+new\n*** End Patch'
a=Client();a.connect('steering-fixture','A · Steering acceptance');tool(a,'send_message',text='Ready for live instructions.',request_id='seed');time.sleep(.7)
b=Client();b.connect('steering-other','Z · Other chat');time.sleep(.4)
assert status(a)['mutation_gate']=='open'
old=tool(a,'apply_patch',request_id='stale',patch=patch)['message_id']
send('First instruction: inspect only.')
send('Second instruction: wait before editing.')
queued=status(a);assert queued['inbox_revision']==2 and queued['delivered_revision']==0 and queued['message_count']==2,queued
assert status(b)['message_count']==0
snap('queued-inline.png')
assert tool(a,'get_local_tool_result',message_id=old)['call']['status']=='expired'
# get_local_tool_result is a normal decorated tool: it delivered the queue inline.
# For a pure queued screenshot, use the initial two user sends before querying results.
snap('delivered.png')
assert status(a)['delivered_revision']==2 and status(a)['acknowledged_revision']==0
assert raw(a,'ack_inbox',through_revision=3).get('isError')
ack=tool(a,'ack_inbox',through_revision=1);assert ack['pending']
r=raw(a,'apply_patch',request_id='blocked',patch=patch);p=r['structuredContent'];assert not r.get('isError') and p['code']=='STEERING_REQUIRED' and p['executed'] is False and p['side_effects']=='none';assert 'Second instruction' in r['content'][-1]['text'];assert target.read_text()=='old\n'
assert raw(b,'read_inbox',after_revision=1).get('isError')
assert tool(a,'ack_inbox',through_revision=2)['mutation_gate']=='open';time.sleep(.5);snap('acknowledged.png')
# notification mode: send through the actual GUI, ordinary reads still succeed without delivering text.
click(580,814);assert status(a)['mode']=='notification';send('Third instruction: review the patch.')
snap('queued.png');r=raw(a,'get_project_context');assert not r.get('isError') and r['structuredContent']['available'];signal=r['structuredContent']['steering'];assert signal['next_action']=='read_inbox' and signal['messages']==[];assert status(a)['delivered_revision']==2
page=tool(a,'read_inbox',limit=1);assert page['messages'][0]['revision']==3;assert page['messages'][0]['content'][0]['text'].startswith('Third instruction');tool(a,'ack_inbox',through_revision=3)
# Real one-minute long-poll, awakened by native user send, not a short polling loop.
watch=Client();watch.credentials=a.credentials.copy()
with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
    begin=time.monotonic();f=pool.submit(watch.tool,'read_inbox',wait_ms=60000)
    for _ in range(50):
        if tool(a,'agent_status')['listening']:break
        time.sleep(.05)
    else:raise AssertionError('No real blocked wait')
    snap('waiting.png');send('Wake from the sixty-second wait.')
    page=f.result(timeout=5)['structuredContent'];elapsed=time.monotonic()-begin
    assert elapsed<5 and page['timed_out'] is False and page['messages'][0]['revision']==4,(elapsed,page)
print(f'PASS real idle wait woke in {elapsed:.3f}s including GUI input',flush=True)
tool(a,'ack_inbox',through_revision=4)
# Explicit owner pause independent of ACK.
click(845,814);paused=tool(a,'read_inbox');assert paused['paused'] and paused['messages'][0]['kind']=='cancel',paused;assert tool(a,'ack_inbox',through_revision=5)['mutation_gate']=='blocked';time.sleep(.4);snap('paused.png')
assert raw(a,'request_terminal',command='printf changed > fixture.txt',request_id='paused')['structuredContent']['executed'] is False
click(845,814);resume=tool(a,'read_inbox');assert not resume['paused'] and resume['pending'];tool(a,'ack_inbox',through_revision=6);assert status(a)['mutation_gate']=='open'
# Verify persisted revisions and no blocked mutation request in the executable queue.
with sqlite3.connect(db) as c:
    assert c.execute("SELECT count(*) FROM proxy_calls p JOIN messages m ON m.id=p.message_id WHERE m.request_id IN ('blocked','paused')").fetchone()[0]==0
    assert c.execute("SELECT count(*) FROM steering_audit WHERE agent='steering-fixture' AND event='inbox.acknowledged'").fetchone()[0]==6
    assert c.execute("SELECT count(*) FROM steering_audit WHERE agent='steering-fixture' AND event='tool.blocked'").fetchone()[0]>=2
assert target.read_text()=='old\n'
# New patch requires a new request and native approval. Leave it pending for GUI test.
req=tool(a,'apply_patch',request_id='fresh',patch=patch);assert req['call']['status']=='pending';time.sleep(.6);snap('patch-pending.png')
# Expand the exact stored tool group and call, then approve through the native GUI.
click(1110,682);snap('patch-group.png');click(1110,682);snap('patch-review.png');assert target.read_text()=='old\n'
click(430,665);r=tool(a,'wait_local_tool_result',message_id=req['message_id'],timeout_ms=5000)['call'];assert r['status']=='succeeded' and target.read_text()=='new\n',r
snap('patch-applied.png')
start=time.monotonic();empty=tool(a,'read_inbox',wait_ms=150);elapsed=time.monotonic()-start;assert empty['timed_out'] and not empty['pending'] and elapsed>=.14
with sqlite3.connect(db) as c:
    assert c.execute("SELECT count(*) FROM steering_audit WHERE event='inbox.wait_timeout'").fetchone()[0]==1
print('PASS inline/notification, ordered ACK, isolation, GUI receipts, stale expiration, pause/resume, audit, blocked file unchanged, native patch approval and exact file result, normal timeout',flush=True)
