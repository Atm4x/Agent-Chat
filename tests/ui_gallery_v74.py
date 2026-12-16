"""Direct UTF-8 HTTP, native dataset projection, physical clicks and restart."""
import os, subprocess, tempfile, time, sqlite3
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/'evidence/v74/gallery'
BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac74-gallery-') as tmp:
        env=dict(os.environ,DISPLAY=':74',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18774',AGENT_CHAT_URL='http://127.0.0.1:18774/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            from transport_v74 import Utf8Client
            from compounds_v54 import checked,fence
            from nested_runtime_v46 import window,state
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            from ui_gallery_v67 import centers
            fixture=ROOT/'tests/fixtures/v74_dataset/unified.jsx'
            assert fixture.read_bytes()==(ROOT/'evidence/v74/first-pass/unified.jsx').read_bytes()
            source=fence(fixture.read_text())
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18774,app);client=Utf8Client();client.connect('v74-review','Unified collection')
                    result=checked(client.tool('validate_message',text=source));assert result['valid'],result
                    checked(client.tool('send_message',text=source,request_id='unified'));window();time.sleep(.7)
                    cells=centers(snap('initial.png'),3);print('Initial centers',cells,flush=True)
                    for n in (1,2):
                        click(*cells[0]);time.sleep(.3);s=state();assert s['vars']=={'chosen':'c','clicks':float(n)},s
                        assert next(r['values'] for r in s['collections']['audit'] if r['id']=='c')=={'label':'Serving','value':5+n,'reviewed':n%2==1},s
                        assert set(s['vars'])=={'chosen','clicks'},s
                        cells=centers(snap(f'click-{n}.png'),3)
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.7)
                    cells=centers(snap('narrow.png'),3);print('Narrow centers',cells,flush=True)
                    click(*cells[0]);time.sleep(.3);s=state();assert s['vars']=={'chosen':'c','clicks':3.0},s
                    assert next(r['values'] for r in s['collections']['audit'] if r['id']=='c')=={'label':'Serving','value':8,'reviewed':True},s
                    snap('narrow-click.png');expected=s
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18774,app);window();time.sleep(.7);snap('restored.png');assert state()==expected,(state(),expected)
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                    print('PASS direct HTTP, native clicks after reflow, exact restart and no duplicate persisted projections',expected,flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
