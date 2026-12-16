"""Disposable native MCP/Rune acceptance for default adaptive scenes and explicit fixed geometry."""
import os
import subprocess
import tempfile
import time
from pathlib import Path

ROOT=Path.cwd()
DEST=ROOT/'evidence/v69/gallery'
BIN=ROOT/'target/debug/agent-chat'


def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac69-gallery-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=os.environ.get('AC69_DISPLAY',':69'),XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port=int(os.environ.get('AC69_PORT','18769'));env.update(AGENT_CHAT_PORT=str(port),AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp');os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            from http_acceptance import Client
            from compounds_v54 import checked,fence,state
            from nested_runtime_v46 import window
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            from ui_gallery_v67 import centers
            for name,fixture in [('fixed','v67_keys/interactive.jsx'),('auto','v67_keys/interactive.jsx'),('minimal','v69_flow/benchmark.jsx')]:
                env['AGENT_CHAT_DB']=str(Path(tmp)/(name+'.sqlite'));os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                with open(Path(tmp)/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(port,app);client=Client();client.connect('v69-'+name,'Responsive layout')
                        markup=(ROOT/'tests/fixtures'/fixture).read_text()
                        if name=='fixed':markup=markup.replace('<Graphics selection="selected" centered={true}>','<Graphics selection="selected" centered={true} flow={false}>')
                        source=fence(markup)
                        result=checked(client.tool('validate_message',text=source));assert result['valid'],result
                        checked(client.tool('send_message',text=source,request_id=name));window();time.sleep(.65)
                        im=snap(name+'-wide.png');cells=centers(im,3);print('Initial centers',name,cells,flush=True)
                        # Identical record interaction sequence to the v67 report.
                        click(*cells[1]);assert state()['picked']=='b' and state()['total']==8 and state()['clicks']==1,state()
                        snap(name+'-selected.png')
                        click(508,212);assert state()['reverse']==True,state()
                        im=snap(name+'-reversed.png');cells=centers(im,3)
                        click(*cells[0]);assert state()['picked']=='c' and state()['total']==20,state()
                        click(605,212);assert state()['limit']==6,state()
                        im=snap(name+'-filtered.png');cells=centers(im,1)
                        click(*cells[0]);assert state()['picked']=='a' and state()['total']==24 and state()['clicks']==3,state()
                        click(685,212);assert state()['limit']==20,state()
                        im=snap(name+'-final.png');assert len(centers(im,3))==3
                        wait_window().configure(width=720,height=1000);D.sync();time.sleep(.9)
                        im=snap(name+'-narrow.png');cells=centers(im,3);print('Narrow centers',name,cells,flush=True)
                        if name!='fixed':
                            assert cells[-1][1]>cells[0][1]+20,cells
                            click(*cells[-1]);assert state()['picked']=='a' and state()['total']==28 and state()['clicks']==4,state()
                            snap(name+'-narrow-click.png')
                        else:
                            assert abs(cells[-1][1]-cells[0][1])<10,cells
                        expected=state()
                        stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(port,app);window();time.sleep(.65)
                        snap(name+'-restored.png');assert state()==expected,(state(),expected)
                        print('PASS physical reflow/filter/reorder clicks and restart',name,expected,flush=True)
                    except Exception:
                        log.seek(0);print(log.read()[-3000:],flush=True);raise
                    finally:stop(app)
        finally:stop(xvfb)


if __name__=='__main__':main()
