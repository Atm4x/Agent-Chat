"""MCP-driven native graphics fixture; use X11 click, drag and screenshot inspection."""
import json, os, sys, time, sqlite3
from Xlib import X
from Xlib.ext import xtest
from PIL import ImageChops
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client

def v(name): return {'var':name}
def op(name,*args): return {'op':name,'args':list(args)}
def fixture():
    a=op('mul',6.283185307179586,v('scene_progress'))
    orbit=[op('add',310,op('mul',105,op('cos',a))),op('add',122,op('mul',87,op('sin',a)))]
    return {'type':'document','state':{'tab':'scene','selected':'','clicks':0,'freq':1},'children':[{'type':'tabs','var':'tab','tabs':[{'label':'Vector scene','value':'scene','children':[{'type':'graphics','spec':{'width':620,'height':244,'title':'Orbital dynamics · local animation','selection':'selected','timeline':{'duration':8,'looping':True},'shapes':[
        {'id':'orbit','geometry':{'kind':'path','start':[415,122],'closed':True,'segments':[{'kind':'cubic','control1':[415,170],'control2':[368,209],'to':[310,209]},{'kind':'cubic','control1':[252,209],'control2':[205,170],'to':[205,122]},{'kind':'cubic','control1':[205,74],'control2':[252,35],'to':[310,35]},{'kind':'cubic','control1':[368,35],'control2':[415,74],'to':[415,122]}]},'stroke':'#45596d','stroke_width':1.5},
        {'id':'axis1','geometry':{'kind':'polyline','points':[[85,122],[535,122]]},'stroke':'#253442','stroke_width':1},
        {'id':'axis2','geometry':{'kind':'polyline','points':[[310,12],[310,232]]},'stroke':'#253442','stroke_width':1},
        {'id':'sun','geometry':{'kind':'circle','center':[310,122],'radius':28},'fill':'#e4ad66','selectable':True,'on_click':{'clicks':op('add',v('clicks'),1)}},
        {'id':'planet','geometry':{'kind':'circle','center':[0,0],'radius':15},'translate':orbit,'fill':'#87b6ee','stroke':'#b9d8fa','stroke_width':1.5,'selectable':True,'on_click':{'clicks':op('add',v('clicks'),1)}},
        {'id':'velocity','geometry':{'kind':'polyline','points':[[0,0],[0,38],[-5,29],[0,38],[5,29]]},'translate':orbit,'rotation':a,'stroke':'#68c4b0','stroke_width':2},
    ]}},{'type':'text','text':'Selected: {{selected}} · Clicks: {{clicks}}'},{'type':'text','text':'Select the central body or the orbiting planet. Start and pause the local clock; no message is sent.','tone':'muted'}]},
    {'label':'Function explorer','value':'plot','children':[{'type':'plot','title':'Damped oscillation','domain':[-8,8],'x_label':'x','y_label':'amplitude','series':[{'name':'Signal','color':'#87b6ee','value':op('div',op('sin',op('mul',v('freq'),v('x'))),op('add',1,op('mul',0.15,op('pow',v('x'),2))))},{'name':'Envelope','color':'#68c4b0','value':op('div',1,op('add',1,op('mul',0.15,op('pow',v('x'),2))))}],'height':250},{'type':'slider','var':'freq','label':'Frequency','min':0.5,'max':4,'step':0.1}]}]}]}

def move(x,y):
    w=wait_window(); p=D.screen().root.translate_coords(w,0,0)
    xtest.fake_input(D,X.MotionNotify,x=p.x+x,y=p.y+y);D.sync()
def click(x,y):
    move(x,y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.45)
def drag(x,y,x2,y2):
    move(x,y);xtest.fake_input(D,X.ButtonPress,1);D.sync()
    for i in range(1,11):move(round(x+(x2-x)*i/10),round(y+(y2-y)*i/10));time.sleep(.025)
    xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.5)
def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        rows=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC').fetchall()
        count=db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]
    return (json.loads(rows[0][0])[0]['vars'] if rows else {},count)
if __name__=='__main__':
    wait_window();time.sleep(.3)
    if 'seed' in sys.argv:
        a=Client();a.connect('graphics-v10','Graphics explorer');tool(a,'send_message',text='## Graphics runtime\nThis vector scene and the function explorer are interactive, with no agent round-trip.\n\n```agent-ui\n'+json.dumps(fixture(),separators=(',',':'))+'\n```',request_id='v10-graphics');time.sleep(1.3);snap('initial.png')
    elif 'click' in sys.argv:
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state())
    elif 'drag' in sys.argv:
        drag(*map(int,sys.argv[2:6]));snap(sys.argv[6]);print(state())
    elif 'snap' in sys.argv:
        snap(sys.argv[2]);print(state())
    elif 'animate' in sys.argv:
        a=snap('animation-a.png');time.sleep(1.4);b=snap('animation-b.png');assert ImageChops.difference(a,b).getbbox();print('PASS: frame changes without input')
