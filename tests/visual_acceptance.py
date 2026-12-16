"""Send actual MCP messages, then exercise the native window with X11 input (Linux)."""
import json, time, sys, os, subprocess
from http_acceptance import Client

def fence(doc):
    return '\n\n```agent-ui\n'+json.dumps(doc,ensure_ascii=False)+'\n```\n'
ref=lambda v:{'var':v}
expr=lambda op,*args:{'op':op,'args':list(args)}

def demo():
    a=Client(); b=Client(); a.connect('research-demo','Research agent'); b.connect('render-demo','Rendering agent')
    a.send('Connection established. I can report results here and receive your latest instruction.')
    a.send(r'''## Mathematical rendering
The math is typeset natively. Inline expressions such as $e^{i\pi}+1=0$ and $\sqrt{x^2+y^2}$ share the text baseline.

$$
\int_0^\infty e^{-x^2}\,dx=\frac{\sqrt{\pi}}{2}
$$

$$
A=\begin{pmatrix} 1 & 2 & 3 \\ 0 & \lambda & 5 \\ 0 & 0 & \lambda^2 \end{pmatrix},\qquad \det(A)=\lambda^3
$$

**Ready for a new instruction.**''')
    doc={'type':'document','state':{'n':4,'details':True,'mode':'Exact'},'children':[
        {'type':'card','title':'Parameter explorer','children':[
            {'type':'slider','var':'n','label':'Problem size','min':1,'max':16,'step':1},
            {'type':'metrics','items':[{'label':'Size','value':ref('n')},{'label':'Quadratic cost','value':expr('pow',ref('n'),2)}]},
            {'type':'select','var':'mode','label':'Algorithm','options':['Exact','Approximate']},
            {'type':'checkbox','var':'details','label':'Show cost comparison'},
            {'type':'if','condition':ref('details'),'then':[{'type':'bars','title':'Relative cost · illustrative','items':[{'label':'Linear','value':ref('n')},{'label':'Quadratic','value':expr('pow',ref('n'),2)}]}]},
            {'type':'row','children':[{'type':'button','label':'Reset','action':{'kind':'reset'}},{'type':'button','label':'Apply parameters','action':{'kind':'send','message':'Run size {{n}}, mode {{mode}}.'}}]}
        ]}
    ]}
    b.send('Adjust the parameters locally. I only receive the instruction when you press the send button.'+fence(doc))
    print('PASS MCP setup, 2 sessions and 3 messages',flush=True)
    return a,b

if __name__=='__main__':
    from Xlib import display, X, XK
    from Xlib.ext import xtest
    from PIL import Image
    from pathlib import Path
    d=display.Display(); w=next(w for w in d.screen().root.query_tree().children if w.get_wm_name()=='Agent Chat')
    g=w.get_geometry(); assert (g.width,g.height)==(1200,850), 'Test uses a 1200×850 window at origin'
    d.set_input_focus(w,X.RevertToParent,X.CurrentTime);d.sync()
    dest=Path(os.environ.get('AGENT_CHAT_EVIDENCE','evidence/v2'));dest.mkdir(parents=True,exist_ok=True)
    def click(x,y):
        xtest.fake_input(d,X.MotionNotify,x=g.x+x,y=g.y+y);xtest.fake_input(d,X.ButtonPress,1);xtest.fake_input(d,X.ButtonRelease,1);d.sync();time.sleep(.35)
    def snap(name):
        im=w.get_image(0,0,g.width,g.height,X.ZPixmap,0xffffffff);Image.frombytes('RGB',(g.width,g.height),im.data,'raw','BGRX').save(dest/name)
    def type_text(text):
        for c in text:
            k=d.keysym_to_keycode(XK.string_to_keysym('space' if c==' ' else c))
            assert k;xtest.fake_input(d,X.KeyPress,k);xtest.fake_input(d,X.KeyRelease,k)
        d.sync();time.sleep(.4)
    a,b=demo();time.sleep(1.0);snap('widgets-initial.png')
    click(484,226);click(953,367);snap('widgets-changed.png')
    assert b.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    click(120,215);time.sleep(2);snap('math.png');click(120,151);time.sleep(.5)
    click(931,561)
    result=b.tool('wait_message',after_id=0,timeout_ms=5000)['structuredContent']['message']
    assert result and result['text']=='Run size 14, mode Approximate.', result
    print('PASS slider, computed state, segmented control, state retained across tabs and explicit send:',result['text'],flush=True)
    assert a.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    b.send('**Received parameters:** '+result['text']+'\n\nThe widget state was sent as an ordinary user message.');time.sleep(.7);snap('roundtrip.png')
    click(120,215);click(650,786);type_text('check math');k=d.keysym_to_keycode(XK.string_to_keysym('Return'));xtest.fake_input(d,X.KeyPress,k);xtest.fake_input(d,X.KeyRelease,k);d.sync();time.sleep(.4)
    r=a.tool('pull_messages',after_id=0)['structuredContent']['message'];assert r and r['text']=='check math',r
    assert b.tool('pull_messages',after_id=result['id'])['structuredContent']['message'] is None
    a.send('**Received.** I have the latest message: `check math`.');time.sleep(.6);snap('conversation.png')
    print('PASS native composer → MCP → native chat; cross-agent isolation',flush=True)
    scene={'type':'document','state':{'r':25},'children':[{'type':'line_chart','title':'Example convergence','labels':['1','2','3','4','5'],'series':[{'name':'Reference','values':[20,13,9,7,5]},{'name':'Candidate','values':[16,9,5,3,2]}]},{'type':'scene','width':320,'height':140,'marks':[{'kind':'rect','at':[18,20],'size':[130,90],'color':'#394552'},{'kind':'line','from':[18,110],'to':[148,20],'color':'#a6c3e8'},{'kind':'circle','center':[225,65],'radius':{'var':'r'},'color':'#a6c3e8'},{'kind':'polyline','points':[[165,115],[225,115],[285,95]],'color':'#83c3a0'}]},{'type':'progress','label':'Completion','value':0.75},{'type':'table','columns':['Case','Value'],'rows':[['A',12],['B',{'op':'pow','args':[3,2]}]]}]}
    a.send('Additional visual primitives:'+fence(scene));time.sleep(.8);snap('visuals.png')
    old=b.credentials.copy();assert b.tool('disconnect_agent')['structuredContent']['disconnected'];b.connect('render-demo','Rendering agent',old['resume_token']);assert b.credentials['session_token']!=old['session_token'];print('PASS reconnect',flush=True)
