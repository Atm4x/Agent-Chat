"""MCP-driven native Choice Cards and Quiz fixture. Images are synthetic charts."""
import base64, io, json, os, time, sys
from pathlib import Path
from PIL import Image, ImageDraw
from Xlib import X, display
from Xlib.ext import xtest
from http_acceptance import Client
DEST=Path(os.environ.get('AGENT_CHAT_EVIDENCE','evidence/v8'));DEST.mkdir(parents=True,exist_ok=True)
def image(kind):
    im=Image.new('RGB',(280,112),'#10151d');d=ImageDraw.Draw(im)
    for i in range(5):d.line((15,18+i*19,265,18+i*19),fill='#263241',width=1)
    if kind=='line':d.line([(15,90),(45,72),(75,81),(105,40),(135,55),(165,29),(195,48),(225,20),(265,30)],fill='#87b6ee',width=4)
    elif kind=='bars':
        for i,v in enumerate([35,62,47,80,54,76]):d.rounded_rectangle((24+i*40,100-v,49+i*40,100),4,fill='#87b6ee')
    elif kind=='table':
        for i in range(4):
            for j in range(3):
                d.rounded_rectangle((20+j*82,12+i*24,94+j*82,30+i*24),2,fill=('#344e70' if i==0 else '#1c2a3a'))
    else:
        for i in range(10):
            for j in range(4):
                k=(i*17+j*31)%120;d.rounded_rectangle((20+i*24,9+j*24,41+i*24,30+j*24),2,fill=(32+k//3,55+k//2,85+k))
    b=io.BytesIO();im.save(b,format='PNG');return 'data:image/png;base64,'+base64.b64encode(b.getvalue()).decode()
def option(id,title,description='',**kw):return dict(id=id,title=title,description=description,**kw)
def fixture():
    return {'type':'document','state':{'tab':'single','view':'','latency':False,'memory':False,'alloc':False},'children':[{'type':'tabs','var':'tab','tabs':[
        {'label':'Visualization','value':'single','children':[{'type':'choice_cards','spec':{'id':'visualization','title':'Choose a visualization','description':'How should the experiment results be presented?','layout':'grid','binding':{'mode':'single','var':'view'},'options':[option('line','Time series','Track changes over time.',image=image('line')),option('bars','Comparison','Compare individual experiments.',image=image('bars')),option('heat','Heat map','Explore two-dimensional patterns.',image=image('heat')),option('table','Data table','Inspect exact values.',image=image('table'))] ,'submit_label':'Send selection'}},{'type':'text','text':'Selected view: {{view}}','tone':'muted'}]},
        {'label':'Metrics','value':'multi','children':[{'type':'choice_cards','spec':{'id':'metrics','title':'Which metrics should I collect?','description':'Select one or two. Changes remain local until submitted.','binding':{'mode':'multiple','vars':{'latency':'latency','memory':'memory','alloc':'alloc'},'min':1,'max':2},'options':[option('latency','Latency','Wall-clock response time and tail percentiles.'),option('memory','Memory','Peak resident set and live bytes.'),option('alloc','Allocations','Allocation counts and requested bytes.')],'submit_label':'Send metrics'}}]},
        {'label':'Knowledge check','value':'quiz','children':[{'type':'quiz','spec':{'title':'Systems programming','questions':[{'id':'q1','prompt':'What does **RAII** tie resource lifetime to?','options':[option('scope','Object lifetime'),option('clock','Wall-clock time'),option('gc','Garbage collection')],'correct':['scope'],'explanation':'RAII releases resources deterministically when the owner is destroyed.'},{'id':'q2','prompt':'Which are properties of a **mutex**?','multiple':True,'options':[option('exclusive','Mutual exclusion'),option('guard','A guard can release the lock on drop'),option('free','Always lock-free')],'correct':['exclusive','guard'],'explanation':'A mutex enforces mutual exclusion; a Rust guard releases the lock on drop. A mutex is not necessarily lock-free.'}]}}]}
    ]}]}
D=display.Display()
W=next(w for w in D.screen().root.query_tree().children if w.get_wm_name()=='Agent Chat');G=W.get_geometry();D.set_input_focus(W,1,0);D.sync()
def click(x,y):
    xtest.fake_input(D,X.MotionNotify,x=x+G.x,y=y+G.y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.6)
def snap(name):
    time.sleep(.7);im=W.get_image(0,0,G.width,G.height,X.ZPixmap,0xffffffff);Image.frombytes('RGB',(G.width,G.height),im.data,'raw','BGRX').save(DEST/name)
if __name__=='__main__':
    a=Client();a.connect('choice-demo','UI explorer');a.send('## Interactive response\nChoose a presentation or configure the metrics. The images are synthetic demonstration charts.\n\n```agent-ui\n'+json.dumps(fixture(),ensure_ascii=False,separators=(',',':'))+'\n```');time.sleep(2);snap('initial.png')
    print('Seeded',G.width,G.height,G.x,G.y,flush=True)
    if 'seed' in sys.argv:sys.exit(0)
    click(893,340);snap('single-selected.png')
    assert a.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    click(1062,669);time.sleep(.7)
    m=a.tool('pull_messages',after_id=0)['structuredContent']['message'];assert json.loads(m['text'])=={'kind':'choice_response','choice_id':'visualization','selected':['bars']},m
    a.tool('ack_message',message_id=m['id']);print('PASS single selected -> explicit MCP send',m['text'],flush=True)
    snap('single-sent.png')
    def top():
        xtest.fake_input(D,X.MotionNotify,x=900+G.x,y=360+G.y)
        for _ in range(12):xtest.fake_input(D,X.ButtonPress,4);xtest.fake_input(D,X.ButtonRelease,4)
        D.sync();time.sleep(.8)
    top();click(465,183);snap('multi-initial.png')
    print('Multi tab opened',flush=True)
    click(600,300);click(600,375);click(600,450);snap('multi-selected.png')
    assert a.tool('pull_messages',after_id=m['id'])['structuredContent']['message'] is None
    click(1062,518);time.sleep(.8)
    m2=a.tool('pull_messages',after_id=m['id'])['structuredContent']['message'];assert json.loads(m2['text'])=={'kind':'choice_response','choice_id':'metrics','selected':['latency','memory']},m2
    a.tool('ack_message',message_id=m2['id']);print('PASS multi-select upper bound, ordered IDs and explicit submit',m2['text'],flush=True)
    top();click(565,183);snap('quiz-initial.png')
    click(600,343);click(968,495);snap('quiz-second.png')
    click(600,343);click(600,398);snap('quiz-answered.png')
    click(1055,495);snap('quiz-result.png')
    assert a.tool('pull_messages',after_id=m2['id'])['structuredContent']['message'] is None
    print('Quiz clicks completed; no MCP send',flush=True)
