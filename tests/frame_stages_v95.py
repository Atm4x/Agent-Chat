"""Native phase profile: growing rich message history, no sent user messages."""
import json, os, sqlite3, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/os.environ['AC95_EVIDENCE']
BIN=Path(os.environ['AC95_BIN']).resolve()
SEED=int(os.environ.get('AC95_SEED','12'))
ARRIVALS=int(os.environ.get('AC95_ARRIVALS','12'))
assert SEED>=1 and ARRIVALS>=10

def memory(pid):
    fields={}
    for line in Path(f'/proc/{pid}/status').read_text().splitlines():
        key,_,value=line.partition(':')
        if key in {'VmRSS','VmHWM','RssAnon','RssFile','RssShmem'}:fields[key+'_kib']=int(value.split()[0])
    return fields

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac95-frame-') as tmp:
        profile=DEST/'frames.jsonl'
        env=dict(os.environ,DISPLAY=':195',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18795',AGENT_CHAT_URL='http://127.0.0.1:18795/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite',AGENT_CHAT_FRAME_PROFILE=str(profile))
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
                    wait_port(18795,app);client=Utf8Client();client.connect('phase-profile','Phase profile')
                    def send(i):
                        source=f'''## Checkpoint {i+1}\n\nThe mixed workload evaluates **stable snapshots** and [source](src/module.rs).\n\n- Compare initial data\n- Record allocation counters\n- Validate the resulting state\n- Keep exact keys\n\n| Stage | Status | Count |\n|---|---|---:|\n| Read | PASS | 12 |\n| Evaluate | PASS | 48 |\n| Persist | PASS | 8 |\n\n```rust\nfn checkpoint() -> usize {{\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}}\n```'''
                        tool(client,'send_message',text=source,request_id=f'checkpoint-{i}')
                    for i in range(SEED):send(i)
                    win=wait_window();win.map();D.sync();time.sleep(1.0);win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
                    snap('before.png');initial_memory=memory(app.pid);start=seq()
                    for i in range(SEED,SEED+ARRIVALS):
                        send(i);time.sleep(.65)
                    end=seq();snap('after.png');final_memory=memory(app.pid)
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                        assert db.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0]==SEED+ARRIVALS
                    sampled=[r for r in map(json.loads,profile.read_text().splitlines()) if start<r["seq"]<=end and r["complete"] and r["outcome"]=="drawn" and "View" in r["phases"]]
                    assert len(sampled)>=10, f"expected active view updates, got {len(sampled)}"
                    (DEST/'measurement.json').write_text(json.dumps({'start_exclusive':start,'end_inclusive':end,'arrivals':ARRIVALS,'initial_messages':SEED,'final_messages':SEED+ARRIVALS,'window':[1400,900],'initial_memory':initial_memory,'final_memory':final_memory},indent=2))
                    print('PASS native phase workload',start,end,flush=True)
                    if os.environ.get('AC95_CHECK_INTERACTIONS')=='1':
                        from visual_v9 import click
                        click(1185,672)
                        requestor=D.screen().root.create_window(0,0,1,1,0,D.screen().root_depth,X.InputOutput,X.CopyFromParent)
                        try:
                            prop=D.intern_atom('AC95_CLIPBOARD_TEST')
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
