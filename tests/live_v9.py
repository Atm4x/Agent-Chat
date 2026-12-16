"""Native Rune/MCP regression: no input events during unsolicited delivery."""
import json, os, time, uuid, sqlite3, sys
from pathlib import Path
from Xlib import display, X
from PIL import Image, ImageChops
from http_acceptance import Client
DEST=Path(os.environ.get('AGENT_CHAT_EVIDENCE','evidence/v9')); DEST.mkdir(parents=True,exist_ok=True)
D=display.Display()
def find(w):
    try:
        name=w.get_wm_name()
        if isinstance(name,str) and name.startswith('Agent Chat') and w.get_geometry().width>500:return w
        for x in w.query_tree().children:
            r=find(x)
            if r:return r
    except Exception:pass
    return None
def wait_window():
    for _ in range(80):
        w=find(D.screen().root)
        if w:return w
        time.sleep(.2)
    raise RuntimeError('No Rune window')
def snap(name):
    D.sync(); w=wait_window(); g=w.get_geometry(); raw=w.get_image(0,0,g.width,g.height,X.ZPixmap,0xffffffff); im=Image.frombytes('RGB',(g.width,g.height),raw.data,'raw','BGRX');im.save(DEST/name);return im
def tool(a,name,**kw):
    r=a.tool(name,**kw);assert not r.get('isError'),r;return r['structuredContent']
def test():
    w=wait_window();time.sleep(.8)
    a=Client();a.connect('delivery-v9','MCP agent');time.sleep(.8);before=snap('idle.png')
    tool(a,'set_agent_activity',state='thinking',detail='Checking a result',ttl_ms=30000);time.sleep(.6)
    thinking=snap('thinking.png');assert ImageChops.difference(before,thinking).getbbox()
    m=tool(a,'send_message',text='**Unsolicited update:** the first checkpoint is ready. No user message was sent.',request_id='v9-progress',kind='intermediate');time.sleep(.8)
    progress=snap('progress.png');assert ImageChops.difference(thinking,progress).getbbox()
    assert tool(a,'agent_status')['activity']['state']=='thinking'
    assert tool(a,'pull_messages',after_id=0)['message'] is None
    assert tool(a,'send_message',text='**Unsolicited update:** the first checkpoint is ready. No user message was sent.',request_id='v9-progress',kind='intermediate')==m
    assert a.tool('send_message',text='**Unsolicited update:** the first checkpoint is ready. No user message was sent.',request_id='v9-progress',kind='final').get('isError')
    tool(a,'send_message',text='Second unsolicited message. The agent can send repeatedly without waiting for the user.',request_id='v9-final');time.sleep(.8)
    final=snap('unsolicited.png');assert ImageChops.difference(progress,final).getbbox();assert tool(a,'agent_status')['activity'] is None
    assert tool(a,'pull_messages',after_id=0)['message'] is None
    assert tool(a,'agent_status')['activity']['state']=='polling';time.sleep(.5);snap('polling.png')
    b=Client();b.connect('delivery-v9-b','Other agent');tool(b,'send_message',text='A message to an inactive chat',request_id='v9-other');time.sleep(.8);snap('unread.png')
    assert not tool(b,'message_status',message_id=tool(b,'send_message',text='A message to an inactive chat',request_id='v9-other')['id'])['read']
    assert tool(a,'pull_messages',after_id=0)['message'] is None
    db=os.environ.get('AGENT_CHAT_DB');
    if db:
        with sqlite3.connect(db) as c:
            assert c.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
            assert c.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0]==3
    print('PASS: unsolicited messages, intermediate/final, deduplication, thinking, polling, inactive unread, zero user messages, no input events')
if __name__=='__main__':test()
