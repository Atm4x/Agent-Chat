"""Native Rune/MCP keyboard + repeated geometry acceptance fixture."""
import json, os, sys, time, sqlite3
from Xlib import X, XK
from Xlib.ext import xtest
from live_v9 import D, wait_window, snap, tool
from graphics_v10 import click
from http_acceptance import Client

def v(n): return {'var':n}
def op(n,*a): return {'op':n,'args':list(a)}
def fixture():
    p=v('sim_player'); n=v('sim_targets'); idx=v('shape_index'); last=op('add',55,op('mul',56,op('sub',n,1)))
    near=op('and',op('gt',n,0),op('le',op('abs',op('sub',p,last)),31))
    return {'type':'graphics','spec':{'width':620,'height':240,'title':'Target run · keyboard arcade',
        'simulation':{'initial':{'sim_player':55,'sim_targets':10,'sim_pulses':0,'sim_selected':-1},'keyboard':[{'key':'left'},{'key':'right'},{'key':'a'},{'key':'d'},{'key':'space','press':{'sim_pulses':op('add',v('sim_pulses'),1),'sim_targets':op('if',near,op('sub',n,1),n)}}],
        'step':{'sim_player':op('min',565,op('max',55,op('add',p,op('mul',op('mul',180,v('sim_dt')),op('sub',op('if',op('or',v('sim_key_right'),v('sim_key_d')),1,0),op('if',op('or',v('sim_key_left'),v('sim_key_a')),1,0))))))},
        'stop_when':op('eq',n,0),'hud':['Targets remaining: {{sim_targets}} / 10 · Pulses: {{sim_pulses}}','Position: {{sim_player}} · Inspected target: {{sim_selected}}','Move with arrows or A/D. Press Space under the rightmost target.']},
        'shapes':[{'id':'field','geometry':{'kind':'rect','at':[0,0],'size':[620,240]},'fill':'#111923'},
        {'id':'lane','geometry':{'kind':'polyline','points':[[30,196],[590,196]]},'stroke':'#42566b','stroke_width':1},
        {'id':'target','repeat':{'count':n,'limit':10},'geometry':{'kind':'circle','center':[op('add',55,op('mul',56,idx)),75],'radius':15},'fill':'#e4bf87','stroke':'#f3d9a8','stroke_width':1.5,'on_click':{'sim_selected':idx}},
        {'id':'player','geometry':{'kind':'rect','at':[op('sub',p,19),174],'size':[38,16]},'fill':'#87b6ee'},
        {'id':'beam','geometry':{'kind':'polyline','points':[[p,164],[p,104]]},'stroke':'#68c4b0','stroke_width':2,'visible':v('sim_key_space')},
        {'id':'aim','geometry':{'kind':'circle','center':[last,75],'radius':22},'stroke':'#68c4b0','stroke_width':1.5,'visible':op('gt',n,0)}]}}

def key(name,down):
    code=D.keysym_to_keycode(XK.string_to_keysym(name));assert code
    xtest.fake_input(D,X.KeyPress if down else X.KeyRelease,code);D.sync()
def press(name,seconds=.1):
    key(name,True);time.sleep(seconds);key(name,False);time.sleep(.4)

def seed():
    wait_window();a=Client();a.connect('runtime-v13','Interactive lab');tool(a,'send_message',text='## Keyboard arcade\nA complete scene is described by one bounded DSL document. Click Play, then the scene.\n\n```agent-ui\n'+json.dumps(fixture(),separators=(',',':'))+'\n```',request_id='v13-game');time.sleep(1.3);snap('initial.png')

def native_acceptance():
    seed()
    def paddle_x(im):
        xs=[x for x in range(463,1083) if im.getpixel((x,386))==(135,182,238)]
        assert len(xs)>=30, xs
        return sum(xs)/len(xs)
    initial=snap('initial.png');x0=paddle_x(initial)
    click(482,470);click(686,279);selected=snap('selected.png')
    assert paddle_x(selected)==x0
    press('Right',3.4);moved=snap('moved.png');x1=paddle_x(moved);assert x1>x0+300,(x0,x1)
    time.sleep(.5);assert paddle_x(snap('released.png'))==x1
    press('space',.9);shot=snap('shot.png')
    assert moved.getpixel((1022,279))==(228,191,135) and shot.getpixel((1022,279))!=(228,191,135), 'rightmost repeated target was not removed'
    assert shot.getpixel((966,279))==(228,191,135)
    press('Left',.55);x2=paddle_x(snap('release-midfield.png'));assert x2<x1-30 and x2>x0+30
    time.sleep(.5);assert paddle_x(snap('release-still.png'))==x2
    key('Left',True);time.sleep(.25);click(570,935);x3=paddle_x(snap('focus-lost.png'));assert x3<x2
    time.sleep(.6);assert paddle_x(snap('focus-lost-still.png'))==x3
    key('Left',False);press('Left',.7);press('space',.2);composer=snap('composer.png');assert paddle_x(composer)==x3
    assert composer.getpixel((966,279))==(228,191,135)
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
        assert db.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0]==1
    print('PASS: unsolicited MCP fixture; held key movement; release; repeat object removal; composer isolation; zero user messages',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='accept':native_acceptance()
    elif sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='click':click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4])
    elif sys.argv[1]=='press':press(sys.argv[2],float(sys.argv[3]));snap(sys.argv[4])
    elif sys.argv[1]=='snap':snap(sys.argv[2])
