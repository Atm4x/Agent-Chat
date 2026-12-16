"""Disposable native acceptance for DAG viewport and keyboard focus."""
import os, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v77/native';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac77-graphics-') as tmp:
        env=dict(os.environ,DISPLAY=':177',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18777',AGENT_CHAT_URL='http://127.0.0.1:18777/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5);assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from nested_runtime_v46 import window,state
            from visual_v9 import click
            from compounds_v54 import fence
            from Xlib import X,XK
            from Xlib.ext import xtest
            import numpy as np
            def key(name):
                code=D.keysym_to_keycode(XK.string_to_keysym(name));assert code,name
                xtest.fake_input(D,X.KeyPress,code);xtest.fake_input(D,X.KeyRelease,code);D.sync();time.sleep(.35)
            def region(im,color):
                pix=np.asarray(im).astype(int);rgb=np.array(color)
                match=np.max(np.abs(pix-rgb),axis=2)<=3
                ys,xs=np.where(match);assert len(xs)>200,(color,len(xs))
                return (int(np.median(xs)),int(np.median(ys)))
            def check(expected,n):
                s=state();assert s['vars']['chosen']==expected and s['vars']['clicks']==n,s
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18777,app);client=Utf8Client();client.connect('keyboard-dag','Release review');source=fence((ROOT/'tests/fixtures/v77_keyboard/dense.jsx').read_text());assert tool(client,'validate_message',text=source)['valid'];tool(client,'send_message',text=source,request_id='review');window();time.sleep(.6)
                    initial=snap('wide.png')
                    # Click the unique authored color, not an assumed window coordinate.
                    x,y=region(initial,(24,52,76));click(x,y);check('A',1)
                    # Resize while retaining the scene's focus; physical arrow events reveal far-right source.
                    wait_window().configure(width=620,height=1000);D.sync();time.sleep(.8);snap('narrow-initial.png')
                    for _ in range(4):key('Right')
                    snap('keyboard-right.png');key('Return');check('E',2)
                    key('End');snap('keyboard-bottom.png');key('space');check('Publish',3);snap('selected.png')
                    saved=state();stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18777,app);window();time.sleep(.5);assert state()==saved;snap('restored.png')
                    print('PASS native physical click, four Right keys, Enter, End, Space, exact three mutations and restart; 1400/620px captures',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
