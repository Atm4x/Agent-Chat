"""Disposable native acceptance for composed, aliased forms."""
import os, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v78/native';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac78-forms-') as tmp:
        env=dict(os.environ,DISPLAY=':178',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18778',AGENT_CHAT_URL='http://127.0.0.1:18778/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1600x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5);assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from nested_runtime_v46 import state
            from visual_v9 import click
            from compounds_v54 import fence
            from Xlib import X
            import json,sqlite3,sys
            def messages():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    return [json.loads(t.split('\n',1)[1]) for t, in db.execute("SELECT text FROM messages WHERE role='user' ORDER BY id")]
            def resize(w,h):
                win=wait_window();win.map();win.configure(width=w,height=h);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.8)
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18778,app);client=Utf8Client();client.connect('composed-forms','Scoped review');source=fence((ROOT/'tests/fixtures/v78_forms/review.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1400);snap('initial.png');assert not messages()
                    if '--inspect' in sys.argv:
                        print('PASS native validation and initial rendering',flush=True);return
                    click(540,386);click(475,536);snap('formation-ready.png')
                    if '--ready' in sys.argv:
                        print('STATE',state(),flush=True);return
                    assert not messages()
                    click(1123,626);expected={'form':'Review Formation','values':{'run_id':'a','selected_id':'b','note':'review','confirmed':True,'score':4/3}}
                    assert messages()==[expected],messages()
                    pulled=tool(client,'pull_messages',after_id=0)['message'];assert json.loads(pulled['text'].split('\n',1)[1])==expected,pulled
                    snap('submitted.png');saved=state()
                    resize(720,1000);snap('narrow.png')
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18778,app);resize(1400,1400);assert state()==saved;assert messages()==[expected];snap('restored.png')
                    print('PASS native mixed slots/For/table/form, exact whitelisted submission, MCP inbox, no automatic sends and persisted state after restart',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
