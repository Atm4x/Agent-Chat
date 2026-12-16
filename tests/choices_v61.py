"""Disposable CPU Rune / X11 / MCP fixture for keyed dynamic choices."""
import json, sys, time
from pathlib import Path
from compounds_v54 import checked, fence, state
from http_acceptance import Client
from nested_runtime_v46 import window
from live_v9 import D, wait_window, snap
from visual_v9 import click


def current():
    return {'selected': 'a', 'threshold': 20, 'reverse': False, 'count': 0, 'previous': '', **state()}


def seed():
    c=Client();c.connect('v61-choices','Dynamic choices')
    for suffix in ('jsx','json'):
        result=checked(c.tool('validate_message',text=fence(Path('tests/fixtures/v61_choices.'+suffix).read_text())))
        assert result['valid'],result
    checked(c.tool('send_message',text=fence(Path('tests/fixtures/v61_choices.jsx').read_text()),request_id='v61-choices'))
    window()('initial.png')
    print('PASS independent sources validate and native publication',flush=True)


def exercise_click(x,y,name,expected):
    click(x,y);time.sleep(.6)
    actual=current();assert all(actual.get(k)==v for k,v in expected.items()),(actual,expected)
    snap(name);print('PASS physical click',name,json.dumps(expected),flush=True)


if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='click':exercise_click(int(sys.argv[2]),int(sys.argv[3]),sys.argv[4],json.loads(sys.argv[5]))
    elif sys.argv[1]=='resize':
        wait_window().configure(width=int(sys.argv[2]),height=1000);D.sync();time.sleep(1.);snap(sys.argv[3]);print('PASS resize',sys.argv[2],flush=True)
    elif sys.argv[1]=='restore':
        window()('restored.png');expected=json.loads(sys.argv[2]);actual=current();assert all(actual.get(k)==v for k,v in expected.items()),actual;print('PASS exact persisted selection and state after restart',flush=True)
