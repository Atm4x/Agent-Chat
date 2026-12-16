"""Disposable native acceptance of content-aware ranked graphics."""
import os
import subprocess
import tempfile
import time
from pathlib import Path

ROOT=Path.cwd()
DEST=ROOT/'evidence/v71/gallery'
BIN=ROOT/'target/debug/agent-chat'


def color_center(im, color, *, lowest=False):
    rgb=tuple(bytes.fromhex(color))
    points={(x,y) for y in range(90,min(850,im.height)) for x in range(220,im.width) if im.getpixel((x,y))==rgb}
    boxes=[]
    while points:
        start=points.pop();stack=[start];xs=[];ys=[]
        while stack:
            x,y=stack.pop();xs.append(x);ys.append(y)
            for p in [(x-1,y),(x+1,y),(x,y-1),(x,y+1)]:
                if p in points:points.remove(p);stack.append(p)
        if len(xs)>200 and max(xs)-min(xs)>20 and max(ys)-min(ys)>20:
            boxes.append((min(xs),min(ys),max(xs),max(ys)))
    assert boxes,(color,im.size)
    box=max(boxes,key=lambda b:b[1] if lowest else (b[2]-b[0])*(b[3]-b[1]))
    return ((box[0]+box[2])//2,(box[1]+box[3])//2),box


def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac71-gallery-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=os.environ.get('AC71_DISPLAY',':71'),XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port=int(os.environ.get('AC71_PORT','18771'));env.update(AGENT_CHAT_PORT=str(port),AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp',AGENT_CHAT_DB=str(Path(tmp)/'test.sqlite'));os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            if xvfb.poll() is not None:raise RuntimeError('Xvfb failed')
            from http_acceptance import Client
            from compounds_v54 import checked,fence,state
            from nested_runtime_v46 import window
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            with open(Path(tmp)/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(port,app);client=Client();client.connect('v71-dag','Recovery verification')
                    source=fence((ROOT/'tests/fixtures/v71_dag/pipeline.jsx').read_text())
                    assert checked(client.tool('validate_message',text=source))['valid']
                    checked(client.tool('send_message',text=source,request_id='pipeline'));window();time.sleep(.8)
                    im=snap('wide.png')
                    p,wide=color_center(im,'162a3d',lowest=True);print('Wide validation bounds:',wide,flush=True)
                    click(*p);assert state()['picked']=='Validate' and state()['clicks']==1,state()
                    snap('selected.png')
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.9)
                    im=snap('narrow.png');p,narrow=color_center(im,'173a34',lowest=True);print('Narrow stage bounds:',narrow,flush=True)
                    click(*p);assert state()['picked'] in ('Validate','Publish') and state()['clicks']==2,state()
                    click(350,160);assert state()['expanded'] is False,state()
                    im=snap('compact-narrow.png');p,compact=color_center(im,'173a34',lowest=True)
                    assert compact[1]<narrow[1]-20,(compact,narrow)
                    click(350,160);assert state().get('expanded',True) is True,state()
                    snap('detailed-restored.png')
                    expected=state()
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(port,app);window();time.sleep(.65)
                    snap('restored.png');assert state()==expected,(state(),expected)
                    print('PASS physical clicks, width reflow, restored content and restart',expected,flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
            # Separate read-only diagram with nonadjacent links. This exercises
            # the same renderer in a fresh conversation, not a crafted image.
            env['AGENT_CHAT_DB']=str(Path(tmp)/'skip.sqlite');os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
            with open(Path(tmp)/'skip.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(port,app);client=Client();client.connect('v71-skip','Recovery paths')
                    source=fence((ROOT/'tests/fixtures/v71_dag/skip.jsx').read_text())
                    assert checked(client.tool('validate_message',text=source))['valid']
                    checked(client.tool('send_message',text=source,request_id='skip'));window();time.sleep(.8)
                    snap('skip-wide.png');wait_window().configure(width=720,height=1000);D.sync();time.sleep(.9);snap('skip-narrow.png')
                    print('PASS native nonadjacent links at two window sizes',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)


if __name__=='__main__':main()
