"""Matched eager/continuous CPU/X11 history profile; one fresh process per arm."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time


def memory(pid):
    wanted = {'VmRSS', 'VmHWM', 'RssAnon', 'RssFile', 'RssShmem'}
    return {k: int(v.split()[0]) for line in Path(f'/proc/{pid}/status').read_text().splitlines()
            for k, _, v in [line.partition(':')] if k in wanted}


def counters(pid):
    fields = Path(f'/proc/{pid}/stat').read_text().rsplit(')', 1)[1].split()
    return {'cpu_ticks': int(fields[11]) + int(fields[12]), 'at_ns': time.monotonic_ns(),
            'ticks_per_second': os.sysconf('SC_CLK_TCK'), 'memory_kib': memory(pid)}


def frame_rows(path):
    with path.open('rb') as f:
        return [json.loads(line) for line in f if line.endswith(b'\n')]


def quantiles(values):
    if not values:
        return None
    a = sorted(values)
    return {'n': len(a), 'median': statistics.median(a), 'p95': a[max(0, (95*len(a)+99)//100-1)], 'sum': sum(a)}


def summarize(rows, interval):
    selected = [r for r in rows if interval['start_seq'] < r['seq'] <= interval['end_seq']]
    drawn = [r for r in selected if r['complete'] and r['outcome'] == 'drawn']
    updates = [r for r in drawn if 'View' in r['phases']]
    phase = lambda group, name: quantiles([r['phases'][name]['inclusive_ns']/1e6 for r in group if name in r['phases']])
    a, b = interval['start'], interval['end']
    return {'total_frames': len(selected), 'complete_drawn_frames': len(drawn), 'drawn_view_updates': len(updates),
            'elapsed_s': (b['at_ns']-a['at_ns'])/1e9,
            'process_cpu_s': (b['cpu_ticks']-a['cpu_ticks'])/b['ticks_per_second'],
            'start_memory_kib': a['memory_kib'], 'end_memory_kib': b['memory_kib'],
            'all_drawn_ms': {k: phase(drawn,k) for k in ('Redraw','Runtime','Paint','Layout')},
            'drawn_view_update_ms': {k: phase(updates,k) for k in ('Redraw','Runtime','View','ViewTimeline','Commit','Layout','Text','Paint')}}


def arm(binary, dest, mode, seed, arrivals):
    dest.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='ac119-profile-') as tmp:
        env = dict(os.environ, DISPLAY=':199', XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only',
                   AGENT_CHAT_CPU_ONLY='1', AGENT_CHAT_MUTE='1', RUNE_CLIP_SHADOW='0',
                   AGENT_CHAT_EVIDENCE=str(dest), AGENT_CHAT_PORT='18799',
                   AGENT_CHAT_URL='http://127.0.0.1:18799/mcp', AGENT_CHAT_DB=tmp+'/chat.sqlite',
                   AGENT_CHAT_FRAME_PROFILE=str(dest/'frames.jsonl'))
        for k in ('AGENT_CHAT_HISTORY_VIRTUAL_PREVIEW','AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW'):
            env.pop(k, None)
        if mode == 'continuous':
            env['AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW'] = '1'
        Path(env['XAUTHORITY']).touch()
        os.environ.update(env)
        from ui_gallery_v64 import wait_port, stop
        xvfb = subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from Xlib import X
            from Xlib.ext import xtest
            from PIL import ImageChops
            profile = dest/'frames.jsonl'
            with (dest/'app.log').open('w+') as log:
                app = subprocess.Popen([str(binary)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18799,app)
                    client=Utf8Client();client.connect('profile-history','History profile')
                    def send(i):
                        body=f'''## Checkpoint {i:03}\n\nThe mixed workload evaluates **stable snapshots** and [source](src/module.rs).\n\n- Compare initial data\n- Record allocation counters\n- Validate the resulting state\n\n| Stage | Status | Count |\n|---|---|---:|\n| Read | PASS | 12 |\n| Persist | PASS | 8 |\n\n```rust\nfn checkpoint() -> usize {{\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}}\n```'''
                        tool(client,'send_message',text=body,request_id=f'profile-{i}')
                    for i in range(seed):
                        send(i)
                    win=wait_window();win.map();D.sync();time.sleep(1)
                    win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(2)
                    def mark():
                        return frame_rows(profile)[-1]['seq'], counters(app.pid)
                    def interval(start,end):
                        return {'start_seq':start[0],'end_seq':end[0],'start':start[1],'end':end[1]}
                    snap('initial.png');before=mark()
                    for i in range(seed,seed+arrivals):
                        t=time.monotonic();send(i);time.sleep(max(0.,.65-(time.monotonic()-t)))
                    time.sleep(.8);after=mark();tail=snap('tail.png')
                    origin=D.screen().root.translate_coords(win,0,0)
                    xtest.fake_input(D,X.MotionNotify,x=origin.x+900,y=origin.y+500);D.sync();time.sleep(.4)
                    scroll_start=mark()
                    for button in (4,5):
                        for _ in range(6):
                            xtest.fake_input(D,X.ButtonPress,button);xtest.fake_input(D,X.ButtonRelease,button);D.sync();time.sleep(.2)
                        time.sleep(.6)
                        if button==4:
                            up=snap('up.png')
                            assert ImageChops.difference(tail.crop((430,330,1220,778)),up.crop((430,330,1220,778))).getbbox(), 'wheel did not visibly move history'
                    time.sleep(.5);scroll_end=mark();snap('returned.png')
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        count, latest = db.execute("SELECT count(*),max(id) FROM messages WHERE agent='profile-history' AND role='agent'").fetchone()
                        seen = db.execute("SELECT seen FROM agents WHERE id='profile-history'").fetchone()[0]
                        assert count==seed+arrivals and seen==latest, (count,seen,latest)
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                    rows=frame_rows(profile)
                    spans={'arrival':interval(before,after),'scroll':interval(scroll_start,scroll_end)}
                    summaries={k:summarize(rows,v) for k,v in spans.items()}
                    assert summaries['arrival']['drawn_view_updates']>=max(4,arrivals//2),summaries
                    assert summaries['scroll']['complete_drawn_frames']>=4,summaries
                    result={'mode':mode,'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'seed':seed,'arrivals':arrivals,'wheel_events':12,'window':[1400,900],'database':{'count':count,'seen':seen,'latest':latest},'intervals':spans,'summary':summaries}
                    (dest/'result.json').write_text(json.dumps(result,indent=2))
                    print(mode, json.dumps(summaries),flush=True)
                finally:
                    stop(app)
        finally:
            stop(xvfb)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary',type=Path,required=True)
    p.add_argument('--evidence',type=Path,required=True)
    p.add_argument('--mode',choices=('eager','continuous','abba'),default='abba')
    p.add_argument('--seed',type=int,default=32)
    p.add_argument('--arrivals',type=int,default=12)
    args=p.parse_args()
    assert args.seed>=32 and args.arrivals>=8
    binary=args.binary.resolve();dest=args.evidence.resolve()
    if args.mode!='abba':
        arm(binary,dest,args.mode,args.seed,args.arrivals)
        return
    dest.mkdir(parents=True,exist_ok=False)
    for i,mode in enumerate(('eager','continuous','continuous','eager'),1):
        subprocess.run([sys.executable,__file__,'--binary',str(binary),'--evidence',str(dest/f'{i}-{mode}'),'--mode',mode,'--seed',str(args.seed),'--arrivals',str(args.arrivals)],check=True)
    runs=[json.loads(p.read_text()) for p in sorted(dest.glob('*/result.json'))]
    assert len({r['binary_sha256'] for r in runs})==1
    (dest/'abba.json').write_text(json.dumps(runs,indent=2))


if __name__=='__main__':main()
