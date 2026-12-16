"""Native reactive chart regression on a fresh disposable X11 app/database."""
import sys,time
from pathlib import Path
from compounds_v54 import checked,fence,state
from http_acceptance import Client
from nested_runtime_v46 import window
from live_v9 import D,wait_window,snap
from visual_v9 import click

def resize(width):
    wait_window().configure(width=width,height=1000);D.sync();time.sleep(1.)
if sys.argv[1]=='seed':
    c=Client();c.connect('charts-v57','Charts benchmark')
    text=fence(Path('tests/fixtures/v57_charts.jsx').read_text())
    assert checked(c.tool('validate_message',text=text))['valid']
    checked(c.tool('send_message',text=text,request_id='charts-v57'))
    window()('initial.png')
    print('PASS native fixture compilation and delivery')
elif sys.argv[1]=='form':
    c=Client();c.connect('report-v57','Report and form')
    text=fence(Path('tests/fixtures/v57_form_report.jsx').read_text())
    result=checked(c.tool('validate_message',text=text));assert result['valid'],result
    checked(c.tool('send_message',text=text,request_id='report-v57'))
    window()('form-wide.png')
    print('PASS signed bars, donut and form fixture compilation and delivery')
elif sys.argv[1]=='fill-form':
    from runtime_v13 import key
    click(780,633)
    for char in 'checked':
        key(char,True);key(char,False)
    time.sleep(.6)
    assert state()['notes']=='checked',state()
    snap('form-valid.png')
    print('PASS valid form state, no automatic submission')
elif sys.argv[1]=='rename':
    from runtime_v13 import key
    click(int(sys.argv[2]),int(sys.argv[3]))
    key('Control_L',True);key('a',True);key('a',False);key('Control_L',False)
    for char in sys.argv[4]:
        name='space' if char==' ' else char
        key(name,True);key(name,False)
    time.sleep(.6)
    assert state()['mode']==sys.argv[4],state()
    snap(sys.argv[5]);print('PASS reactive series name')
elif sys.argv[1]=='click':
    click(int(sys.argv[2]),int(sys.argv[3]));time.sleep(.6)
    assert state()['threshold']==int(sys.argv[4]),state()
    snap(sys.argv[5]);print('PASS threshold',state()['threshold'])
elif sys.argv[1]=='resize':
    resize(int(sys.argv[2]));snap(sys.argv[3]);print('PASS resize',sys.argv[2])
