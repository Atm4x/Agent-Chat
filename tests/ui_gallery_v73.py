"""Frozen v0.72 baseline and v0.73 native graphic/collection transaction acceptance."""
import os, subprocess, tempfile, time, sys, sqlite3
from pathlib import Path
ROOT=Path.cwd()
BASELINE='--baseline' in sys.argv
DEST=ROOT/'evidence/v73'/('baseline' if BASELINE else 'gallery')
BIN=Path(os.environ.get('AC73_BIN',str(ROOT/'target/debug/agent-chat'))).resolve()
DEST.mkdir(parents=True,exist_ok=True)

def main():
    with tempfile.TemporaryDirectory(prefix='ac73-') as tmp:
        env=os.environ.copy();env.update(DISPLAY=':73',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18773',AGENT_CHAT_URL='http://127.0.0.1:18773/mcp',AGENT_CHAT_DB=tmp+'/review.sqlite')
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        from ui_gallery_v64 import wait_port,stop
        try:
            time.sleep(.5)
            from http_acceptance import Client
            from compounds_v54 import checked,fence
            from nested_runtime_v46 import window,state
            from live_v9 import D,wait_window,snap
            from visual_v9 import click
            from ui_gallery_v67 import centers
            frozen=ROOT/'evidence/v73/first-pass/review.jsx'
            source=fence(frozen.read_text());assert frozen.read_bytes()==(ROOT/'tests/fixtures/v73_mixed/review.jsx').read_bytes()
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18773,app);client=Client();client.connect('v73-review','Mixed review')
                    result=checked(client.tool('validate_message',text=source));print('Validation:',result,flush=True)
                    if BASELINE:
                        assert not result['valid'],result
                        identity=ROOT/'evidence/v73/first-pass/identity-table.jsx'
                        assert identity.read_bytes()==(ROOT/'tests/fixtures/v73_mixed/identity-table.jsx').read_bytes()
                        result=checked(client.tool('validate_message',text=fence(identity.read_text())))
                        print('Identity table validation:',result,flush=True);assert not result['valid'],result
                        return
                    assert result['valid'],result
                    identity=ROOT/'evidence/v73/first-pass/identity-table.jsx'
                    assert identity.read_bytes()==(ROOT/'tests/fixtures/v73_mixed/identity-table.jsx').read_bytes()
                    identity_source=fence(identity.read_text())
                    result=checked(client.tool('validate_message',text=identity_source));assert result['valid'],result
                    print('Identity table validation:',result,flush=True)
                    # Native render of the frozen review, then an authoring variant
                    # that exposes the same ID in the table and selection highlight.
                    checked(client.tool('send_message',text=source,request_id='review'));window();time.sleep(.6)
                    cells=centers(snap('initial.png'),3);print('Cells:',cells,flush=True)
                    def expect(id_,count,revision):
                        s=state();assert s['vars']['chosen']==id_ and s['vars']['clicks']==count,s
                        assert next(r['values'] for r in s['collections']['audit'] if r['id']==id_)=={'status':'Reviewed','revision':revision},s
                    click(*cells[1]);time.sleep(.3);expect('b',1,1);snap('reviewed.png')
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.8)
                    cells=centers(snap('narrow.png'),3);print('Narrow cells:',cells,flush=True)
                    click(*cells[2]);time.sleep(.3);expect('c',2,2);snap('narrow-reviewed.png')
                    expected=state();assert expected['collections']['audit'][1]['values']=={'status':'Reviewed','revision':1},expected
                    stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18773,app);window();time.sleep(.7);snap('restored.png');assert state()==expected,(state(),expected)
                    with sqlite3.connect(env['AGENT_CHAT_DB']) as db:assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
                    print('PASS physical clicks, collection edits, width change and exact restart',expected,flush=True)
                    # New disposable chats keep gallery screenshots self-contained.
                    stop(app);env['AGENT_CHAT_DB']=tmp+'/linked.sqlite';os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18773,app);client=Client();client.connect('v73-linked','Linked review')
                    linked=fence((ROOT/'tests/fixtures/v73_mixed/linked-review.jsx').read_text());result=checked(client.tool('validate_message',text=linked));assert result['valid'],result
                    checked(client.tool('send_message',text=linked,request_id='linked'));window();time.sleep(.7)
                    cells=centers(snap('linked-initial.png'),3);click(*cells[1]);expect('Recovery',1,1);snap('linked-reviewed.png')
                    click(*cells[2]);expect('Serving',2,2)
                    # Selecting a table row shares the chosen state without replaying the graph handler.
                    click(540,330);assert state()['vars']=={'chosen':'Schema','clicks':2.0},state()
                    click(540,406);expect('Serving',2,2);snap('linked-final.png')
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.8);snap('linked-narrow.png')
                    # Identity-table fixture is independently frozen and checked in real UI.
                    stop(app);env['AGENT_CHAT_DB']=tmp+'/identity.sqlite';os.environ['AGENT_CHAT_DB']=env['AGENT_CHAT_DB']
                    app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18773,app);client=Client();client.connect('v73-identity','Identity table')
                    checked(client.tool('send_message',text=identity_source,request_id='identity'));window();time.sleep(.7);snap('identity-initial.png')
                    click(520,231);click(520,231);assert state()['vars']['sort']=='id:desc',state()
                    snap('identity-sorted.png')
                    click(520,307);assert state()['vars']['selected']=='schema',state()
                    click(560,178)
                    from Xlib import X, XK
                    from Xlib.ext import xtest
                    for ch in 'schema':
                        key=D.keysym_to_keycode(XK.string_to_keysym(ch))
                        xtest.fake_input(D,X.KeyPress,key);xtest.fake_input(D,X.KeyRelease,key)
                    D.sync();time.sleep(.9)
                    assert state()['vars']=={'query':'schema','sort':'id:desc','selected':'schema'},state()
                    snap('identity-filtered.png')
                    wait_window().configure(width=720,height=1000);D.sync();time.sleep(.8);snap('identity-narrow.png')
                    expected=state();stop(app);app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log);wait_port(18773,app);window();time.sleep(.6)
                    assert state()==expected,(state(),expected);snap('identity-restored.png')
                    print('PASS linked review, identity table sort/search/selection and exact restart',expected,flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
