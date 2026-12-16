"""Synthetic data, actual MCP and Rune window. Test table, derived state and reusable row templates."""
import os,time,sys,json
from http_acceptance import Client
from pathlib import Path
from PIL import Image
from Xlib import display
R=lambda name:{'var':name}
E=lambda op,*args:{'op':op,'args':list(args)}
F=lambda doc:'\n\n```agent-ui\n'+json.dumps(doc,separators=(',',':'),ensure_ascii=False)+'\n```\n'
DEST=Path(os.environ.get('AGENT_CHAT_EVIDENCE','evidence/v6'));DEST.mkdir(parents=True,exist_ok=True)
D=display.Display()
def find(w):
    if w.get_wm_name()=='Agent Chat': return w
    for ch in w.query_tree().children:
        hit=find(ch)
        if hit is not None:return hit
    return None
W=find(D.screen().root);assert W is not None
G=W.get_geometry()
D.set_input_focus(W,1,0);D.sync()
def click(x,y):
    xtest.fake_input(D,X.MotionNotify,x=x,y=y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.4)
def snap(name):
    im=W.get_image(0,0,G.width,G.height,X.ZPixmap,0xffffffff);Image.frombytes('RGB',(G.width,G.height),im.data,'raw','BGRX').save(DEST/name)
from Xlib import X,XK
from Xlib.ext import xtest

def fixture():
    rows=[('baseline','Baseline',12.4,48,'Reference'),('shards','Exact shards',4.2,32,'Candidate'),('cache','Resident cache',5.7,64,'Candidate'),('hybrid','Hybrid',3.8,80,'Candidate')]
    return {'type':'document','state':{'query':'','sort':'','selected':'shards','scale':1,'tab':'compare'},'derived':{'budget':E('mul',R('scale'),10),'limit':E('mul',R('budget'),2)},'datasets':{'runs':[{'id':i,'values':{'name':n,'latency':l,'memory':m,'status':s}} for i,n,l,m,s in rows]},'children':[
        {'type':'tabs','var':'tab','tabs':[
            {'label':'Compare runs','value':'compare','children':[
                {'type':'input','var':'query','label':'Search experiments','placeholder':'Filter by name or value'},
                {'type':'data_table','dataset':'runs','columns':[{'field':'name','label':'Experiment'},{'field':'latency','label':'Latency','unit':' ms'},{'field':'memory','label':'Memory','unit':' MiB'},{'field':'status','label':'Stage'}],'query':'query','sort':'sort','selection':'selected'},
                {'type':'repeat','dataset':'runs','filter':E('eq',R('item_id'),R('selected')),'children':[
                    {'type':'section','title':'{{item_name}}','description':'Selected experiment · {{item_status}}','children':[
                        {'type':'metrics','items':[{'label':'Latency','value':R('item_latency'),'unit':' ms'},{'label':'Speedup vs baseline','value':E('div',E('round',E('div',1240,R('item_latency'))),100),'unit':'×'},{'label':'Memory','value':R('item_memory'),'unit':' MiB'}]},
                        {'type':'button','label':'Inspect this run','action':{'kind':'send','message':'Inspect experiment {{item_id}} ({{item_latency}} ms).'}}]}]}]},
            {'label':'Cost model','value':'model','children':[
                {'type':'row','children':[{'type':'slider','var':'scale','label':'Workload · {{scale}}×','min':1,'max':4,'step':1},{'type':'value','label':'Computed budget','value':R('budget'),'unit':' ms'}]},
                {'type':'waterfall','title':'Illustrative latency decomposition','unit':' ms','items':[{'label':'Baseline','value':R('limit')},{'label':'Dedup','value':E('mul',R('scale'),-3)},{'label':'Index','value':E('mul',R('scale'),-5)},{'label':'Overhead','value':E('mul',R('scale'),1.2)}]},
                {'type':'callout','title':'Local model','tone':'neutral','children':[{'type':'text','text':'These values are synthetic. Adjust the workload to explore the cost model.'}]},
                {'type':'row','children':[{'type':'button','label':'Back to comparison','action':{'kind':'batch','values':{'tab':'compare','query':'','sort':'latency:asc','selected':'hybrid'}}},{'type':'button','label':'Send budget','action':{'kind':'send','message':'Budget {{budget}} ms; limit {{limit}} ms.'}}]}]},
        ]}]}

if __name__=='__main__':
    a=Client();a.connect('data-explorer','Experiment explorer');a.send('## Experiment explorer\nSort columns, filter experiments and select a row to inspect it. Data are illustrative, not measured results.'+F(fixture()));time.sleep(2);snap('initial.png')
    print('Seeded MCP message',G.width,G.height,flush=True)
    if len(sys.argv)>1 and sys.argv[1]=='seed':sys.exit(0)
    click(704,308);snap('sorted.png')
    click(529,345);snap('selected.png')
    click(660,252)
    for char in 'cache':
        code=D.keysym_to_keycode(XK.string_to_keysym(char));xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code)
    D.sync();time.sleep(.6);snap('filtered.png')
    click(530,345);snap('filtered-selected.png')
    click(604,183);time.sleep(1.6);snap('waterfall.png')
    print('Table clicks, filter, tab navigation',flush=True)
    click(700,248);time.sleep(1.3);snap('waterfall-changed.png')
    assert a.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
    click(972,733);time.sleep(1.6);snap('batch.png')
    # Batch changes four fields; table shows unfiltered rows, sorted by numeric latency, and Hybrid selected.
    click(604,183);time.sleep(1.6);snap('retained-model.png')
    click(1185,733);time.sleep(.8)
    msg=a.tool('pull_messages',after_id=0)['structuredContent']['message'];assert msg['text']=='Budget 40 ms; limit 80 ms.',msg
    a.tool('ack_message',message_id=msg['id']);time.sleep(.6);snap('roundtrip.png')
    print('PASS native slider -> derived values -> chart -> atomic batch/tab -> retained state -> explicit MCP send:',msg['text'],flush=True)

