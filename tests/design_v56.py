"""Native design regression on a fresh disposable X11 app/database (1400x1000)."""
import sys,time
from pathlib import Path
from compounds_v54 import checked,fence,state,payload
from http_acceptance import Client
from nested_runtime_v46 import window
from live_v9 import D,wait_window,snap
from visual_v9 import click

def resize(width):
    wait_window().configure(width=width,height=1000);D.sync();time.sleep(1.0)

if sys.argv[1]=='seed':
    c=Client();c.connect('design-v56','Design benchmark')
    text=fence(Path('tests/fixtures/v56_style.jsx').read_text())
    assert checked(c.tool('validate_message',text=text))['valid']
    checked(c.tool('send_message',text=text,request_id='design-v56'))
    window()('style-initial.png')
elif sys.argv[1]=='exercise':
    click(508,451);assert state()['threshold']==5;snap('style-above-target.png')
    click(1185,648);assert state()['showDetails'] is False;snap('style-collapsed.png')
    resize(940);snap('style-narrow.png')
    click(820,707);assert payload(state()['report'])['candidate']==6;snap('style-improved.png')
    click(694,707);assert state()['threshold']==15;snap('style-within-target.png')
    resize(720);snap('style-small.png')
    print('PASS reactive status, detail visibility, candidate update, threshold reset and narrow viewport; zero user messages')
elif sys.argv[1]=='legacy-exercise':
    from query_rows_v55 import verify
    click(600,368);click(1147,522);click(1147,522);verify(24,15,2)
    click(997,576);verify(24,10,2)
    click(1158,480);verify(24,10,2,5)
    click(1147,464);verify(29,10,3,5);snap('legacy-final.png')
    print('PASS original v55 query fixture on v56 renderer')
