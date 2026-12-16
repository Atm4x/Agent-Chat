"""Disposable native/MCP transaction and adaptive choice acceptance."""
import json, os, sqlite3, sys, time
from pathlib import Path
from compounds_v54 import checked, fence
from http_acceptance import Client
from nested_runtime_v46 import window, state
from live_v9 import D, wait_window, snap
from visual_v9 import click

def verify_no_send():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0] == 0

def send_fixture(name, files):
    c=Client();c.connect(name,name)
    for path in files:
        result=checked(c.tool('validate_message',text=fence(Path(path).read_text())))
        assert result['valid'], result
    checked(c.tool('send_message',text=fence(Path(files[0]).read_text()),request_id=name))
    window()('initial.png' if name=='transactions-v58' else 'choices-wide.png')
    verify_no_send()
    print('PASS native validation and delivery:',name,flush=True)

def check_tx(expected_total, ids, score, selected):
    actual=state(); assert actual['vars']['total']==expected_total,actual
    assert actual['vars']['selected']==selected,actual
    rows=actual['collections']['runs']; assert [r['id'] for r in rows]==ids,actual
    if score is not None:assert next(r for r in rows if r['id']=='a')['values']['score']==score,actual
    verify_no_send();print('PASS persisted candidate',json.dumps(actual),flush=True)

if sys.argv[1]=='seed':send_fixture('transactions-v58',['tests/fixtures/v58_transaction.jsx','tests/fixtures/v58_transaction.json'])
elif sys.argv[1]=='choices':send_fixture('choices-v58',['tests/fixtures/v58_choices.jsx'])
elif sys.argv[1]=='click':
    click(int(sys.argv[2]),int(sys.argv[3]));time.sleep(.4);snap(sys.argv[4]);args=json.loads(sys.argv[5]);check_tx(*args)
elif sys.argv[1]=='restore':
    window()('restored.png');check_tx(*json.loads(sys.argv[2]))
elif sys.argv[1]=='resize':
    wait_window().configure(width=int(sys.argv[2]),height=1000);D.sync();time.sleep(1.0);snap(sys.argv[3]);verify_no_send()
elif sys.argv[1]=='choice':
    click(int(sys.argv[2]),int(sys.argv[3]));time.sleep(.4);snap(sys.argv[4]);assert state()['vars']['view']==sys.argv[5],state();verify_no_send();print('PASS selection',sys.argv[5])
