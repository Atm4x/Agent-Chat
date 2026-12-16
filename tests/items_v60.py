"""Disposable CPU Rune / X11 / MCP fixture for dynamic chart lists."""
import os, sqlite3, sys, time
from pathlib import Path
from compounds_v54 import checked, fence, state
from http_acceptance import Client
from nested_runtime_v46 import window
from live_v9 import D, wait_window, snap
from visual_v9 import click


def seed():
    c=Client();c.connect('v60-items','Dynamic charts')
    for suffix in ('jsx','json'):
        result=checked(c.tool('validate_message',text=fence(Path('tests/fixtures/v60_items.'+suffix).read_text())))
        assert result['valid'],result
    checked(c.tool('send_message',text=fence(Path('tests/fixtures/v60_items.jsx').read_text()),request_id='v60-items'))
    window()('initial.png')
    print('PASS independent sources validate and native publication',flush=True)


def set_threshold(x,y,value,name):
    click(x,y);time.sleep(.6)
    actual=state();assert actual['threshold']==value,actual
    snap(name);print('PASS physical click, persisted threshold',value,flush=True)


def resize(width,name):
    wait_window().configure(width=width,height=1000);D.sync();time.sleep(1.0);snap(name)
    print('PASS resize',width,flush=True)


if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='click':set_threshold(int(sys.argv[2]),int(sys.argv[3]),int(sys.argv[4]),sys.argv[5])
    elif sys.argv[1]=='resize':resize(int(sys.argv[2]),sys.argv[3])
    elif sys.argv[1]=='restore':
        window()('restored.png');assert state()['threshold']==6,state();print('PASS exact persisted threshold after restart',flush=True)
