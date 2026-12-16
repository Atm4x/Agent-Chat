"""Disposable native acceptance for named datasets and retained table views."""
import os, sqlite3, subprocess, sys, tempfile, time
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/os.getenv('AGENT_CHAT_V92_EVIDENCE','evidence/v92/native-retained')
BIN=Path(os.getenv('AGENT_CHAT_V92_BIN',str(ROOT/'target/debug/agent-chat')))

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac92-retained-') as tmp:
        env=dict(os.environ,DISPLAY=':192',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18792',AGENT_CHAT_URL='http://127.0.0.1:18792/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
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
            def value(name,default=None):return state().get('vars',{}).get(name,default)
            def rows():return state().get('collections',{}).get('runs',[])
            def no_user_messages():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18792,app);client=Utf8Client();client.connect('retained-views','Retained views')
                    source=fence((ROOT/'tests/fixtures/v92_retained/review.jsx').read_text());result=tool(client,'validate_message',text=source);assert result['valid'],result
                    tool(client,'send_message',text=source,request_id='review');resize(1400,900);snap('initial.png');no_user_messages()
                    if '--inspect' in sys.argv:
                        print('PASS native named dataset fixture validation and initial rendering',flush=True);return
                    click(495,151);assert value('other')==1,state()
                    click(800,332);assert value('selected')=='b',state();snap('selected.png')
                    click(598,151);assert value('threshold')==2,state();snap('repeat-filtered.png')
                    click(701,151);assert rows()[0]['values']['score']==3,rows();snap('updated.png')
                    click(800,151);assert value('query')=='Alpha',state();snap('table-filtered.png')
                    click(892,151);assert value('query','')=='',state()
                    click(1160,258);assert value('sort')=='score:asc',state();snap('sorted.png')
                    click(992,151);assert value('unit')==' ticks',state();snap('unit.png')
                    click(1098,151);assert [r['id'] for r in rows()]==['a'],rows();snap('removed.png')
                    click(800,294);assert value('selected')=='a',state();no_user_messages();saved=state()
                    resize(720,900);snap('narrow.png')
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18792,app);resize(1400,900);assert state()==saved;no_user_messages();snap('restart.png')
                    print('PASS native named dataset update, independent filters, table selection/sort, unit change, deletion and exact persistence',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
