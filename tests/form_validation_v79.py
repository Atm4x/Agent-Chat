"""Disposable native acceptance for reactive staged forms."""
import json, os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v79/native';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac79-validation-') as tmp:
        env=dict(os.environ,DISPLAY=':179',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18779',AGENT_CHAT_URL='http://127.0.0.1:18779/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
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
                    wait_port(18779,app);client=Utf8Client();client.connect('validation-forms','Deployment review');source=fence((ROOT/'tests/fixtures/v79_validation/deployment.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1300);assert snap('initial.png').getbbox()==(0,0,1400,1300);assert not messages()
                    if '--inspect' in sys.argv:
                        print('PASS native validation and initial rendering',flush=True);return
                    click(1123,744);assert not messages()
                    click(518,249);assert state()['vars']['workers']==4,state();snap('capacity-fixed.png')
                    click(562,144);assert state()['vars']['step']=='review',state();snap('review.png')
                    if '--review' in sys.argv:
                        print('PASS physical disabled submit, capacity fix and stage navigation',flush=True);return
                    click(527,263);assert state()['vars']['note']=='Routine deployment',state()
                    click(459,301);assert state()['vars']['confirmed'] is True,state();assert not messages();snap('ready.png')
                    if '--ready' in sys.argv:
                        print('PASS physical review controls; no unsolicited submission',flush=True);return
                    click(525,571);assert state()['collections']['pools'][0]['values']['free']==1,state();assert not messages();snap('invalidated.png')
                    if '--invalidated' in sys.argv:
                        print('PASS physical external dataset change invalidates ready form',flush=True);return
                    click(1123,561);assert not messages()
                    click(516,657);assert 'pools' not in state().get('collections',{}),state();assert not messages()
                    click(1123,514);expected={'form':'Deployment request','values':{'workers':4,'note':'Routine deployment','confirmed':True}}
                    assert messages()==[expected],messages()
                    pulled=tool(client,'pull_messages',after_id=0)['message'];assert json.loads(pulled['text'].split('\n',1)[1])==expected,pulled
                    snap('submitted.png');saved=state()
                    resize(720,1000);assert snap('narrow.png').getbbox()==(0,0,720,1000)
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18779,app);resize(1400,1300);assert state()==saved;assert messages()==[expected];snap('restored.png')
                    print('PASS native staged form, disabled send, reactive dataset invalidation/recovery, exact one submission through MCP, narrow capture and restart',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
