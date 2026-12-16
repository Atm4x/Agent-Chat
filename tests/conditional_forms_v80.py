"""Disposable native acceptance for conditional and repeated form groups."""
import json, os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v80/native';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac80-conditional-') as tmp:
        env=dict(os.environ,DISPLAY=':180',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18780',AGENT_CHAT_URL='http://127.0.0.1:18780/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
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
                    wait_port(18780,app);client=Utf8Client();client.connect('conditional-forms','Allocation review');source=fence((ROOT/'tests/fixtures/v80_conditional/allocation.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1300);assert snap('initial.png').getbbox()==(0,0,1400,1300);assert not messages()
                    if '--inspect' in sys.argv:
                        print('PASS native conditional and repeated form initial rendering',flush=True);return
                    click(1130,732);assert not messages()
                    click(1160,371);assert state()['collections']['pools'][1]['values']['units']==1,state();assert not messages();snap('repaired.png')
                    click(459,195);assert state()['vars']['include_rows'] is False,state();snap('minimal.png')
                    click(459,147);assert state()['vars']['advanced'] is True,state();assert not messages();snap('advanced.png')
                    if '--advanced' in sys.argv:
                        print('PASS native repair, hide group and reveal conditional section',flush=True);return
                    click(1130,526);assert not messages()
                    click(530,256);assert state()['vars']['note']=='Approved exception',state();snap('advanced-ready.png')
                    click(459,147);assert state()['vars'].get('advanced',False) is False,state()
                    click(459,195);assert state()['vars'].get('include_rows',True) is True,state()
                    click(1073,264);assert state()['collections']['pools'][0]['values']['enabled'] is False,state()
                    click(1074,459);assert state()['collections']['pools'][2]['values']['enabled'] is True,state();assert not messages();snap('ready.png')
                    click(1130,664);expected={'form':'Allocation request','values':{'mode':'standard','allocations':[{'id':'west','units':1},{'id':'north','units':3}]}}
                    assert messages()==[expected],messages()
                    pulled=tool(client,'pull_messages',after_id=0)['message'];assert json.loads(pulled['text'].split('\n',1)[1])==expected,pulled
                    snap('submitted.png');saved=state();assert saved['vars']['note']=='Approved exception',saved
                    resize(720,1000);assert snap('narrow.png').getbbox()==(0,0,720,1000)
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18780,app);resize(1400,1300);assert state()==saved;assert messages()==[expected];snap('restored.png')
                    print('PASS native conditional omission, repeated group repair and selection, exact submission through MCP, retained hidden state, narrow capture and restart',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
