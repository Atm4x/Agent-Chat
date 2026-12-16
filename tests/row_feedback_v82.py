"""Disposable native acceptance for record-keyed feedback."""
import json, os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v82/native';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac82-feedback-') as tmp:
        env=dict(os.environ,DISPLAY=':182',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18782',AGENT_CHAT_URL='http://127.0.0.1:18782/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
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
            def messages():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    return [json.loads(t.split('\n',1)[1]) for t, in db.execute("SELECT text FROM messages WHERE role='user' ORDER BY id")]
            def resize(w,h):
                win=wait_window();win.map();D.sync();time.sleep(1.3);win.configure(width=w,height=h);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18782,app);client=Utf8Client();client.connect('row-feedback','Keyed record feedback')
                    source=fence((ROOT/'tests/fixtures/v82_row_checks/review.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1300);assert snap('initial.png').getbbox()==(0,0,1400,1300);assert not messages()
                    if '--inspect' in sys.argv:
                        print('PASS native keyed row checks compilation and initial rendering',flush=True);return
                    def rows():
                        return state().get('collections',{}).get('runs',[])
                    click(506,279);assert not messages()
                    assert {r['id']:r['values']['note'] for r in rows()}=={'a':'reviewed','b':'','c':''},rows()
                    snap('formation-fixed.png')
                    if '--formation' in sys.argv:return
                    click(620,388);assert {r['id']:r['values']['active'] for r in rows()}=={'a':True,'b':False,'c':False},rows();assert not messages()
                    snap('serving-excluded.png')
                    if '--excluded' in sys.argv:
                        print('PASS physical repair and exclusion of invalid row',flush=True);return
                    click(459,146);assert state()['vars']['show_all'] is False,state();assert not messages();snap('filtered.png')
                    if '--filtered' in sys.argv:return
                    click(1142,392);expected={'form':'Review batch','values':{'reviews':[{'id':'a','label':'Formation','note':'reviewed','active':True}]}}
                    assert messages()==[expected],messages();pulled=tool(client,'pull_messages',after_id=0)['message'];assert json.loads(pulled['text'].split('\n',1)[1])==expected,pulled
                    snap('submitted.png');saved=state()
                    resize(720,1000);assert snap('narrow.png').getbbox()==(0,0,720,1000)
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18782,app);resize(1400,1300);assert state()==saved;assert messages()==[expected];snap('restored.png')
                    print('PASS native keyed feedback, independent repair, exclusion and filtering, exact one submission via MCP, narrow capture and restart',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
