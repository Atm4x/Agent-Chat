"""Native acceptance of collection-driven graphic groups via disposable MCP/DB."""
import os
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path.cwd()
DEST = ROOT / 'evidence/v66/gallery'
BIN = ROOT / 'target/debug/agent-chat'


def main():
    DEST.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac66-gallery-') as tmp:
        env = os.environ.copy()
        env.update(DISPLAY=os.environ.get('AC66_DISPLAY', ':66'), XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only', AGENT_CHAT_EVIDENCE=str(DEST))
        Path(env['XAUTHORITY']).touch()
        port = int(os.environ.get('AC66_PORT', '18766'))
        env.update(AGENT_CHAT_PORT=str(port), AGENT_CHAT_URL=f'http://127.0.0.1:{port}/mcp')
        os.environ.update(env)
        xvfb = subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'], stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port, stop
        try:
            time.sleep(.5)
            if xvfb.poll() is not None:
                raise RuntimeError('Xvfb failed')
            from http_acceptance import Client
            from compounds_v54 import checked, fence, state
            from nested_runtime_v46 import window
            from live_v9 import D, wait_window, snap
            from visual_v9 import click
            from PIL import Image, ImageChops
            paths = sorted((ROOT/'tests/fixtures/v66_groups').glob('*.jsx')) + [ROOT/'tests/fixtures/v66_compare/matrix_v65.jsx']
            for path in paths:
                name=path.stem
                env['AGENT_CHAT_DB']=str(Path(tmp)/(name+'.sqlite'))
                os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                with open(Path(tmp)/(name+'.log'),'w+') as log:
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                    try:
                        wait_port(port,app)
                        client=Client()
                        client.connect('gallery-'+name,'Collection composition')
                        source=fence(path.read_text())
                        result=checked(client.tool('validate_message',text=source))
                        assert result['valid'], result
                        checked(client.tool('send_message',text=source,request_id=name))
                        window()
                        time.sleep(.65)
                        initial=snap(name+'.png')
                        if name=='23_partitions':
                            # Pixel samples in the interior of each fixed grid cell.
                            # These are actual canvas pixels, not inferred from SQLite.
                            sample=lambda im:[im.getpixel((x,300)) for x in (548,746,944)]
                            panel=(28,31,35); bg=(8,10,13)
                            assert sample(initial)==[panel]*3,sample(initial)
                            for x,threshold,expected,filename in [(1005,8,[panel,panel,bg],'23_filtered.png'),(1090,0,[bg,bg,bg],'23_empty.png'),(1167,15,[panel]*3,'23_reset.png'),(1005,8,[panel,panel,bg],'23_filtered_again.png')]:
                                click(x,220);time.sleep(.65)
                                assert state().get('threshold')==threshold,state()
                                im=snap(filename);assert sample(im)==expected,(filename,sample(im),expected)
                                print('PASS physical click, persisted value and native panel pixels',threshold,flush=True)
                            stop(app)
                            app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                            wait_port(port,app);window();time.sleep(.65)
                            im=snap('23_restored.png');assert state().get('threshold')==8 and sample(im)==[panel,panel,bg],(state(),sample(im))
                            print('PASS filtered projection after restart',flush=True)
                        if name.startswith(('22_', '23_', '24_', '25_', '26_')):
                            wait_window().configure(width=720,height=1000)
                            D.sync()
                            time.sleep(.7)
                            snap(name+'-narrow.png')
                        if name=='matrix_v65':
                            new=Image.open(DEST/'22_matrix.png').crop((662,143,990,399))
                            old=initial.crop((662,143,990,399))
                            diff=ImageChops.difference(old,new)
                            changed=sum(pixel!=(0,0,0) for pixel in diff.getdata())
                            total=new.width*new.height
                            assert changed<total*.01,(changed,total)
                            print(f'PASS matched matrix raster comparison: {changed}/{total} pixels differ',flush=True)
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
