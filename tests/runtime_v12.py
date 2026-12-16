"""Native MCP fixture for syntax presentation, semantic colors and bounded simulation."""
import json, os, sys, time, sqlite3
from PIL import ImageChops
from live_v9 import D, wait_window, snap, tool
from graphics_v10 import click
from http_acceptance import Client

def v(name): return {'var':name}
def op(name,*args): return {'op':name,'args':list(args)}
def eq(a,b): return op('eq',a,b)
def num(name): return v('sim_'+name)
def fixture():
    return {'type':'graphics','spec':{'width':620,'height':240,'title':'Catch the falling orb','simulation':{
        'initial':{'sim_x':100,'sim_y':24,'sim_player':310,'sim_score':0,'sim_misses':0,'sim_speed':100},
        'step':{'sim_y':op('add',num('y'),op('mul',num('speed'),v('sim_dt')))},
        'rules':[{'when':op('and',op('ge',num('y'),205),op('le',op('abs',op('sub',num('x'),num('player'))),60)),
                  'set':{'sim_score':op('add',num('score'),1),'sim_y':24,'sim_x':op('sub',620,num('x')),'sim_speed':op('min',240,op('add',num('speed'),15))}},
                 {'when':op('ge',num('y'),235),'set':{'sim_misses':op('add',num('misses'),1),'sim_y':24,'sim_x':op('sub',620,num('x'))}}],
        'stop_when':op('or',op('ge',num('score'),5),op('ge',num('misses'),3)),
        'controls':[{'label':'← Left','set':{'sim_player':op('max',60,op('sub',num('player'),105))}},
                    {'label':'Right →','set':{'sim_player':op('min',560,op('add',num('player'),105))}}],
        'hud':['Score {{sim_score}} / 5 · Misses {{sim_misses}} / 3','Move the paddle to catch the falling orb. You can also click a lane.']},
        'shapes':[{'id':'field','geometry':{'kind':'rect','at':[0,0],'size':[620,240]},'fill':'#111923'},
                  *[{'id':'lane'+str(i),'geometry':{'kind':'rect','at':[i*155,0],'size':[155,240]},'fill':'#172230' if i%2 else '#131c26','on_click':{'sim_player':i*155+77.5}} for i in range(4)],
                  {'id':'bottom','geometry':{'kind':'polyline','points':[[0,225],[620,225]]},'stroke':'#42566b','stroke_width':1},
                  {'id':'paddle','geometry':{'kind':'rect','at':[op('sub',num('player'),52),208],'size':[104,10]},'fill':'#87b6ee'},
                  {'id':'ball','geometry':{'kind':'circle','center':[num('x'),num('y')],'radius':12},'fill':'#e4bf87','stroke':'#f3d9a8','stroke_width':1.5}]}}

def markup():
    return {'type':'document','state':{'tab':'code'},'children':[{'type':'tabs','var':'tab','tabs':[
        {'label':'Code and metrics','value':'code','children':[{'type':'markdown','text':'The native code block below can be copied without the Markdown fences.\n\n```rust\nfn throughput(bytes: u64, seconds: f64) -> f64 {\n    // Reject invalid measurement intervals.\n    if seconds <= 0.0 { return 0.0; }\n    bytes as f64 / seconds\n}\n```\n\nUse `throughput()` for the next measurement.'},
        {'type':'rich_text','runs':[{'text':'Performance: ','bold':True},{'text':'+10%','tone':'success','bold':True},{'text':' throughput · '},{'text':'-10%','tone':'danger','bold':True},{'text':' latency'}]},
        {'type':'metrics','items':[{'label':'Throughput delta','value':10,'unit':'%','tone':'signed'},{'label':'Latency delta','value':-10,'unit':'%','tone':'signed'}]},
        {'type':'table','columns':['Measurement','Change'],'tones':[None,'signed'],'rows':[['Candidate A','+10%'],['Candidate B','-10%']]}]},
        {'label':'Local mini-game','value':'game','children':[fixture()]}]}]}

if __name__=='__main__':
    wait_window();time.sleep(.4)
    if 'seed' in sys.argv:
        a=Client();a.connect('runtime-v12','Runtime lab');tool(a,'send_message',text='## Reactive runtime\nThis demonstration uses local state only.\n\n```agent-ui\n'+json.dumps(markup(),separators=(',',':'),ensure_ascii=False)+'\n```',request_id='v12-runtime');time.sleep(1.0);snap('code.png')
    elif 'click' in sys.argv:
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4])
    elif 'animate' in sys.argv:
        a=snap('game-a.png');time.sleep(.8);b=snap('game-b.png');assert ImageChops.difference(a,b).getbbox();print('PASS: scene advances without input')
        with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
    elif 'snap' in sys.argv:snap(sys.argv[2])
