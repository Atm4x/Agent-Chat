"""Disposable native acceptance for a mixed expression projection dashboard."""
import json, os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/os.getenv('AGENT_CHAT_V87_EVIDENCE','evidence/v87/native-mixed');BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac86-memo-') as tmp:
        env=dict(os.environ,DISPLAY=':186',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18786',AGENT_CHAT_URL='http://127.0.0.1:18786/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1600x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5);assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from nested_runtime_v46 import state
            from visual_v9 import click
            from compounds_v54 import fence,payload
            from Xlib import X
            def resize(w,h):
                win=wait_window();win.map();D.sync();time.sleep(1.3);win.configure(width=w,height=h);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
            def no_user_messages():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18786,app);client=Utf8Client();client.connect('expression-memo','Reactive R&D projections')
                    source=fence((ROOT/'tests/fixtures/v86_projections/review.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1000);assert snap('initial.png').getbbox()==(0,0,1400,1000);no_user_messages()
                    if '--inspect' in sys.argv:
                        print('PASS native MCP validation and initial rendering',flush=True);return
                    def value(name,default=None):return state().get('vars',{}).get(name,default)
                    click(495,212);assert value('other')==1,state()
                    click(1169,478);assert value('total')==12,state();snap('local.png')
                    click(650,294);assert value('selected')=='b',state()
                    click(570,548);assert value('picked')=='b' and value('total')==20,state();snap('selected.png')
                    click(585,212);assert value('reverse') is True,state();snap('reversed.png')
                    click(669,212);assert value('threshold')==10,state();snap('filtered.png')
                    click(837,212);assert payload(value('runs'))[0]['ms']==5,state();snap('improved.png')
                    click(1169,478);assert value('total')==25,state();snap('updated.png')
                    click(747,212);assert value('threshold')==20,state();snap('expanded.png')
                    no_user_messages();saved=state()
                    resize(720,1000);assert snap('narrow.png').getbbox()==(0,0,720,1000)
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18786,app);resize(1400,1000);assert state()==saved;no_user_messages();snap('restart.png')
                    print('PASS native physical independent local state, table and scene selection, reorder, filter, replacement, exact persistence, zero user messages',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
