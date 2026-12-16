"""Disposable native acceptance for a nested derived-state dashboard."""
import json, os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/os.getenv('AGENT_CHAT_V87_EVIDENCE','evidence/v87/native-scoped');BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac86-regression-') as tmp:
        env=dict(os.environ,DISPLAY=':187',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18787',AGENT_CHAT_URL='http://127.0.0.1:18787/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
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
            def resize(w,h):
                win=wait_window();win.map();D.sync();time.sleep(1.3);win.configure(width=w,height=h);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
            def extra(group,run):
                prefix='@groups/'+group.encode().hex()+'/runs/'+run.encode().hex()+'/'
                matching=[v for k,v in state().get('instance_vars',{}).items() if k.startswith(prefix)]
                assert len(matching)<=1,matching
                return matching[0] if matching else 0
            def rows():
                return state().get('collections',{}).get('runs',[])
            def no_user_messages():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18787,app);client=Utf8Client();client.connect('scoped-derived','Scoped R&D dashboard')
                    source=fence((ROOT/'tests/fixtures/v85_shared_types/dashboard.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,1300);assert snap('initial.png').getbbox()==(0,0,1400,1300);no_user_messages()
                    if '--inspect' in sys.argv:
                        print('PASS native MCP validation and initial rendering',flush=True);return
                    click(480,98);assert state()['vars']['other']==1,state()
                    click(511,362);assert extra('a','x')==1 and extra('b','x')==0,state();snap('local.png')
                    click(784,98);assert next(r for r in rows() if r['id']=='x')['values']['cost']==9,rows();snap('changed.png')
                    click(694,98);assert [r['id'] for r in rows()]==['y','z','x'],rows();assert extra('a','x')==1;snap('reordered.png')
                    click(894,98);assert state()['vars']['show_all'] is False,state();snap('filtered.png')
                    click(894,98);assert state()['vars'].get('show_all',True) is True,state();assert extra('a','x')==1
                    click(590,98);assert state()['vars']['factor']==3,state();snap('factor.png')
                    click(1007,98);assert [r['id'] for r in rows()]==['y','z'],rows();assert extra('a','x')==0;snap('removed.png')
                    click(1106,98);assert [r['id'] for r in rows()]==['y','z','x'],rows();assert extra('a','x')==0 and extra('b','x')==0
                    snap('restored-row.png');no_user_messages();saved=state()
                    resize(720,1000);assert snap('narrow.png').getbbox()==(0,0,720,1000)
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18787,app);resize(1400,1300);assert state()==saved;no_user_messages();snap('restart.png')
                    print('PASS native physical independent local state, shared data, reorder, visibility, deletion and fresh reinsertion, exact persistence, zero user messages',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
