"""Native MCP fixture for reusable components, flowchart, surface and persistence."""
import json, os, time, sqlite3, sys
from Xlib import X
from Xlib.ext import xtest
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client

def var(name):return {'var':name}
def op(name,*args):return {'op':name,'args':list(args)}
def fixture():
    r2=op('add',op('pow',var('x'),2),op('pow',var('y'),2))
    return {'type':'document','state':{'tab':'flow','node':'','az':35,'el':40},'components':{'Counter':{'parameters':['title'],'state':{'n':2},'children':[{'type':'value','label':{'param':'title'},'value':{'local':'n'}},{'type':'button','label':'Increment','action':{'kind':'set','var':{'local_name':'n'},'value':op('add',{'local':'n'},1)}}]}},'children':[{'type':'tabs','var':'tab','tabs':[{'label':'Pipeline','value':'flow','children':[{'type':'flowchart','spec':{'title':'Event-driven message delivery','selection':'node','nodes':[{'id':'mcp','label':'MCP input','detail':'Receive an unsolicited message.'},{'id':'db','label':'SQLite commit','detail':'Commit once before publication.'},{'id':'wake','label':'Wake event','detail':'Notify the native Rune loop.'},{'id':'ui','label':'Rune display','detail':'Render incoming messages without user input.'}],'edges':[{'from':'mcp','to':'db'},{'from':'db','to':'wake'},{'from':'wake','to':'ui'}]}},{'type':'grid','columns':2,'children':[{'type':'component','name':'Counter','id':'a','args':{'title':'Queue A'}},{'type':'component','name':'Counter','id':'b','args':{'title':'Queue B'}}]}]},{'label':'Surface','value':'surface','children':[{'type':'surface3d','spec':{'title':'Damped radial wave','x_domain':[-3,3],'y_domain':[-3,3],'value':op('div',op('sin',op('mul',2,r2)),op('add',1,r2)),'azimuth':var('az'),'elevation':var('el'),'resolution':25,'height':310}},{'type':'slider','var':'az','label':'Azimuth','min':0,'max':360,'step':1},{'type':'slider','var':'el','label':'Elevation','min':10,'max':85,'step':1}]}]}]}

def click(x,y):
    w=wait_window(); p=D.screen().root.translate_coords(w,0,0)
    xtest.fake_input(D,X.MotionNotify,x=p.x+x,y=p.y+y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(.7)
def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        rows=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC').fetchall()
    return json.loads(rows[0][0])[0]['vars'] if rows else {}
if __name__=='__main__':
    wait_window();time.sleep(.5)
    if 'seed' in sys.argv:
        a=Client();a.connect('visual-v9','UI explorer');tool(a,'send_message',text='## Native reusable UI\nSelect a pipeline node or adjust the mathematical surface.\n\n```agent-ui\n'+json.dumps(fixture(),separators=(',',':'))+'\n```',request_id='v9-visual');time.sleep(1.5);snap('flowchart.png')
    elif 'restored' in sys.argv:
        snap('restored.png');print('Persisted values:',state());assert state().get('tab')=='surface' and state().get('__cmp_a_n')==3 and state().get('__cmp_b_n',2)==2 and state().get('az')!=35
    elif 'click' in sys.argv:
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state())
