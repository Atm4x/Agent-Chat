"""Disposable CPU Rune / X11 / MCP fixture for keyed colors and reactive geometry."""
import json, sys, time
from pathlib import Path
from compounds_v54 import checked, fence, state
from http_acceptance import Client
from nested_runtime_v46 import window
from live_v9 import D, wait_window, snap
from visual_v9 import click


def current(mode):
    defaults = {'threshold':20,'reverse':False} if mode=='colors' else {'compact':False,'trackCount':3,'low':30,'high':260,'unrelated':False}
    return defaults | state()


def seed(mode):
    c=Client();c.connect('v63-'+mode,'Chart identity' if mode=='colors' else 'Reactive layout')
    for suffix in ('jsx','json'):
        result=checked(c.tool('validate_message',text=fence(Path('tests/fixtures/v63_'+mode+'.'+suffix).read_text())))
        assert result['valid'],result
    checked(c.tool('send_message',text=fence(Path('tests/fixtures/v63_'+mode+'.jsx').read_text()),request_id='v63-'+mode))
    window();wait_window().configure(width=1400,height=1160);D.sync();time.sleep(1.0);snap(mode+'-initial.png')
    print('PASS independent sources validate and native publication',mode,flush=True)


def exercise_click(mode,x,y,name,expected):
    click(x,y);time.sleep(.7)
    actual=current(mode);assert all(actual.get(k)==v for k,v in expected.items()),(actual,expected)
    snap(name);print('PASS physical click',name,json.dumps(expected),flush=True)


if __name__=='__main__':
    action,mode=sys.argv[1:3]
    if action=='seed':seed(mode)
    elif action=='click':exercise_click(mode,int(sys.argv[3]),int(sys.argv[4]),sys.argv[5],json.loads(sys.argv[6]))
    elif action=='resize':
        wait_window().configure(width=int(sys.argv[3]),height=1000);D.sync();time.sleep(1.);snap(sys.argv[4]);print('PASS resize',sys.argv[3],flush=True)
    elif action=='restore':
        window()(mode+'-restored.png');expected=json.loads(sys.argv[3]);actual=current(mode);assert all(actual.get(k)==v for k,v in expected.items()),actual;print('PASS exact persisted state after restart',mode,flush=True)
