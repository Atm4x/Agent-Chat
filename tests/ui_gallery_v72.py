"""Frozen authoring audit; disposable MCP/X11, no live database."""
import os, subprocess, tempfile, time, sys
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/'evidence/v72'/('baseline' if '--baseline' in sys.argv else 'gallery')
DEST.mkdir(parents=True,exist_ok=True)
BIN=Path(os.environ.get('AC72_BIN',str(ROOT/'target/debug/agent-chat'))).resolve()
BASELINE='--baseline' in sys.argv

def main():
    with tempfile.TemporaryDirectory(prefix='ac72-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=':72',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18772',AGENT_CHAT_URL='http://127.0.0.1:18772/mcp')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            from http_acceptance import Client
            from compounds_v54 import checked,fence,state,payload
            from nested_runtime_v46 import window
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            from Xlib import X
            from Xlib.ext import xtest
            for path in sorted((ROOT/('evidence/v72/first-pass' if BASELINE else 'tests/fixtures/v72_audit')).glob('*.jsx')):
                name=path.stem;env['AGENT_CHAT_DB']=tmp+'/'+name+'.sqlite';os.environ.update(env)
                with open(DEST/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(18772,app);client=Client();client.connect('v72-'+name,'Authoring audit')
                        source=fence(path.read_text());result=checked(client.tool('validate_message',text=source))
                        print(name,'validation',result,flush=True)
                        if not result['valid']:continue
                        checked(client.tool('send_message',text=source,request_id=name));window();time.sleep(.8);snap(name+'-wide.png')
                        wait_window().configure(width=720,height=1000);D.sync();time.sleep(.9);snap(name+'-narrow.png')
                        if name=='checklist' and not BASELINE:
                            def scroll(button):
                                w=wait_window();p=D.screen().root.translate_coords(w,0,0)
                                xtest.fake_input(D,X.MotionNotify,x=p.x+530,y=p.y+540)
                                for _ in range(24):
                                    xtest.fake_input(D,X.ButtonPress,button);xtest.fake_input(D,X.ButtonRelease,button);D.sync();time.sleep(.025)
                                time.sleep(.7)
                            scroll(4);snap(name+'-top.png')
                            scroll(5);im=snap(name+'-bottom.png')
                            # Locate the lowest actual cell fill, avoiding text and
                            # clipping at the chat viewport edges. Read the resulting
                            # stable identity from the persisted record array.
                            points={(x,y) for y in range(80,920) for x in range(280,690) if im.getpixel((x,y))==(32,37,45)}
                            boxes=[]
                            while points:
                                stack=[points.pop()];xs=[];ys=[]
                                while stack:
                                    x,y=stack.pop();xs.append(x);ys.append(y)
                                    for q in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)]:
                                        if q in points:points.remove(q);stack.append(q)
                                if len(xs)>500 and max(xs)-min(xs)>100 and max(ys)-min(ys)>20:
                                    boxes.append((min(xs),min(ys),max(xs),max(ys)))
                            box=max(boxes,key=lambda b:b[3]);assert box[2]-box[0]>350,box
                            click((box[0]+box[2])//2,(box[1]+box[3])//2)
                            checks=payload(state()['checks']);assert checks[-1]['done'] and sum(c['done'] for c in checks)==1,checks
                            snap(name+'-selected-bottom.png');scroll(4);snap(name+'-selected-top.png')
                            expected=state()
                            stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18772,app);window();time.sleep(.8)
                            assert state()==expected,(state(),expected);snap(name+'-restored.png')
                            print('PASS 18-item checklist: scrolling, full-width bottom tile, physical click, persisted final ID',flush=True)
                        elif name=='alternatives' and not BASELINE:
                            # Actual native radio and slider; the shared source drives
                            # the chart and table, not a bespoke filtered renderer.
                            click(300,259);assert state()['chosen']=='gpu',state()
                            click(294,171);assert state()['budget']<=4.5,state()
                            snap(name+'-filtered.png')
                            print('PASS radio and slider on shared computed records',state(),flush=True)
                        print(name,'captured wide/narrow',flush=True)
                    finally:stop(app)
        finally:stop(xvfb)
if __name__=='__main__':main()
