"""Disposable MCP/Rune native composition fixture."""
import json, os, sys, time, sqlite3
from http_acceptance import Client

def var(name): return {'var':name}
def fixture():
    return {'type':'document','state':{'slide':'latency','samples':4,'root':True,'detail':False},'children':[
        {'type':'carousel','var':'slide','slides':[
            {'label':'Latency','value':'latency','children':[
                {'type':'box','style':{'background':'panel','padding':14,'radius':10},'children':[
                    {'type':'tooltip','text':'Median latency in milliseconds','children':[{'type':'value','label':'Median latency','value':2.4,'unit':'ms'}]},
                    {'type':'value','label':'Samples','value':var('samples')},
                    {'type':'popover','label':'Configure samples','children':[{'type':'text','text':'Sampling configuration','tone':'heading'},{'type':'slider','var':'samples','label':'Samples','min':1,'max':10,'step':1},{'type':'button','label':'Set to eight','action':{'kind':'set','var':'samples','value':8}}]}]}]},
            {'label':'Evidence','value':'evidence','children':[{'type':'disclosure','var':'root','title':'Experiment','indent':True,'children':[{'type':'value','label':'Samples','value':var('samples')},{'type':'disclosure','var':'detail','title':'Raw observations','indent':True,'children':[{'type':'table','columns':['Trial','Result'],'rows':[['A',2.4],['B',2.6]]}]}]}]}]}]}

def block(doc): return '```agent-ui\n'+json.dumps(doc,separators=(',',':'))+'\n```'
def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
    return json.loads(row[0])[0]['vars'] if row else {}

if __name__=='__main__':
    if 'seed' in sys.argv or 'gui' in sys.argv:
        a=Client();a.connect('composition-v43','Composition');doc=fixture()
        assert a.tool('validate_message',text=block(doc))['structuredContent']['valid']
        a.send('### Experiment review\n\n'+block(doc));print('PASS MCP compile and send',flush=True)
        from live_v9 import D,wait_window,snap
        from Xlib import X
        w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5);snap('initial.png')
        if 'gui' in sys.argv:
            from visual_v9 import click
            from Xlib import XK
            from Xlib.ext import xtest
            p=D.screen().root.translate_coords(w,0,0)
            xtest.fake_input(D,X.MotionNotify,x=p.x+500,y=p.y+188);D.sync();time.sleep(1.5);snap('tooltip-final.png')
            click(514,342);snap('popup-final.png')
            click(514,479);snap('popup-updated-final.png');assert state()['samples']==8
            code=D.keysym_to_keycode(XK.string_to_keysym('Escape'))
            xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code);D.sync();time.sleep(.7);snap('closed-final.png')
            click(1202,130);snap('evidence-final.png');assert state()['slide']=='evidence'
            click(550,278);snap('expanded-final.png');assert state()['detail'] is True
            click(449,130);snap('returned-final.png');assert state()=={'detail':True,'samples':8.,'slide':'latency'}
            with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
                assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
            print('PASS local popup edit, Escape, page navigation, nested disclosure, persisted shared state; zero user messages',flush=True)
    elif 'click' in sys.argv:
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state(),flush=True)
    elif 'escape' in sys.argv:
        from live_v9 import D,snap
        from Xlib import X,XK
        from Xlib.ext import xtest
        code=D.keysym_to_keycode(XK.string_to_keysym('Escape'))
        xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code);D.sync();time.sleep(.7);snap(sys.argv[2]);print(state(),flush=True)
    elif 'hover' in sys.argv:
        from live_v9 import D,snap,wait_window
        from Xlib import X
        from Xlib.ext import xtest
        w=wait_window();p=D.screen().root.translate_coords(w,0,0)
        xtest.fake_input(D,X.MotionNotify,x=p.x+int(sys.argv[2]),y=p.y+int(sys.argv[3]));D.sync();time.sleep(1.5);snap(sys.argv[4]);print(state(),flush=True)
