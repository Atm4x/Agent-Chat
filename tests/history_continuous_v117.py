"""CPU/X11 continuous-history smoke test with real MCP delivery and physical wheel input."""
import argparse
import json
import os
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--evidence', type=Path, required=True)
    args = p.parse_args()
    binary = args.binary.resolve()
    dest = args.evidence.resolve()
    dest.mkdir(parents=True, exist_ok=False)
    with tempfile.TemporaryDirectory(prefix='ac117-continuous-') as tmp:
        env = dict(os.environ, DISPLAY=':197', XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only', AGENT_CHAT_CPU_ONLY='1', AGENT_CHAT_MUTE='1', RUNE_CLIP_SHADOW='0', AGENT_CHAT_EVIDENCE=str(dest), AGENT_CHAT_PORT='18797', AGENT_CHAT_URL='http://127.0.0.1:18797/mcp', AGENT_CHAT_DB=tmp+'/chat.sqlite', AGENT_CHAT_HISTORY_CONTINUOUS_PREVIEW='1')
        env.pop('AGENT_CHAT_FRAME_PROFILE', None)
        Path(env['XAUTHORITY']).touch()
        os.environ.update(env)
        from ui_gallery_v64 import wait_port, stop
        xvfb = subprocess.Popen(['Xvfb', env['DISPLAY'], '-screen', '0', '1600x1200x24', '-ac'], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            assert xvfb.poll() is None
            from transport_v74 import Utf8Client
            from live_v9 import D, snap, tool, wait_window
            from Xlib import X
            from Xlib.ext import xtest
            from PIL import Image, ImageChops
            colors = {20: '#33a5e0', 61: '#28c6b3', 90: '#e32194', 100: '#a477e2', 101: '#ed8a24'}
            with (dest/'app.log').open('w+') as log:
                app = subprocess.Popen([str(binary)], cwd=tmp, env=env, stdout=log, stderr=log)
                try:
                    wait_port(18797, app)
                    client = Utf8Client()
                    client.connect('continuous-test', 'Continuous history')
                    def send(i):
                        body = f'## Checkpoint {i:03}\n\n'+('\n\n'.join(f'Entry {i:03}, paragraph {j+1}: stable history content.' for j in range(3)))
                        if i in colors:
                            body += f'\n\n```agent-ui\nui;\n<Box background="{colors[i]}" height={{24}} radius={{0}}><Text>Marker {i}</Text></Box>\n```'
                        r = tool(client, 'send_message', text=body, request_id=f'continuous-{i}')
                        return r
                    def status():
                        with sqlite3.connect(env['AGENT_CHAT_DB']) as db:
                            seen = db.execute("SELECT seen FROM agents WHERE id='continuous-test'").fetchone()[0]
                            latest, count = db.execute("SELECT max(id),count(*) FROM messages WHERE agent='continuous-test' AND role='agent'").fetchone()
                            users = db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]
                            return dict(seen=seen, latest=latest, count=count, user_messages=users)
                    def marker(im, i):
                        rgb = tuple(bytes.fromhex(colors[i][1:]))
                        r,g,b = im.split()
                        masks = [c.point([255 if v == n else 0 for v in range(256)]) for c,n in zip((r,g,b),rgb)]
                        mask = ImageChops.multiply(ImageChops.multiply(masks[0],masks[1]),masks[2])
                        rect = mask.getbbox()
                        return rect if rect and rect[2]-rect[0]>100 and rect[3]-rect[1]>=5 else None
                    for i in range(1,101):
                        send(i)
                    win = wait_window(); win.map(); D.sync(); time.sleep(1)
                    win.configure(width=1400,height=900); D.sync(); win.set_input_focus(X.RevertToParent,X.CurrentTime); D.sync(); time.sleep(2)
                    initial = status(); latest = snap('latest.png')
                    result = {'initial':initial, 'initial_markers':{str(i):marker(latest,i) for i in colors}}
                    def save():
                        (dest/'result.json').write_text(json.dumps(result,indent=2))
                    save()
                    assert initial['count']==100 and initial['user_messages']==0
                    assert marker(latest,100) and not marker(latest,61), result
                    origin = D.screen().root.translate_coords(win,0,0)
                    xtest.fake_input(D,X.MotionNotify,x=origin.x+900,y=origin.y+500); D.sync()
                    def seek(i,button):
                        for n in range(120):
                            xtest.fake_input(D,X.ButtonPress,button); xtest.fake_input(D,X.ButtonRelease,button); D.sync(); time.sleep(.13)
                            if n%3==2:
                                time.sleep(.5)
                                im=snap('probe.png'); pos=marker(im,i)
                                if pos:
                                    return n+1,im,pos
                        return None,snap('probe.png'),None
                    count, older, pos = seek(61,4)
                    older.save(dest/'older.png'); result.update(older_events=count, older_marker=pos, older_status=status()); save()
                    assert pos, 'Could not reach checkpoint 61 from initial 32-record tail by wheel alone'
                    assert result['older_status']['seen']==initial['seen']
                    before = status(); send(101); time.sleep(1.3)
                    after = snap('arrival.png'); result.update(after_arrival=status(), arrival_marker=marker(after,61)); save()
                    assert marker(after,61)==pos, result
                    assert result['after_arrival']['seen']==before['seen'] and result['after_arrival']['latest']>before['latest'],result
                    count, deepest, deep_pos = seek(20,4)
                    deepest.save(dest/'deep-older.png'); result.update(deep_events=count, deep_marker=deep_pos, deep_status=status());save()
                    assert deep_pos, 'Could not load a second older window by wheel alone'
                    assert result['deep_status']['seen']==before['seen'],result
                    count, newer, pos = seek(90,5)
                    newer.save(dest/'newer.png'); result.update(newer_events=count,newer_marker=pos,newer_status=status());save()
                    assert pos,'Could not return to checkpoint 90 by wheel alone'
                    assert result['newer_status']['seen']==before['seen'],result
                    # Latest is a deliberate navigation rather than passive archive acknowledgment.
                    xtest.fake_input(D,X.MotionNotify,x=origin.x+1344,y=origin.y+76);D.sync()
                    xtest.fake_input(D,X.ButtonPress,1);xtest.fake_input(D,X.ButtonRelease,1);D.sync();time.sleep(1.5)
                    returned=snap('explicit-latest.png');result.update(explicit_latest=status(),latest_marker=marker(returned,101));save()
                    assert result['latest_marker'] and result['explicit_latest']['seen']==result['explicit_latest']['latest'],result
                    print(json.dumps(result,indent=2),flush=True)
                finally:
                    stop(app)
        finally:
            stop(xvfb)


if __name__ == '__main__':
    main()
