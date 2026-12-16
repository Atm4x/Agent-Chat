"""Disposable native acceptance of content-measured adaptive tiles."""
import os
import subprocess
import tempfile
import time
from pathlib import Path

ROOT=Path.cwd()
DEST=ROOT/'evidence/v70/gallery'
BIN=ROOT/'target/debug/agent-chat'


def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac70-gallery-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=os.environ.get('AC70_DISPLAY',':70'),XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port=int(os.environ.get('AC70_PORT','18770'));env.update(AGENT_CHAT_PORT=str(port),AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp',AGENT_CHAT_DB=str(Path(tmp)/'test.sqlite'));os.environ.update(env)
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
            from ui_gallery_v67 import centers
            with open(Path(tmp)/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(port,app);client=Client();client.connect('v70-intrinsic','Content-aware tiles')
                    source=fence((ROOT/'tests/fixtures/v70_intrinsic/inspection.jsx').read_text())
                    result=checked(client.tool('validate_message',text=source));assert result['valid'],result
                    checked(client.tool('send_message',text=source,request_id='inspection'));window();time.sleep(.7)
                    im=snap('wide.png');cells=centers(im,4);print('Wide tile centers',cells,flush=True)
                    click(*cells[0]);assert state()['picked']=='a' and state()['clicks']==1,state()
                    snap('selected.png')
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.9)
                    im=snap('narrow.png');cells=centers(im,4);print('Narrow tile centers',cells,flush=True)
                    assert cells[-1][1]>cells[0][1]+120,cells
                    click(*cells[-1]);assert state()['picked']=='d' and state()['clicks']==2,state()
                    snap('narrow-selected.png')
                    # Physical control toggle should remove the verbose row heights.
                    click(350,160);assert state()['expanded'] is False,state()
                    im=snap('compact-narrow.png');compact=centers(im,4)
                    assert compact[-1][1]<cells[-1][1]-40,(compact,cells)
                    click(350,160);assert state().get('expanded',True) is True,state()
                    im=snap('detailed-restored.png');assert centers(im,4)==cells
                    expected=state()
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(port,app);window();time.sleep(.65)
                    snap('restored.png');assert state()==expected,(state(),expected)
                    print('PASS physical clicks, width reflow, stable identity, restart',expected,flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)


if __name__=='__main__':main()
