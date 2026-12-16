"""Local history acceptance. Use a fresh disposable DB, not user history.
The large tool runs are synthetic stress fixtures; ordinary checkpoints and new
messages are sent through real MCP. GUI actions require the 1440x1000 X11 fixture.
"""
import json, os, sqlite3, sys, time
from pathlib import Path
from http_acceptance import Client
from live_v9 import D, wait_window, snap, tool
from Xlib import X
import pyautogui as pg

DB=Path(os.environ['AGENT_CHAT_DB'])
BASE=Path(os.environ['AC24_TEST_DIR'])
AGENT='history-v24'

def seed():
    a=Client();a.connect(AGENT,'A · History agent')
    tool(a,'send_message',text='**Original checkpoint.** Archive test begins here.',request_id='first')
    n=0
    for batch,count in enumerate((520,300,300,300)):
        with sqlite3.connect(DB) as db:
            for i in range(count):
                command=f'rg -n "symbol_{i}" src/module_{batch}.rs'
                call=dict(operation=dict(kind='terminal',backend='sh',command=command,timeout_seconds=30),root='/disposable/history-fixture',status='succeeded',expires_at=0,stdout=f'archived-result-{n:04d} · synthetic fixture output',stderr='',exit_code=0,elapsed_ms=4)
                cur=db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?,'tool',?,?)",(AGENT,json.dumps(call),f'fixture-{n}'))
                db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?,?, 'succeeded',0)",(cur.lastrowid,'synthetic-history-fixture'))
                n+=1
        tool(a,'send_message',text=f'**Checkpoint {batch+1}.** Completed {count} recorded calls in this fixture group.',request_id=f'checkpoint-{batch}',kind='intermediate' if batch<3 else 'final')
        if batch<3:
            for i in range(20):
                tool(a,'send_message',text=f'History fixture checkpoint {batch+1}.{i+1}: saved investigation notes.',request_id=f'ordinary-{batch}-{i}',kind='intermediate')
    b=Client();b.connect('history-v24-other','B · Other agent')
    tool(b,'send_message',text='archived-result-0519 · this is another conversation',request_id='other')
    (BASE/'client.json').write_text(json.dumps(a.credentials));os.chmod(BASE/'client.json',0o600)
    assert n==1420
    time.sleep(1.0);snap('latest.png');print('PASS: 1420 synthetic tool calls in four groups; 65 real MCP checkpoints; separate chat',flush=True)

def client():
    a=Client();a.credentials=json.loads((BASE/'client.json').read_text());return a

def click(x,y):
    w=wait_window();origin=D.screen().root.translate_coords(w,0,0)
    pg.click(x+origin.x,y+origin.y);time.sleep(.45)

def newer_message():
    a=client();tool(a,'send_message',text='**New live message.** Arrived during archive browsing.',request_id='late')
    time.sleep(.8);snap('archive-new-message.png')
    with sqlite3.connect(DB) as db:
        seen=db.execute('SELECT seen FROM agents WHERE id=?',(AGENT,)).fetchone()[0]
        mid=db.execute("SELECT id FROM messages WHERE agent=? AND request_id='late'",(AGENT,)).fetchone()[0]
        assert seen<mid, (seen,mid)
    print('PASS: new message remains unread during archive browsing',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='click':click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4])
    elif sys.argv[1]=='search':
        click(int(sys.argv[2]),int(sys.argv[3]));pg.write(sys.argv[4],interval=.02);pg.press('enter');time.sleep(.6);snap('search.png')
    elif sys.argv[1]=='newer':newer_message()
    elif sys.argv[1]=='snap':snap(sys.argv[2])
