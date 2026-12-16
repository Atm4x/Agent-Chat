"""Disposable native/MCP regression for composable slots."""
import os, json, sqlite3, sys
from pathlib import Path
from http_acceptance import Client

def checked(result):
    assert not result.get('isError'), result
    return result['structuredContent']

def fence(source):
    return '```agent-ui\n'+source.strip()+'\n```'

def seed():
    client=Client();client.connect('slots-v48','Composable slots')
    source=Path('tests/fixtures/v48_slots.jsx').read_text()
    text=fence(source)
    assert checked(client.tool('validate_message',text=text))['valid']
    assert not checked(client.tool('validate_message',text=fence('component A(){<Slot/><Slot/>}<A key="a"><Text>Duplicate</Text></A>')))['valid']
    checked(client.tool('send_message',text=text,request_id='slots-v48'))
    from nested_runtime_v46 import window
    window()('initial.png')
    print('PASS native MCP publication',flush=True)

def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
        return json.loads(row[0])[0]['vars'] if row else {}

def exercise():
    from visual_v9 import click
    from live_v9 import snap
    for x,y,key,value in [(491,182,"__cmp_outer_frame_count",3),(880,231,"__cmp_outer_count",6),(505,323,"count",11)]:
        click(x,y)
        assert state().get(key)==value,(key,state())
    assert state()=={'count':11.0,'__cmp_outer_count':6.0,'__cmp_outer_frame_count':3.0},state()
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
    snap('updated.png')
    print('PASS three independent state scopes; no published user messages',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='exercise':exercise()
