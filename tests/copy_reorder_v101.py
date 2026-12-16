"""v97 physical reorder workload with log byte interval for separate copy diagnostics."""
import json, os, sqlite3, subprocess, tempfile, time
from pathlib import Path
ROOT = Path.cwd()
DEST = Path(os.environ['AC97_EVIDENCE']).resolve()
BIN = Path(os.environ['AC97_BIN']).resolve()
EVENTS = int(os.environ.get('AC97_REORDERS', '16'))
assert EVENTS >= 10 and EVENTS % 2 == 0


def counters(pid):
    fields=Path(f'/proc/{pid}/stat').read_text().rsplit(')',1)[1].split()
    hz=os.sysconf('SC_CLK_TCK')
    cpu={k:int(v) for k,v in (line.split() for line in Path('/sys/fs/cgroup/cpu.stat').read_text().splitlines())}
    return {'user_ticks':int(fields[11]),'system_ticks':int(fields[12]),'ticks_per_second':hz,'cgroup_cpu':cpu,'monotonic_ns':time.monotonic_ns()}


def main():
    DEST.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac97-reorder-') as tmp:
        profile = DEST / 'frames.jsonl'
        env = dict(os.environ, DISPLAY=':197', XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only', AGENT_CHAT_EVIDENCE=str(DEST), AGENT_CHAT_PORT='18797', AGENT_CHAT_URL='http://127.0.0.1:18797/mcp', AGENT_CHAT_DB=tmp+'/chat.sqlite', AGENT_CHAT_FRAME_PROFILE=str(profile))
        Path(env['XAUTHORITY']).touch()
        os.environ.update(env)
        from ui_gallery_v64 import wait_port, stop
        xvfb = subprocess.Popen(['Xvfb', env['DISPLAY'], '-screen', '0', '1600x1600x24', '-ac'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D, snap, tool, wait_window
            from nested_runtime_v46 import state
            from compounds_v54 import fence
            from visual_v9 import click
            from Xlib import X
            from PIL import ImageChops
            def seq():
                return json.loads(profile.read_text().splitlines()[-1])['seq']
            with (DEST/'app.log').open('w+') as log:
                app = subprocess.Popen([str(BIN)], cwd=tmp, env=env, stdout=log, stderr=log)
                try:
                    wait_port(18797, app)
                    client = Utf8Client()
                    client.connect('projection-reorder', 'Reactive R&D projections')
                    source = fence((ROOT/'tests/fixtures/v86_projections/review.jsx').read_text())
                    assert tool(client, 'validate_message', text=source)['valid']
                    tool(client, 'send_message', text=source, request_id='reorder-profile')
                    win = wait_window(); win.map(); D.sync(); time.sleep(1.3)
                    win.configure(width=1400, height=1000); D.sync(); win.set_input_focus(X.RevertToParent, X.CurrentTime); D.sync(); time.sleep(1.5)
                    # Increase to all three rows and warm both keyed permutations.
                    click(747,212); assert state()['vars']['threshold'] == 20, state()
                    click(585,212); assert state()['vars']['reverse'] is True, state()
                    click(585,212); assert state()['vars']['reverse'] is False, state()
                    before = snap('before.png'); start = seq(); start_counters = counters(app.pid); log_start=(DEST/'app.log').stat().st_size
                    event_ranges=[]
                    for i in range(EVENTS):
                        s=seq(); click(585,212)
                        assert state()['vars']['reverse'] is (i % 2 == 0), (i, state())
                        event_ranges.append((s, seq()))
                        if i==0:
                            rev = snap('reversed.png')
                            assert ImageChops.difference(before.crop((430,260,1220,800)),rev.crop((430,260,1220,800))).getbbox(), 'reverse did not visibly change keyed content'
                    end = seq(); end_counters = counters(app.pid); log_end=(DEST/'app.log').stat().st_size; snap('after.png')
                    (DEST/'copy-intervals.json').write_text(json.dumps({'reorder':[log_start,log_end]},indent=2))
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0] == 0
                        assert db.execute("SELECT count(*) FROM messages WHERE role='agent'").fetchone()[0] == 1
                    rows=list(map(json.loads,profile.read_text().splitlines()))
                    assert sum(start<r['seq']<=end and r['complete'] and r['outcome']=='drawn' and 'View' in r['phases'] for r in rows) >= EVENTS
                    (DEST/'reorder.json').write_text(json.dumps({'start_exclusive':start,'end_inclusive':end,'events':EVENTS,'ranges':event_ranges,'candidate':os.getenv('AC96_PROJECTION','0'),'window':[1400,1000],'start_counters':start_counters,'end_counters':end_counters},indent=2))
                    print('PASS physical keyed reorder, every persisted toggle, zero sent user messages',flush=True)
                except Exception:
                    log.seek(0); print(log.read()[-3000:],flush=True); raise
                finally: stop(app)
        finally: stop(xvfb)


if __name__ == '__main__': main()
