"""Screenshot evidence and actual MCP/native GUI roundtrip for v4."""
import os,time,concurrent.futures,sys,json
from pathlib import Path
from http_acceptance import Client
from presence_v4 import until,listening,same_agent
from visual_v3 import D,W,G,click,snap,R,E,F,DEST
from Xlib import X,XK
from Xlib.ext import xtest

def doc_form():
    return {'type':'document','state':{'mode':'exact','budget':4,'confirm':False,'details':False,'tab':'setup','private':'not transmitted'},'children':[
        {'type':'tabs','var':'tab','tabs':[
          {'label':'Configuration','value':'setup','children':[{'type':'form','title':'Run parameters','submit_label':'Send configuration','fields':[{'var':'mode'},{'var':'budget','min':1,'max':16},{'var':'confirm','required':True}],'children':[
            {'type':'radio','var':'mode','label':'Execution method','options':[{'label':'Exact','value':'exact','description':'Deterministic result'},{'label':'Approximate','value':'approx','description':'Bounded estimation'}]},
            {'type':'slider','var':'budget','label':'Budget · {{budget}}','min':1,'max':16},
            {'type':'switch','var':'confirm','label':'Confirm configuration','description':'Send only these selected parameters'}]}]},
          {'label':'Distribution','value':'stats','children':[{'type':'donut','title':'Estimated resource breakdown','items':[{'label':'Core','value':R('budget')},{'label':'Index','value':5},{'label':'Cache','value':2},{'label':'Transport','value':1}]}, {'type':'disclosure','var':'details','title':'How the estimates were calculated','children':[{'type':'markdown','text':'These values are synthetic. $p_i=v_i/\\sum_j v_j$.'}]}]}]}]}

def doc_curve():
    t=R('t'); amp=R('a'); b=R('b'); return {'type':'document','state':{'a':3,'b':2},'children':[
       {'type':'section','title':'Curve parameters','description':'Explore a Lissajous family locally.','children':[{'type':'row','children':[{'type':'slider','var':'a','label':'Frequency X · {{a}}','min':1,'max':5},{'type':'slider','var':'b','label':'Frequency Y · {{b}}','min':1,'max':5}]}]},
       {'type':'parametric','title':'Lissajous curves','domain':[0,6.28318530718],'height':250,'x_label':'x(t)','y_label':'y(t)','series':[{'name':'Signal A','x':E('sin',E('mul',amp,t)),'y':E('sin',E('mul',b,t)),'color':'#78b6fa'},{'name':'Phase shifted','x':E('mul',0.8,E('sin',E('add',E('mul',amp,t),0.4))),'y':E('sin',E('mul',b,t)),'color':'#62d1b3'}]}]}

if __name__=='__main__':
    a=Client();a.connect('a-configuration','Experiment planner');a.send('## Configure an experiment\nSelect the method and budget, then send the configuration. You can inspect the estimated distribution without contacting me.'+F(doc_form()))
    b=Client();b.connect('b-geometry','Geometry lab');b.send('## Parametric geometry\nThe trajectory is $x(t)=\\sin(at),\\;y(t)=\\sin(bt)$.'+F(doc_curve()))
    time.sleep(2);snap('form-initial.png');print('Seeded messages; screenshots ready',flush=True)
    if len(sys.argv)>1 and sys.argv[1]=='seed':sys.exit(0)
    # Coordinates verified against the actual 1200x850 window for the v4 layout.
    # Exercise via manual coordinates in the acceptance script below.
    observer=same_agent(a)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        future=pool.submit(a.tool,'wait_message',after_id=0,timeout_ms=20000)
        until(lambda:listening(observer));time.sleep(.4);snap('listening.png')
        click(365,368);click(510,440);click(1096,485);snap('form-ready.png')
        assert listening(observer)
        click(482,204);time.sleep(.5);snap('distribution.png')
        assert listening(observer)
        click(650,508);time.sleep(.3);snap('details.png')
        click(385,204);time.sleep(.4);snap('form-restored.png')
        click(1026,563)
        result=future.result(timeout=3)['structuredContent']['message'];assert result and not result['read'],result
        assert not listening(observer)
        data=json.loads(result['text'].split('\n',1)[1]); assert data['form']=='Run parameters' and data['values']['confirm'] is True and data['values']['mode']=='approx',data
        assert data['values']['budget']>4 and 'private' not in data['values'],data
        time.sleep(.5);snap('not-listening-unread.png')
        assert observer.tool('ack_message',message_id=result['id'])['structuredContent']['read'];time.sleep(.4);snap('read.png')
        print('PASS wait -> form submission -> not listening -> explicit acknowledgement',data,flush=True)
    click(110,208);time.sleep(.6);snap('parametric.png')
    click(550,267);time.sleep(.5);snap('parametric-changed.png')
    from PIL import Image,ImageChops
    assert ImageChops.difference(Image.open(DEST/'parametric.png').crop((410,362,1090,612)),Image.open(DEST/'parametric-changed.png').crop((410,362,1090,612))).getbbox()
    print('PASS native parameterized curves react to GUI control; local tab/radio/slider/switch state retained; form sends only whitelisted state',flush=True)
