"""Disposable native acceptance for Graphics inside a keyed layout For."""
import os, subprocess, tempfile, time
from pathlib import Path
ROOT=Path.cwd();DEST=ROOT/'evidence/v75/scoped';BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac75-scoped-') as tmp:
        env=dict(os.environ,DISPLAY=':176',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18776',AGENT_CHAT_URL='http://127.0.0.1:18776/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from nested_runtime_v46 import window,state
            from visual_v9 import click
            from compounds_v54 import fence
            from PIL import Image
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18776,app);a=Utf8Client();a.connect('scoped-review','Scoped review');source=fence((ROOT/'tests/fixtures/v75_scoped/review.jsx').read_text());assert tool(a,'validate_message',text=source)['valid'];tool(a,'send_message',text=source,request_id='review');window();time.sleep(.5)
                    im=snap('initial.png')
                    # The info fill is a single solid connected component per authored tile.
                    from collections import Counter
                    import numpy as np
                    pix=np.asarray(im);mask=(pix[:,:,2].astype(int)>pix[:,:,0].astype(int)+12)&(pix[:,:,1].astype(int)>pix[:,:,0].astype(int)+8)&(pix[:,:,2]<100)
                    mask[:130,:]=False;mask[600:,:]=False;mask[:,:350]=False
                    from scipy.ndimage import label,find_objects
                    ids,n=label(mask);objects=find_objects(ids);regions=[]
                    for i,box in enumerate(objects,1):
                        if box is None:continue
                        yy,xx=box;w=xx.stop-xx.start;h=yy.stop-yy.start
                        if w>=100 and h>=20 and h<=110 and w<=250:regions.append((xx.start+w//2,yy.start+h//2))
                    regions=sorted(regions);assert len(regions)==2,regions
                    for x,y in [regions[0],regions[0],regions[1]]:click(x,y)
                    s=state();assert s['vars']['changes']==3,s
                    assert [(r['id'],r['values']['score']) for r in s['collections']['runs']]==[('a',6),('b',8)],s
                    assert sorted(s['instance_vars'].values())==[1,2],s
                    snap('edited.png');wait_window().configure(width=720,height=1000);D.sync();time.sleep(.5);snap('narrow.png');expected=s
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18776,app);window();time.sleep(.5);snap('restored.png');assert state()==expected,(state(),expected)
                    print('PASS native scoped scenes, three physical clicks, independent locals and dataset mutations, exact restart',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
