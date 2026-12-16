"""Disposable CPU Rune/X11 screenshots of all 17 authoring fixtures.
Run from the project directory after cargo build. No existing DB is opened.
"""
import os, subprocess, tempfile, time, socket, sys
from pathlib import Path

ROOT=Path.cwd()
DEST=ROOT/'evidence/v64/gallery'; DEST.mkdir(parents=True,exist_ok=True)
BIN=ROOT/'target/debug/agent-chat'

def wait_port(port,app):
    for _ in range(100):
        if app.poll() is not None: raise RuntimeError(f'app exited {app.returncode}')
        try:
            with socket.create_connection(('127.0.0.1',port),timeout=.2):return
        except OSError:time.sleep(.1)
    raise RuntimeError('MCP listener unavailable')

def stop(p):
    if p.poll() is None:
        p.terminate()
        try:p.wait(5)
        except subprocess.TimeoutExpired:p.kill();p.wait()

def main():
    with tempfile.TemporaryDirectory(prefix='ac64-gallery-') as tmp:
        env=os.environ.copy(); env.update(DISPLAY=os.environ.get('AC64_DISPLAY',':64'),XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port=int(os.environ.get('AC64_PORT','18764'));env.update(AGENT_CHAT_PORT=str(port),AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp')
        os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            if xvfb.poll() is not None:raise RuntimeError('Xvfb failed')
            from http_acceptance import Client
            from compounds_v54 import checked,fence,state
            from nested_runtime_v46 import window
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            paths=sorted((ROOT/'tests/fixtures/v64_reference').glob('*.jsx'))+[ROOT/'tests/fixtures/v63_layout.jsx']
            for path in paths:
                name=path.stem
                if len(sys.argv)>1 and not any(name.startswith(s) for s in sys.argv[1:]):continue
                db=str(Path(tmp)/(name+'.sqlite'));env['AGENT_CHAT_DB']=db;os.environ['AGENT_CHAT_DB']=db
                with open(Path(tmp)/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(port,app);client=Client();client.connect('gallery-'+name,'Scientific gallery' if name!='v63_layout' else 'Reactive layout')
                        source=fence(path.read_text());r=checked(client.tool('validate_message',text=source));assert r['valid'],r
                        checked(client.tool('send_message',text=source,request_id=name));window();time.sleep(.6);snap(name+'.png')
                        if name=='v63_layout':
                            # Same v0.63 source, click Toggle density and verify persisted state.
                            click(900,156); actual=state()
                            if actual.get('compact') is not True:click(890,175);actual=state()
                            assert actual.get('compact') is True,actual
                            snap(name+'-compact.png')
                        if name in ('01_derivative','02_space','05_merge_tree','06_degree_budget','12_rank','v63_layout'):
                            wait_window().configure(width=720,height=1000);D.sync();time.sleep(.7);snap(name+'-narrow.png')
                        print('PASS MCP validate, publish, native capture',name,flush=True)
                    except Exception:
                        log.seek(0);print(log.read()[-3000:],flush=True);raise
                    finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
