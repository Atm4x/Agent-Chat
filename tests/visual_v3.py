"""Native-window acceptance fixture; all plotted data are synthetic, not research results."""
import base64, io, json, os, time, sys
from pathlib import Path
from PIL import Image, ImageDraw
from Xlib import display, X, XK
from Xlib.ext import xtest
from http_acceptance import Client

R=lambda name:{'var':name}
E=lambda op,*args:{'op':op,'args':list(args)}
F=lambda doc:'\n\n```agent-ui\n'+json.dumps(doc,separators=(',',':'),ensure_ascii=False)+'\n```\n'
DEST=Path(os.environ.get('AGENT_CHAT_EVIDENCE','evidence/v3'));DEST.mkdir(parents=True,exist_ok=True)
D=display.Display()
W=next(w for w in D.screen().root.query_tree().children if w.get_wm_name()=='Agent Chat')
G=W.get_geometry()
D.set_input_focus(W,X.RevertToParent,X.CurrentTime);D.sync()
def click(x,y):
    xtest.fake_input(D,X.MotionNotify,x=G.x+x,y=G.y+y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.4)
def move(x,y):
    xtest.fake_input(D,X.MotionNotify,x=G.x+x,y=G.y+y);D.sync();time.sleep(.4)
def snap(name):
    im=W.get_image(0,0,G.width,G.height,X.ZPixmap,0xffffffff);Image.frombytes('RGB',(G.width,G.height),im.data,'raw','BGRX').save(DEST/name)
def connect(id,name):
    c=Client();c.connect(id,name);return c

def fixture_image():
    # Compact, deterministic raster fixture of a signal-processing pipeline.
    im=Image.new('RGB',(640,210),'#0c1118');d=ImageDraw.Draw(im)
    for i in range(0,640,20):d.line((i,0,i,210),fill='#182431')
    for i in range(0,210,20):d.line((0,i,640,i),fill='#182431')
    blocks=[(25,70,165,140,'INPUT'),(250,70,390,140,'TRANSFORM'),(475,70,615,140,'OUTPUT')]
    for x,y,x2,y2,name in blocks:
        d.rounded_rectangle((x,y,x2,y2),radius=12,fill='#142537',outline='#699acf',width=2);d.text((x+15,y+25),name,fill='#deecfc')
    for x in (165,390):d.line((x,105,x+85,105),fill='#7cbae9',width=3);d.polygon(((x+85,105),(x+72,98),(x+72,112)),fill='#7cbae9')
    d.text((25,22),'Signal processing / native raster fixture',fill='#a4b9ce');d.text((25,171),'Illustrative pipeline',fill='#8299ae')
    f=io.BytesIO();im.save(f,'PNG',optimize=True);return 'data:image/png;base64,'+base64.b64encode(f.getvalue()).decode()

def seed():
    a=connect('signal-analysis','Signal analysis');time.sleep(.3)
    x=R('x');amp=R('amp');decay=R('decay')
    envelope=E('mul',amp,E('exp',E('mul',E('mul',-1,decay),x)))
    y=E('mul',envelope,E('sin',E('mul',2.4,x)))
    predicted=E('mul',envelope,E('cos',E('mul',2.4,x)))
    d={'type':'document','state':{'amp':1.4,'decay':0.16},'children':[
        {'type':'row','gap':20,'children':[{'type':'slider','var':'amp','label':'Amplitude · {{amp}}','min':0.5,'max':3,'step':0.1},{'type':'slider','var':'decay','label':'Damping · {{decay}}','min':0.05,'max':0.5,'step':0.05}]},
        {'type':'plot','title':'Damped harmonic response','domain':[0,10],'x_label':'Time (s)','y_label':'Displacement','height':228,'series':[{'name':'Signal','value':y,'color':'#78b6fa','band':[E('sub',y,0.12),E('add',y,0.12)]},{'name':'Quadrature','value':predicted,'color':'#62d1b3'},{'name':'Envelope','value':envelope,'color':'#f4b76f','points':True}]},
        {'type':'row','children':[{'type':'button','label':'Reset','action':{'kind':'reset'}},{'type':'button','label':'Apply parameters','action':{'kind':'send','message':'Amplitude {{amp}}, damping {{decay}}.'}}]}
    ]}
    a.send('## Frequency response\nThe model is $y(t)=A e^{-\\lambda t}\\sin(2.4t)$. Explore the synthetic signal and send me your selected parameters.'+F(d))
    b=connect('field-research','Field explorer');x=R('x');y=R('y');z=E('mul',E('sin',E('mul',R('frequency'),x)),E('cos',E('mul',R('frequency'),y)))
    b.send('## Two-dimensional field\nInterference pattern $f(x,y)=\\sin(kx)\\cos(ky)$. Change the frequency to see the spatial structure update.'+F({'type':'document','state':{'frequency':1.5},'children':[{'type':'slider','var':'frequency','label':'Spatial frequency · {{frequency}}','min':0.5,'max':3,'step':0.25},{'type':'heatmap','title':'Field intensity','x_label':'x','y_label':'y','x_domain':[-4,4],'y_domain':[-4,4],'value':z,'resolution':40,'height':265}]}))
    c=connect('vision-demo','Vision / media');img=fixture_image()
    c.send('## Rendered image\nThe following is a real embedded PNG decoded by Rune, not a canvas primitive.'+F({'type':'image','source':img,'alt':'Signal pipeline','caption':'Pipeline overview · PNG attachment preview','height':220})+'\n\nMarkdown image rendering also uses Rune’s decoder:\n\n![Pipeline]('+img+')\n\nBoth previews refer to the same image bytes.')
    time.sleep(2);snap('initial.png')
    return a,b,c
