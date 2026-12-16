"""Native 32-row eviction regression: preserve the old page across arrivals and resume on wheel-to-tail."""
import argparse,json,os,sqlite3,subprocess,tempfile,time
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--binary',type=Path,required=True);p.add_argument('--evidence',type=Path,required=True);a=p.parse_args()
binary=a.binary.resolve();dest=a.evidence.resolve();dest.mkdir(parents=True,exist_ok=False)
with tempfile.TemporaryDirectory(prefix='ac110-window-') as tmp:
 env=dict(os.environ,DISPLAY=':196',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_CPU_ONLY='1',AGENT_CHAT_MUTE='1',RUNE_CLIP_SHADOW='0',AGENT_CHAT_EVIDENCE=str(dest),AGENT_CHAT_PORT='18796',AGENT_CHAT_URL='http://127.0.0.1:18796/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
 env.pop('AGENT_CHAT_FRAME_PROFILE',None);Path(env['XAUTHORITY']).touch();os.environ.update(env)
 from ui_gallery_v64 import wait_port,stop
 xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1600x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
 try:
    time.sleep(.5);assert xvfb.poll() is None
    from transport_v74 import Utf8Client
    from live_v9 import D,snap,tool,wait_window
    from Xlib import X
    from Xlib.ext import xtest
    from PIL import ImageChops
    with (dest/'app.log').open('w+') as log:
        app=subprocess.Popen([str(binary)],cwd=tmp,env=env,stdout=log,stderr=log)
        try:
            wait_port(18796,app);client=Utf8Client();client.connect('follow-test','Follow test')
            def send(i):
                body=f'## Message {i:02}\n\n'+('\n\n'.join(f'Entry {i:02} — paragraph {j+1}: stable history content.' for j in range(7)))
                tool(client,'send_message',text=body,request_id=f'follow-{i}')
            def status():
                with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                    seen=db.execute("SELECT seen FROM agents WHERE id='follow-test'").fetchone()[0]
                    latest,count=db.execute("SELECT max(id),count(*) FROM messages WHERE agent='follow-test' AND role='agent'").fetchone();users=db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]
                    return {'seen':seen,'latest':latest,'agent_messages':count,'user_messages':users}
            for i in range(1,33):send(i)
            win=wait_window();win.map();D.sync();time.sleep(1);win.configure(width=1400,height=900);D.sync();win.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.5)
            initial=status();assert initial['agent_messages']==32
            assert initial['seen']==initial['latest'],initial
            latest=snap('latest.png');origin=D.screen().root.translate_coords(win,0,0)
            xtest.fake_input(D,X.MotionNotify,x=origin.x+900,y=origin.y+540);D.sync()
            for _ in range(18):
                xtest.fake_input(D,X.ButtonPress,4);xtest.fake_input(D,X.ButtonRelease,4);D.sync();time.sleep(.12)
            time.sleep(1.2);up=snap('reading-older.png');crop=(430,250,1220,740)
            assert ImageChops.difference(latest.crop(crop),up.crop(crop)).getbbox(),'wheel failed to move history'
            for i in range(33,38):
                send(i);time.sleep(.35)
            time.sleep(1.8);after=snap('new-arrival.png');final=status()
            assert final['agent_messages']==37 and final['user_messages']==0
            changed=ImageChops.difference(up.crop(crop),after.crop(crop)).getbbox()
            result={'initial':initial,'after_arrival':final,'crop':crop,'wheel_events':18,'history_crop_identical_after_arrival':changed is None,'diff_bbox':changed,'new_arrival_marked_seen':final['seen']>=final['latest']}
            (dest/'result.json').write_text(json.dumps(result,indent=2))
            assert final['seen']==initial['seen'],result
            assert not result['new_arrival_marked_seen'],result
            assert result['history_crop_identical_after_arrival'],result
            # Return to the tail using genuine wheel events. Do not mutate SQLite or inject app state.
            for _ in range(80):
                if status()['seen']==status()['latest']:break
                xtest.fake_input(D,X.ButtonPress,5);xtest.fake_input(D,X.ButtonRelease,5);D.sync();time.sleep(.12)
            time.sleep(1.2);snap('returned-to-tail.png');result['returned_to_tail']=status()
            (dest/'result.json').write_text(json.dumps(result,indent=2));print(json.dumps(result,indent=2),flush=True)
            assert result['returned_to_tail']['seen']==result['returned_to_tail']['latest'],result
        finally:stop(app)
 finally:stop(xvfb)
