"""Matched CPU/X11 search lane comparison with optional concurrent MCP arrival.
The pixel templates are cropped from v120's independent synthetic fixture.
Each arm is a fresh disposable database/process, no fixed wait inside the measured interval.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import tempfile
import time

import numpy as np
from PIL import Image
from history_profile_v119 import counters, frame_rows, summarize

TEMPLATES = Path(__file__).parent / 'fixtures/v122_search'

def jsonl(path):
    return [json.loads(line) for line in path.read_bytes().splitlines() if line.strip()]


def arm(binary, dest, mode, placement, arrival=False):
    dest.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='ac123-search-') as tmp:
        env = dict(os.environ, DISPLAY=':199', XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only',
                   AGENT_CHAT_CPU_ONLY='1', AGENT_CHAT_MUTE='1', RUNE_CLIP_SHADOW='0',
                   AGENT_CHAT_EVIDENCE=str(dest), AGENT_CHAT_PORT='18799',
                   AGENT_CHAT_URL='http://127.0.0.1:18799/mcp', AGENT_CHAT_DB=tmp+'/chat.sqlite',
                   AGENT_CHAT_FRAME_PROFILE=str(dest/'frames.jsonl'),
                   AGENT_CHAT_HISTORY_PROFILE=str(dest/'history.jsonl'))
        for k in ('AGENT_CHAT_HISTORY_VIRTUAL_PREVIEW','AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW'):
            env.pop(k, None)
        if mode=='continuous': env['AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW']='1'
        Path(env['XAUTHORITY']).touch()
        os.environ.update(env)
        from ui_gallery_v64 import wait_port, stop
        xvfb = subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5); assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from Xlib import X
            from Xlib.ext import xtest
            import pyautogui as pg
            with (dest/'app.log').open('w+') as log:
                app=subprocess.Popen([str(binary)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18799,app)
                    client=Utf8Client();client.connect('profile-history','History profile')
                    output=''.join(f'fixture output line {n:04}: '+('x'*43)+'\n' for n in range(128))
                    patch='diff --git a/fixture.txt b/fixture.txt\nnew file mode 100644\n--- /dev/null\n+++ b/fixture.txt\n@@ -0,0 +1,400 @@\n'+''.join(f'+fixture line {n:04}\n' for n in range(400))
                    review=tool(client,'prepare_diff_review',title='Synthetic 400-line diff',patch=patch)
                    diff='\n\n```agent-ui\n'+json.dumps(review['node'],separators=(',',':'))+'\n```'
                    assert tool(client,'validate_message',text=diff)['valid']
                    for i in range(40):
                        if i==(30 if placement=='overlap' else 5):
                            with sqlite3.connect(env['AGENT_CHAT_DB'],timeout=30) as db:
                                def records():
                                    for n in range(5000):
                                        call=dict(operation=dict(kind='git_status'),root='/fixture',status='succeeded',expires_at=0,stdout=f'heavy-record-{n:04}\n'+output,stderr='',exit_code=0,elapsed_ms=4,output=None,cancel_requested=False)
                                        yield ('profile-history',json.dumps(call,separators=(',',':')),f'heavy-tool-{n}')
                                db.executemany("INSERT INTO messages(agent,role,text,request_id) VALUES(?,'tool',?,?)",records())
                        body=f'''## Checkpoint {i:03}\n\nThe mixed workload evaluates **stable snapshots** and [source](src/module.rs).\n\n- Compare initial data\n- Record allocation counters\n- Validate the resulting state\n\n| Stage | Status | Count |\n|---|---|---:|\n| Read | PASS | 12 |\n| Persist | PASS | 8 |\n\n```rust\nfn checkpoint() -> usize {{\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}}\n```'''
                        tool(client,'send_message',text=body+(diff if i%4==0 else ''),request_id=f'profile-{i}')
                    win=wait_window();win.map();D.sync();time.sleep(1)
                    win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(2)
                    origin=D.screen().root.translate_coords(win,0,0)
                    def click(x,y):
                        xtest.fake_input(D,X.MotionNotify,x=origin.x+x,y=origin.y+y);D.sync()
                        mono=time.monotonic_ns();wall=time.time_ns()
                        xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync()
                        return mono,wall
                    def mark():
                        return frame_rows(dest/'frames.jsonl')[-1]['seq'],counters(app.pid)
                    def capture(x,y,w,h):
                        start=time.monotonic_ns()
                        raw=win.get_image(x,y,w,h,X.ZPixmap,0xffffffff)
                        im=Image.frombytes('RGB',(w,h),raw.data,'raw','BGRX')
                        return start,time.monotonic_ns(),np.asarray(im)
                    def detector(name,x,y,h):
                        template=np.asarray(Image.open(TEMPLATES/name).convert('RGB'))
                        th,tw,_=template.shape
                        # Thresholded luminance shape; exact match across the two v120 modes.
                        template=template[:,:,0]>100
                        def sample():
                            a,b,raw=capture(x,y,tw,h)
                            mask=raw[:,:,0]>100
                            for iy in range(h-th+1):
                                if np.array_equal(mask[iy:iy+th],template):return a,b,y+iy
                            return a,b,None
                        return sample
                    search=detector('search.png',439,126,30)
                    stdout=detector('stdout.png',480,200,600)
                    def wait_marker(sample,click_at):
                        start,wall=click_at
                        deadline=start+10_000_000_000
                        last_negative=start;polls=0
                        while time.monotonic_ns()<deadline:
                            a,b,hit=sample();polls+=1
                            if hit is not None:
                                return {'lower_ms':(last_negative-start)/1e6,'upper_ms':(b-start)/1e6,
                                        'wall_click_ns':wall,'wall_visible_upper_ns':wall+b-start,
                                        'capture_ms':(b-a)/1e6,'polls':polls,'marker_y':hit}
                            last_negative=a
                            time.sleep(.006)
                        raise AssertionError('specific pixel marker not visible')
                    snap('initial.png')
                    click(1319,30);time.sleep(.4);click(550,85);pg.hotkey('ctrl','a');pg.write('heavy-record-4999',.015);time.sleep(.25)
                    assert search()[2] is None,'search hit already visible before submission'
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        initial_seen=db.execute("SELECT seen FROM agents WHERE id='profile-history'").fetchone()[0]
                    a=mark();search_click=click(1357,83);during=None
                    if arrival:
                        # Send through the real MCP path while the same rare search is executing.
                        time.sleep(.075)
                        pending_start,pending_end,pending_pixels=capture(350,48,1040,165)
                        Image.fromarray(pending_pixels).save(dest/'search-pending.png')
                        before_wall=time.time_ns();before_mono=time.monotonic_ns()
                        tool(client,'send_message',text='Concurrent arrival during search',request_id='concurrent-arrival')
                        during={'wall_start_ns':before_wall,'wall_end_ns':time.time_ns(),'elapsed_ms':(time.monotonic_ns()-before_mono)/1e6,'pending_capture_ms':(pending_end-search_click[0])/1e6}
                    s=wait_marker(search,search_click);b=mark();snap('search-visible.png')
                    time.sleep(.25)
                    assert search()[2] is not None
                    assert stdout()[2] is None,'stdout already visible before reveal'
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        seen_before_reveal=db.execute("SELECT seen FROM agents WHERE id='profile-history'").fetchone()[0]
                    c=mark();r=wait_marker(stdout,click(650,138));d=mark();snap('reveal-visible.png')
                    time.sleep(.35);assert stdout()[2] is not None
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                        count,latest=db.execute("SELECT count(*),max(id) FROM messages WHERE agent='profile-history' AND role='agent'").fetchone()
                        seen=db.execute("SELECT seen FROM agents WHERE id='profile-history'").fetchone()[0]
                        tools,nbytes=db.execute("SELECT count(*),sum(length(json_extract(text,'$.stdout'))) FROM messages WHERE agent='profile-history' AND role='tool'").fetchone()
                        assert (count,tools,nbytes)==(41 if arrival else 40,5000,44890000),(count,seen,latest,tools,nbytes)
                        assert initial_seen<=seen_before_reveal==seen<=latest,(initial_seen,seen_before_reveal,seen,latest)
                        if not arrival:assert seen==latest
                    traces=jsonl(dest/'history.jsonl')
                    kinds=[x['kind'] for x in traces]
                    assert kinds in (['search','reveal'],['search_submit','search_adopt','reveal']),traces
                    for t in traces:
                        m=r if t['kind']=='reveal' else s
                        assert m['wall_click_ns']<=t['wall_start_ns']<=t['wall_end_ns']<=m['wall_visible_upper_ns'],(t,m)
                    if arrival:
                        during['returned_before_result_capture']=during['wall_end_ns']<s['wall_visible_upper_ns']
                        if kinds[0]=='search':
                            during['overlap_submit_handler']=traces[0]['wall_start_ns']<=during['wall_start_ns']<traces[0]['wall_end_ns']
                        else:
                            during['returned_before_adoption']=during['wall_end_ns']<traces[1]['wall_start_ns']
                    frames=frame_rows(dest/'frames.jsonl')
                    draw_after_submit=[f['wall_end_ns'] for f in frames if f['outcome']=='drawn' and f['complete'] and traces[0]['wall_start_ns']<=f['wall_end_ns']<=s['wall_visible_upper_ns']]
                    first_draw_ms=(min(draw_after_submit)-s['wall_click_ns'])/1e6 if draw_after_submit else None
                    s['first_draw_ms']=first_draw_ms
                    def span(a,b):return {'start_seq':a[0],'end_seq':b[0],'start':a[1],'end':b[1]}
                    result={'mode':mode,'placement':placement,'sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),
                            'search_visible':s,'reveal_visible':r,'operations':traces,'concurrent_arrival':during,'database':{'count':count,'seen':seen,'latest':latest,'tools':tools,'output_bytes':nbytes,'initial_seen':initial_seen,'seen_before_reveal':seen_before_reveal},
                            'frames':{'search':summarize(frames,span(a,b)),'reveal':summarize(frames,span(c,d))}}
                    (dest/'result.json').write_text(json.dumps(result,indent=2))
                    print(mode,placement,'search',s['lower_ms'],s['upper_ms'],'reveal',r['lower_ms'],r['upper_ms'],flush=True)
                finally:stop(app)
        finally:stop(xvfb)


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--binary',type=Path,required=True);p.add_argument('--evidence',type=Path,required=True)
    p.add_argument('--mode',choices=('abba','eager','continuous'),default='abba');p.add_argument('--placement',choices=('overlap','disjoint'),default='overlap')
    p.add_argument('--compare-binary',type=Path,help='Interleave baseline/candidate/candidate/baseline in one rendering mode');p.add_argument('--arrival-during-search',action='store_true')
    args=p.parse_args();binary=args.binary.resolve();dest=args.evidence.resolve()
    if args.compare_binary:
        assert args.mode!='abba','select one rendering mode for binary comparison'
        candidate=args.compare_binary.resolve();dest.mkdir(parents=True,exist_ok=False)
        hashes={label:hashlib.sha256(path.read_bytes()).hexdigest() for label,path in [('baseline',binary),('candidate',candidate)]}
        assert hashes['baseline']!=hashes['candidate']
        runs=[]
        for i,(label,path) in enumerate([('baseline',binary),('candidate',candidate),('candidate',candidate),('baseline',binary)],1):
            arm_dest=dest/f'{i}-{label}'
            subprocess.run([sys.executable,__file__,'--binary',str(path),'--evidence',str(arm_dest),'--mode',args.mode,'--placement',args.placement,*(['--arrival-during-search'] if args.arrival_during_search else [])],check=True)
            result=json.loads((arm_dest/'result.json').read_text());assert result['sha256']==hashes[label]
            runs.append(dict(version=label,**result))
        (dest/'abba.json').write_text(json.dumps(runs,indent=2));return
    if args.mode!='abba':arm(binary,dest,args.mode,args.placement,args.arrival_during_search);return
    dest.mkdir(parents=True,exist_ok=False)
    for i,mode in enumerate(('eager','continuous','continuous','eager'),1):
        subprocess.run([sys.executable,__file__,'--binary',str(binary),'--evidence',str(dest/f'{i}-{mode}'),'--mode',mode,'--placement',args.placement,*(['--arrival-during-search'] if args.arrival_during_search else [])],check=True)
    runs=[json.loads(p.read_text()) for p in sorted(dest.glob('*/result.json'))];assert len({r['sha256'] for r in runs})==1
    (dest/'abba.json').write_text(json.dumps(runs,indent=2))

if __name__=='__main__':main()
