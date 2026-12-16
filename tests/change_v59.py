"""Disposable CPU Rune / X11 / MCP fixture. Never point at a live user database."""
import json, os, sqlite3, sys, time
from pathlib import Path
from Xlib import X, XK
from Xlib.ext import xtest
from compounds_v54 import checked, fence
from http_acceptance import Client
from nested_runtime_v46 import window, state
from live_v9 import D, wait_window, snap
from visual_v9 import click


def verify_no_send():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0] == 0


def seed():
    c=Client();c.connect('v59-review','Review controls')
    for path in ['tests/fixtures/v59_change.jsx','tests/fixtures/v59_change.json']:
        r=checked(c.tool('validate_message',text=fence(Path(path).read_text())))
        assert r['valid'],r
        print('PASS validate',path,flush=True)
    checked(c.tool('send_message',text=fence(Path('tests/fixtures/v59_change.jsx').read_text()),request_id='v59-review'))
    window()('initial.png')
    verify_no_send()


def candidate():
    actual=state();v=actual['vars'];rows=actual['collections']['rows']
    assert v['threshold']==7 and v['count']==1 and v['previous']==2,actual
    assert v.get('enabled',False)==False,actual
    assert [r['id'] for r in rows]==['b','a'],actual
    assert rows[0]['values']['score']==5 and rows[1]['values']['score']==7,actual
    return actual


def exercise():
    click(975,178);time.sleep(.4);snap('changed.png');before=candidate()
    click(461,218);time.sleep(.4);snap('rejected.png')
    assert state()==before,state()
    click(650,288)
    for ch in 'reviewed':
        key=D.keysym_to_keycode(XK.string_to_keysym(ch))
        xtest.fake_input(D,X.KeyPress,key);xtest.fake_input(D,X.KeyRelease,key);D.sync();time.sleep(.12)
    time.sleep(.5);snap('edited.png');actual=candidate()
    assert actual['vars']['note']=='reviewed' and actual['collections']['rows'][1]['values']['label']=='reviewed',actual
    click(1154,408);time.sleep(.4);actual=candidate();assert actual['vars']['sorting']=='score:asc',actual
    click(560,486);time.sleep(.4);actual=candidate();assert actual['vars']['selected']=='a',actual
    snap('sorted-selected.png');verify_no_send();print('PASS slider, rollback, text edit, sorting, selection',json.dumps(actual),flush=True)
    wait_window().configure(width=720,height=1000);D.sync();time.sleep(1.0);snap('narrow.png');assert state()==actual;verify_no_send()
    print('PASS narrow state retained',flush=True)


def restore():
    window()('restored.png');actual=candidate();assert actual['vars']['note']=='reviewed' and actual['vars']['selected']=='a' and actual['vars']['sorting']=='score:asc',actual
    assert actual['collections']['rows'][1]['values']['label']=='reviewed',actual
    verify_no_send();print('PASS persisted exact candidate',json.dumps(actual),flush=True)


if __name__=='__main__':
    {'seed':seed,'exercise':exercise,'restore':restore}[sys.argv[1]]()