if __name__=='__main__':
    from PIL import ImageChops
    a,b,c=seed()
    print('PASS 3 agent sessions and native plot/heatmap/image messages',flush=True)
    move(716,417);snap('hover.png')
    click(579,209);move(710,405);snap('changed.png')
    initial=Image.open(DEST/'initial.png').crop((415,334,1110,559))
    changed=Image.open(DEST/'changed.png').crop((415,334,1110,559))
    assert ImageChops.difference(initial,changed).getbbox(), 'Plot should change on local input'
    assert a.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    click(110,145);time.sleep(.6);snap('heatmap.png')
    click(570,209);time.sleep(.6);snap('heatmap-changed.png')
    im1=Image.open(DEST/'heatmap.png').crop((415,305,1108,565));im2=Image.open(DEST/'heatmap-changed.png').crop((415,305,1108,565))
    assert ImageChops.difference(im1,im2).getbbox(), 'Heatmap should change on local input'
    assert b.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    click(110,265);time.sleep(1.2);snap('images.png')
    im=Image.open(DEST/'images.png')
    assert im.getpixel((550,280))[2]>im.getpixel((550,280))[0], 'Embedded raster must be visible'
    click(110,205);time.sleep(.5);snap('restored.png')
    click(1046,668)
    time.sleep(.6);snap('sent.png')
    r=a.tool('wait_message',after_id=0,timeout_ms=5000)['structuredContent']['message']
    assert r and r['text']=='Amplitude 3, damping 0.16.' and not r['read'],r
    assert b.call('ack_message',agent_id='signal-analysis',session_token=b.credentials['session_token'],message_id=r['id'])['isError']
    time.sleep(.4);snap('pulled.png')
    assert a.tool('ack_message',message_id=r['id'])['structuredContent']['read']
    time.sleep(.6);snap('read.png')
    assert ImageChops.difference(Image.open(DEST/'sent.png'),Image.open(DEST/'read.png')).getbbox(), 'Receipt must update native view'
    assert a.tool('ack_message',message_id=r['id'])['structuredContent']['read']
    hidden=b.send('New update in a different conversation.')['id']
    assert not b.tool('message_status',message_id=hidden)['structuredContent']['read']
    assert b.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    assert c.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    a.send('**Parameters received.** I have the latest instruction: `'+r['text']+'`\n\nThe graph was recalculated locally before you sent the message. No full history was transmitted.');time.sleep(.8);snap('roundtrip.png')
    click(110,145);time.sleep(.6)
    assert b.tool('message_status',message_id=hidden)['structuredContent']['read']
    print('PASS exact read acknowledgement, GUI update, agent isolation, unread tab and opened status',flush=True)
    old=a.credentials.copy();assert a.tool('disconnect_agent')['structuredContent']['disconnected'];a.connect('signal-analysis','Signal analysis',old['resume_token']);assert a.credentials['session_token']!=old['session_token']
    print('PASS reactive plot and heatmap, native image, state retained across tabs, explicit send and isolation, reconnect: '+r['text'],flush=True)
