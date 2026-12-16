"""Disposable native/MCP acceptance for reactive numeric-vector expressions."""
import json, os, sqlite3, sys
from pathlib import Path
from http_acceptance import Client

def checked(result):
    assert not result.get('isError'), result
    return result['structuredContent']

def fence(source):
    return '```agent-ui\n'+source.strip()+'\n```'

def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
        return json.loads(row[0])[0]['vars'] if row else {}

if sys.argv[1]=='seed':
    client=Client();client.connect('vector-v49','Reactive samples')
    for suffix in ['jsx','json']:
        assert checked(client.tool('validate_message',text=fence(Path('tests/fixtures/v49_vectors.'+suffix).read_text())))['valid']
    assert not checked(client.tool('validate_message',text=fence('state bad=[1,true];<Text>{bad}</Text>')))['valid']
    checked(client.tool('send_message',text=fence(Path('tests/fixtures/v49_vectors.jsx').read_text()),request_id='vectors-v49'))
    from nested_runtime_v46 import window
    window()('initial.png')
    print('PASS JSX/JSON MCP validation and publication')
elif sys.argv[1]=='click':
    from visual_v9 import click
    from live_v9 import snap
    click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state(),flush=True)
    if len(sys.argv)>5:assert state().get('samples')==json.loads(sys.argv[5]),state()
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
elif sys.argv[1]=='restore':
    from nested_runtime_v46 import window
    window()('restored.png');assert state().get('samples')==[2,6,6],state()
    print('PASS persisted vector after restart')
