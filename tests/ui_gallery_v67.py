"""Disposable native MCP/Rune acceptance of keyed graphics and matrix editing."""
import os
import subprocess
import tempfile
import time
from pathlib import Path

ROOT=Path.cwd()
DEST=ROOT/'evidence/v67/gallery'
BIN=ROOT/'target/debug/agent-chat'


def centers(im, expected):
    # Extract the two authored cell fill colors from actual native pixels.
    colors={(32,37,45),(23,58,52)}
    points={(x,y) for y in range(90,min(650,im.height)) for x in range(220,im.width) if im.getpixel((x,y)) in colors}
    boxes=[]
    while points:
        start=points.pop(); stack=[start]; lo_x=hi_x=start[0];lo_y=hi_y=start[1];count=0
        while stack:
            x,y=stack.pop();count+=1
            lo_x=min(lo_x,x);hi_x=max(hi_x,x);lo_y=min(lo_y,y);hi_y=max(hi_y,y)
            for q in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)]:
                if q in points:points.remove(q);stack.append(q)
        if count>300 and hi_x-lo_x>20 and hi_y-lo_y>20:boxes.append(((lo_x+hi_x)//2,(lo_y+hi_y)//2))
    boxes.sort(key=lambda p:(round(p[1]/8),p[0]))
    assert len(boxes)==expected,(boxes,expected)
    return boxes


def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac67-gallery-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=os.environ.get('AC67_DISPLAY',':67'),XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port=int(os.environ.get('AC67_PORT','18767'));env.update(AGENT_CHAT_PORT=str(port),AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp');os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            from http_acceptance import Client
            from compounds_v54 import checked,fence,state
            from nested_runtime_v46 import window
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            for name in ['interactive','matrix']:
                env['AGENT_CHAT_DB']=str(Path(tmp)/(name+'.sqlite'));os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                with open(Path(tmp)/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(port,app);client=Client();client.connect('v67-'+name,'Keyed graphics')
                        source=fence((ROOT/'tests/fixtures/v67_keys'/f'{name}.jsx').read_text())
                        result=checked(client.tool('validate_message',text=source));assert result['valid'],result
                        checked(client.tool('send_message',text=source,request_id=name));window();time.sleep(.65)
                        im=snap(name+'-initial.png');cells=centers(im,3 if name=='interactive' else 9);print('Initial centers',name,cells,flush=True)
                        if os.environ.get('AC67_CAPTURE_ONLY'):continue
                        if name=='interactive':
                            click(*cells[1]);assert state()['picked']=='b' and state()['total']==8 and state()['clicks']==1,state()
                            snap('interactive-picked.png')
                            click(982,222);assert state()['reverse']==True,state()
                            im=snap('interactive-reversed.png');cells=centers(im,3)
                            click(*cells[0]);assert state()['picked']=='c' and state()['total']==20 and state()['clicks']==2,state()
                            click(1079,222);assert state()['limit']==6,state()
                            im=snap('interactive-filtered.png');cells=centers(im,1)
                            click(*cells[0]);assert state()['picked']=='a' and state()['total']==24 and state()['clicks']==3,state()
                            click(1158,222);assert state()['limit']==20,state()
                            expected=state();snap('interactive-final.png')
                        else:
                            click(*cells[1]);assert state()['bits']==[1,1,1,1,0,1,0,0,1],state()
                            snap('matrix-first-toggle.png')
                            click(*cells[8]);assert state()['bits']==[1,1,1,1,0,1,0,0,0],state()
                            expected=state();snap('matrix-edited.png')
                        wait_window().configure(width=720,height=1000);D.sync();time.sleep(.7);snap(name+'-narrow.png')
                        stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(port,app);window();time.sleep(.65);snap(name+'-restored.png');assert state()==expected,(state(),expected)
                        print('PASS physical interactions and restart',name,expected,flush=True)
                    except Exception:
                        log.seek(0);print(log.read()[-3000:],flush=True);raise
                    finally:stop(app)
        finally:stop(xvfb)


if __name__=='__main__':main()
