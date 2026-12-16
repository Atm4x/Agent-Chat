"""A/B arm for an already-clamped archive edge using actual X11 mouse wheel input."""
import argparse
import json
import os
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary',type=Path,required=True)
    p.add_argument('--evidence',type=Path,required=True)
    p.add_argument('--expect',choices=['stock','candidate'],required=True)
    args=p.parse_args()
    binary=args.binary.resolve();dest=args.evidence.resolve();dest.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='ac118-clamped-') as tmp:
        env=dict(os.environ,DISPLAY=':198',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_CPU_ONLY='1',AGENT_CHAT_MUTE='1',RUNE_CLIP_SHADOW='0',AGENT_CHAT_EVIDENCE=str(dest),AGENT_CHAT_PORT='18798',AGENT_CHAT_URL='http://127.0.0.1:18798/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite',AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW='1')
        env.pop('AGENT_CHAT_FRAME_PROFILE',None);Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5);assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from Xlib import X
            from Xlib.ext import xtest
            from PIL import ImageChops
            colors={68:'#28c6b3',69:'#e32194',70:'#33a5e0',71:'#ed8a24',100:'#a477e2'}
            with (dest/'app.log').open('w+') as log:
                app=subprocess.Popen([str(binary)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18798,app);client=Utf8Client();client.connect('clamped-test','Clamped history')
                    for i in range(1,101):
                        body=f'## Checkpoint {i:03}\n\n'+('\n\n'.join(f'Entry {i:03}, paragraph {j+1}: stable history content.' for j in range(3)))
                        if i in colors:body+=f'\n\n```agent-ui\nui;\n<Box background="{colors[i]}" height={{24}} radius={{0}}><Text>Marker {i}</Text></Box>\n```'
                        tool(client,'send_message',text=body,request_id=f'clamped-{i}')
                    def status():
                        with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                            seen=db.execute("SELECT seen FROM agents WHERE id='clamped-test'").fetchone()[0]
                            latest,count=db.execute("SELECT max(id),count(*) FROM messages WHERE agent='clamped-test' AND role='agent'").fetchone()
                            return dict(seen=seen,latest=latest,count=count)
                    def marker(im,i):
                        rgb=tuple(bytes.fromhex(colors[i][1:]));r,g,b=im.split();masks=[c.point([255 if v==n else 0 for v in range(256)]) for c,n in zip((r,g,b),rgb)]
                        rect=ImageChops.multiply(ImageChops.multiply(masks[0],masks[1]),masks[2]).getbbox()
                        return rect if rect and rect[2]-rect[0]>100 and rect[3]-rect[1]>=5 else None
                    win=wait_window();win.map();D.sync();time.sleep(1)
                    win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(2)
                    origin=D.screen().root.translate_coords(win,0,0)
                    def move(x,y):xtest.fake_input(D,X.MotionNotify,x=origin.x+x,y=origin.y+y);D.sync()
                    def click(button):xtest.fake_input(D,X.ButtonPress,button);xtest.fake_input(D,X.ButtonRelease,button);D.sync()
                    move(300,76);time.sleep(.2)
                    initial=snap('initial.png');result={'arm':args.expect,'initial_status':status(),'initial_marker':marker(initial,100)}
                    def save(): (dest/'result.json').write_text(json.dumps(result,indent=2))
                    save();assert result['initial_marker'] and result['initial_status']['count']==100,result
                    # Explicit Before navigation deliberately goes to the archive's bottom. No prior wheel motion.
                    click(1);time.sleep(1.5);move(900,500);time.sleep(.5)
                    before=snap('clamped-before.png');result.update(before_status=status(),before_marker=marker(before,68),before_newer=marker(before,69));save()
                    assert result['before_marker'] and not result['before_newer'],result
                    click(5);time.sleep(1.5)
                    first=snap('after-first-wheel.png');result.update(first_status=status(),first_marker=marker(first,68),first_newer=marker(first,69));save()
                    assert result['first_marker']==result['before_marker'],f'First clamped notch displaced anchor: {result}'
                    for _ in range(3):click(5);time.sleep(.35)
                    time.sleep(.8);final=snap('after-three-more.png');result.update(final_status=status(),final_marker=marker(final,68),final_newer={str(i):marker(final,i) for i in [69,70,71]});save()
                    assert all(result[k]['seen']==result['initial_status']['seen'] for k in ['before_status','first_status','final_status']),result
                    if args.expect=='stock':
                        assert result['final_marker']==result['before_marker'] and not any(result['final_newer'].values()),result
                    else:
                        assert any(result['final_newer'].values()) and result['final_marker']!=result['before_marker'],result
                    print(json.dumps(result,indent=2),flush=True)
                finally:stop(app)
        finally:stop(xvfb)


if __name__=='__main__':main()
