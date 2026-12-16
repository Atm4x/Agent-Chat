"""Native acceptance of coordinate-free layered diagrams via disposable MCP/DB."""
import os
import socket
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path.cwd()
DEST = ROOT / 'evidence/v65/gallery'
BIN = ROOT / 'target/debug/agent-chat'


def main():
    DEST.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac65-gallery-') as tmp:
        env = os.environ.copy()
        env.update(DISPLAY=os.environ.get('AC65_DISPLAY', ':65'), XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only', AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port = int(os.environ.get('AC65_PORT', '18765'))
        env.update(AGENT_CHAT_PORT=str(port), AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp')
        os.environ.update(env)
        xvfb = subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'], stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port, stop
        try:
            time.sleep(.5)
            if xvfb.poll() is not None:
                raise RuntimeError('Xvfb failed')
            from http_acceptance import Client
            from compounds_v54 import checked, fence
            from nested_runtime_v46 import window
            from live_v9 import D, wait_window, snap
            paths = sorted((ROOT/'tests/fixtures/v65_layout').glob('*.jsx'))
            for path in paths:
                name=path.stem
                env['AGENT_CHAT_DB']=str(Path(tmp)/(name+'.sqlite'))
                os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                with open(Path(tmp)/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(port,app)
                        client=Client()
                        client.connect('gallery-'+name,'Spatial composition')
                        source=fence(path.read_text())
                        result=checked(client.tool('validate_message',text=source))
                        assert result['valid'], result
                        checked(client.tool('send_message',text=source,request_id=name))
                        window()
                        time.sleep(.65)
                        snap(name+'.png')
                        if name.startswith(('19_', '20_', '21_')):
                            wait_window().configure(width=720,height=1000)
                            D.sync()
                            time.sleep(.7)
                            snap(name+'-narrow.png')
                        print('PASS MCP validate, publish, native capture',name,flush=True)
                    except Exception:
                        log.seek(0)
                        print(log.read()[-3000:],flush=True)
                        raise
                    finally:
                        stop(app)
        finally:
            stop(xvfb)


if __name__=='__main__':
    main()
