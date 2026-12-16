"""Heavy matched eager/continuous CPU/X11 profile; 5,000 synthetic tool records plus validated MCP diff blocks."""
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


from history_profile_v119 import counters, frame_rows, summarize


def arm(binary, dest, mode, seed, arrivals, expanded=False):
    dest.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='ac120-profile-') as tmp:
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
                    call_count=5000
                    output=''.join(f'fixture output line {n:04}: '+('x'*43)+'\n' for n in range(128))
                    patch='diff --git a/fixture.txt b/fixture.txt\nnew file mode 100644\n--- /dev/null\n+++ b/fixture.txt\n@@ -0,0 +1,400 @@\n'+''.join(f'+fixture line {n:04}\n' for n in range(400))
                    review=tool(client,'prepare_diff_review',title='Synthetic 400-line diff',patch=patch)
                    diff='\n\n```agent-ui\n'+json.dumps(review['node'],separators=(',',':'))+'\n```'
                    assert tool(client,'validate_message',text=diff)['valid']
                    def seed_tools():
                        with sqlite3.connect(env['AGENT_CHAT_DB'],timeout=30) as db:
                            def records():
                                for i in range(call_count):
                                    call=dict(operation=dict(kind='git_status'),root='/fixture',status='succeeded',expires_at=0,stdout=f'heavy-record-{i:04}\n'+output,stderr='',exit_code=0,elapsed_ms=4,output=None,cancel_requested=False)
                                    yield ('profile-history',json.dumps(call,separators=(',',':')),f'heavy-tool-{i}')
                            db.executemany("INSERT INTO messages(agent,role,text,request_id) VALUES(?,'tool',?,?)",records())
                    
                    def send(i):
                        body=f'''## Checkpoint {i:03}\n\nThe mixed workload evaluates **stable snapshots** and [source](src/module.rs).\n\n- Compare initial data\n- Record allocation counters\n- Validate the resulting state\n\n| Stage | Status | Count |\n|---|---|---:|\n| Read | PASS | 12 |\n| Persist | PASS | 8 |\n\n```rust\nfn checkpoint() -> usize {{\n    let rows = [1, 2, 3];\n    rows.iter().sum()\n}}\n```'''
                        tool(client,'send_message',text=body+(diff if i%4==0 else ''),request_id=f'profile-{i}')
                    for i in range(seed):
                        if i==seed-2: seed_tools()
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
                    time.sleep(2);after=mark();tail=snap('tail.png')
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
                        tools,output_bytes=db.execute("SELECT count(*),sum(length(json_extract(text,'$.stdout'))) FROM messages WHERE agent='profile-history' AND role='tool'").fetchone()
                        assert tools==call_count and output_bytes==call_count*(len(output)+len('heavy-record-0000\n')),(tools,output_bytes,len(output))
                        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                    extra_spans = {}
                    if expanded:
                        import pyautogui as pg
                        def move(x,y):
                            xtest.fake_input(D,X.MotionNotify,x=origin.x+x,y=origin.y+y);D.sync()
                        def click(x,y):
                            move(x,y);xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync()
                        def search(term):
                            click(1319,30);time.sleep(.4);click(550,85);pg.hotkey('ctrl','a');pg.write(term,.015);click(1357,83);time.sleep(1.5)
                            snap('search-'+term+'.png');click(650,138);time.sleep(2)
                            return snap('reveal-'+term+'.png')
                        search_start=mark();search('heavy-record-4999');search_end=mark()
                        extra_spans['tool_search_reveal']=interval(search_start,search_end)
                        def clipboard():
                            requestor=D.screen().root.create_window(0,0,1,1,0,D.screen().root_depth,X.InputOutput,X.CopyFromParent)
                            try:
                                prop=D.intern_atom('AC120_CLIPBOARD_TEST')
                                requestor.convert_selection(D.intern_atom('CLIPBOARD'),D.intern_atom('UTF8_STRING'),prop,X.CurrentTime)
                                D.flush();deadline=time.monotonic()+3
                                while time.monotonic()<deadline:
                                    if D.pending_events():
                                        ev=D.next_event()
                                        if ev.type==X.SelectionNotify:
                                            assert ev.property==prop,ev
                                            raw=requestor.get_full_property(prop,X.AnyPropertyType).value
                                            return raw if isinstance(raw,str) else bytes(raw).decode('utf-8')
                                    else:time.sleep(.02)
                                raise AssertionError('clipboard timeout')
                            finally:requestor.destroy();D.sync()
                        # Reveal aligns differently in eager and continuous; both exact target outputs are checked.
                        copy_y=527 if mode=='eager' else 464
                        click(1168,copy_y);time.sleep(.25)
                        copied=clipboard()
                        expected='4 ms · exit 0\n\nstdout\nheavy-record-4999\n'+output+'\n\nstderr\n'
                        assert copied==expected,(len(copied),repr(copied[:100]),repr(copied[-50:]))
                        print(mode,'exact clipboard',len(copied.encode()),flush=True)
                        inner_top=566 if mode=='eager' else 503
                        inner_box=(480,inner_top+2,1205,inner_top+215)
                        outer_box=(450,95,1210,330)
                        move(800,650);time.sleep(.2);initial=snap('inner-start.png');inner_start=mark()
                        def wheel(button,n):
                            for _ in range(n):
                                xtest.fake_input(D,X.ButtonPress,button);xtest.fake_input(D,X.ButtonRelease,button);D.sync();time.sleep(.2)
                            time.sleep(.6)
                        wheel(5,6);inner_down=snap('inner-down.png')
                        assert ImageChops.difference(initial.crop(inner_box),inner_down.crop(inner_box)).getbbox(),'stdout did not scroll'
                        assert ImageChops.difference(initial.crop(outer_box),inner_down.crop(outer_box)).getbbox() is None,'outer rows moved during inner scroll'
                        wheel(4,6);inner_end=mark();snap('inner-returned.png')
                        extra_spans['expanded_stdout_scroll']=interval(inner_start,inner_end)
                        move(410,500);time.sleep(.2);outer_before=snap('outer-start.png');outer_start=mark()
                        wheel(4,12);outer_up=snap('outer-up.png')
                        assert ImageChops.difference(outer_before.crop((450,350,1210,780)),outer_up.crop((450,350,1210,780))).getbbox(),'outer viewport did not move'
                        wheel(5,6);outer_end=mark();snap('outer-partial-return.png')
                        extra_spans['expanded_group_scroll']=interval(outer_start,outer_end)
                        search('Checkpoint 036')
                        diff_header_y=757 if mode=='eager' else 694
                        click(1172,diff_header_y);time.sleep(.25)
                        copied_diff=clipboard()
                        assert copied_diff==review['node']['spec']['files'][0]['patch'],(len(copied_diff),repr(copied_diff[:100]))
                        print(mode,'exact diff clipboard',len(copied_diff.encode()),flush=True)
                        diff_open_start=mark();click(492,diff_header_y);time.sleep(1.3);snap('diff-open.png');diff_open_end=mark()
                        extra_spans['diff_open']=interval(diff_open_start,diff_open_end)
                        move(410,500);wheel(5,3);snap('diff-positioned.png')
                        move(800,650);time.sleep(.2);diff_before=snap('diff-scroll-start.png');diff_scroll_start=mark()
                        wheel(5,6);diff_down=snap('diff-scroll-down.png')
                        assert ImageChops.difference(diff_before.crop((450,520,1208,780)),diff_down.crop((450,520,1208,780))).getbbox(),'diff rows did not move'
                        assert ImageChops.difference(diff_before.crop((450,95,1208,250)),diff_down.crop((450,95,1208,250))).getbbox() is None,'outer rows moved during diff scroll'
                        wheel(4,6);diff_scroll_end=mark();snap('diff-scroll-returned.png')
                        extra_spans['expanded_diff_scroll']=interval(diff_scroll_start,diff_scroll_end)
                        with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                            assert db.execute("SELECT seen FROM agents WHERE id='profile-history'").fetchone()[0]==seen
                    rows=frame_rows(profile)
                    spans={'arrival':interval(before,after),'scroll':interval(scroll_start,scroll_end),**extra_spans}
                    summaries={k:summarize(rows,v) for k,v in spans.items()}
                    assert summaries['arrival']['drawn_view_updates']>=max(2,arrivals//4),summaries
                    assert summaries['scroll']['complete_drawn_frames']>=4,summaries
                    result={'mode':mode,'binary_sha256':hashlib.sha256(binary.read_bytes()).hexdigest(),'seed':seed,'arrivals':arrivals,'tools':tools,'output_bytes':output_bytes,'diff_lines':400,'diff_messages':sum(i%4==0 for i in range(seed+arrivals)),'wheel_events':12,'expanded':expanded,'window':[1400,900],'database':{'count':count,'seen':seen,'latest':latest},'intervals':spans,'summary':summaries}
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
    p.add_argument('--arrivals',type=int,default=8)
    p.add_argument('--expanded',action='store_true')
    args=p.parse_args()
    assert args.seed>=32 and args.arrivals>=8
    if args.expanded: assert (args.seed,args.arrivals)==(32,8),'fixed expanded coordinate fixture uses 32+8 messages'
    binary=args.binary.resolve();dest=args.evidence.resolve()
    if args.mode!='abba':
        arm(binary,dest,args.mode,args.seed,args.arrivals,args.expanded)
        return
    dest.mkdir(parents=True,exist_ok=False)
    for i,mode in enumerate(('eager','continuous','continuous','eager'),1):
        subprocess.run([sys.executable,__file__,'--binary',str(binary),'--evidence',str(dest/f'{i}-{mode}'),'--mode',mode,'--seed',str(args.seed),'--arrivals',str(args.arrivals),*(['--expanded'] if args.expanded else [])],check=True)
    runs=[json.loads(p.read_text()) for p in sorted(dest.glob('*/result.json'))]
    assert len({r['binary_sha256'] for r in runs})==1
    (dest/'abba.json').write_text(json.dumps(runs,indent=2))


if __name__=='__main__':main()
