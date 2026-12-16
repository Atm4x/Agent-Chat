"""Native matched-probe phase profile: rich append plus physical history scroll."""
import json, os, sqlite3, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/os.environ['AC96_EVIDENCE']
BIN=Path(os.environ['AC96_BIN']).resolve()
SEED=int(os.environ.get('AC96_SEED','24'))
ARRIVALS=int(os.environ.get('AC96_ARRIVALS','24'))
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
                    end=seq();after=snap('after.png');final_memory=memory(app.pid)
                    from Xlib.ext import xtest
                    scroll_start=seq()
                    origin=D.screen().root.translate_coords(win,0,0)
                    xtest.fake_input(D,X.MotionNotify,x=origin.x+900,y=origin.y+540);D.sync()
                    for button in (4,5):
                        for _ in range(18):
                            xtest.fake_input(D,X.ButtonPress,button);xtest.fake_input(D,X.ButtonRelease,button);D.sync();time.sleep(.12)
                        time.sleep(.35)
                        if button==4:
                            from PIL import ImageChops
                            up=snap('scrolled-up.png')
                            assert ImageChops.difference(after.crop((430,330,1220,778)),up.crop((430,330,1220,778))).getbbox(), 'wheel did not visibly change history'
                    time.sleep(.8);scroll_end=seq();snap('scrolled.png')
                    (DEST/'scroll.json').write_text(json.dumps({'start_exclusive':scroll_start,'end_inclusive':scroll_end,'wheel_events':36},indent=2))
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                        assert db.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0]==SEED+ARRIVALS
                    sampled=[r for r in map(json.loads,profile.read_text().splitlines()) if start<r["seq"]<=end and r["complete"] and r["outcome"]=="drawn" and "View" in r["phases"]]
                    assert len(sampled)>=10, f"expected active view updates, got {len(sampled)}"
                    (DEST/'measurement.json').write_text(json.dumps({'start_exclusive':start,'end_inclusive':end,'arrivals':ARRIVALS,'initial_messages':SEED,'final_messages':SEED+ARRIVALS,'window':[1400,900],'initial_memory':initial_memory,'final_memory':final_memory,'candidate':os.environ.get('AC96_PROJECTION','0')},indent=2))
                    print('PASS native phase workload',start,end,flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)
if __name__=='__main__':main()
