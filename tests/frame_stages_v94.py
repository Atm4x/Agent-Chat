"""Native phase profile: growing rich message history, no sent user messages."""
import json, os, sqlite3, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/os.environ['AC94_EVIDENCE']
BIN=Path(os.environ['AC94_BIN']).resolve()

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac94-frame-') as tmp:
        profile=DEST/'frames.jsonl'
        env=dict(os.environ,DISPLAY=':194',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18794',AGENT_CHAT_URL='http://127.0.0.1:18794/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite',AGENT_CHAT_FRAME_PROFILE=str(profile))
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1600x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5);assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from Xlib import X
            def seq():
                lines=profile.read_text().splitlines();return json.loads(lines[-1])['seq']
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18794,app);client=Utf8Client();client.connect('phase-profile','Phase profile')
                    def send(i):
                        source=f'''## Checkpoint {i+1}\n\nThe mixed workload evaluates **stable snapshots** and [source](src/module.rs).\n\n- Compare initial data\n- Record allocation counters\n- Validate the resulting state\n- Keep exact keys\n\n| Stage | Status | Count |\n|---|---|---:|\n| Read | PASS | 12 |\n| Evaluate | PASS | 48 |\n| Persist | PASS | 8 |\n\n```rust\nfn checkpoint() -> usize {{\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}}\n```'''
                        tool(client,'send_message',text=source,request_id=f'checkpoint-{i}')
                    for i in range(12):send(i)
                    win=wait_window();win.map();D.sync();time.sleep(1.0);win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
                    snap('before.png');start=seq()
                    for i in range(12,24):
                        send(i);time.sleep(.65)
                    end=seq();snap('after.png')
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                        assert db.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0]==24
                    sampled=[r for r in map(json.loads,profile.read_text().splitlines()) if start<r["seq"]<=end and r["complete"] and r["outcome"]=="drawn" and "View" in r["phases"]]
                    assert len(sampled)>=10, f"expected active view updates, got {len(sampled)}"
                    (DEST/'measurement.json').write_text(json.dumps({'start_exclusive':start,'end_inclusive':end,'arrivals':12,'initial_messages':12,'final_messages':24,'window':[1400,900]},indent=2))
                    print('PASS native phase workload',start,end,flush=True)
                    if os.environ.get('AC94_CHECK_INTERACTIONS')=='1':
                        from visual_v9 import click
                        click(1185,672)
                        requestor=D.screen().root.create_window(0,0,1,1,0,D.screen().root_depth,X.InputOutput,X.CopyFromParent)
                        try:
                            prop=D.intern_atom('AC94_CLIPBOARD_TEST')
                            requestor.convert_selection(D.intern_atom('CLIPBOARD'),D.intern_atom('UTF8_STRING'),prop,X.CurrentTime)
                            D.flush();deadline=time.monotonic()+3;copied=None
                            while time.monotonic()<deadline:
                                if D.pending_events():
                                    ev=D.next_event()
                                    if ev.type==X.SelectionNotify:
                                        assert ev.property==prop,ev
                                        raw=requestor.get_full_property(prop,X.AnyPropertyType).value
                                        copied=raw if isinstance(raw,str) else bytes(raw).decode('utf-8');break
                                else:time.sleep(.02)
                            expected='fn checkpoint() -> usize {\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}'
                            assert copied in (expected,expected+'\n'),repr(copied)
                            print('PASS retained code Copy via actual X11 clipboard',flush=True)
                        finally:requestor.destroy();D.sync()
                        click(810,377);snap('link-after.png')
                        with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                            assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0

                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)
if __name__=='__main__':main()
