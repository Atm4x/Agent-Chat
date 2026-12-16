"""Native desktop/MCP acceptance for message times and interrupted long waits.
All operations use a fresh temporary database and a disposable working directory.
"""
import concurrent.futures
import os
import sqlite3
import subprocess
import tempfile
import time
from pathlib import Path

ROOT = Path.cwd()
DEST = ROOT / 'evidence/v76/acceptance'
BIN = ROOT / 'target/debug/agent-chat'


def main():
    DEST.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac76-') as tmp:
        db = Path(tmp) / 'chat.sqlite'
        env = dict(os.environ, DISPLAY=':176', XAUTHORITY=tmp+'/xauth', RUNE_CPU_FIRST='only', AGENT_CHAT_EVIDENCE=str(DEST), AGENT_CHAT_PORT='18776', AGENT_CHAT_URL='http://127.0.0.1:18776/mcp', AGENT_CHAT_DB=str(db))
        for k in ('AGENT_CHAT_PROXY_ROOT', 'AGENT_CHAT_TERMINAL_BACKEND'):
            env.pop(k, None)
            os.environ.pop(k, None)
        Path(env['XAUTHORITY']).touch()
        os.environ.update(env)
        from ui_gallery_v64 import wait_port, stop
        xvfb = subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            from transport_v74 import Utf8Client
            from live_v9 import D, snap, tool, wait_window
            from nested_runtime_v46 import window
            from visual_v9 import click
            import pyautogui as pg

            def send(text):
                click(600,961)
                pg.write(text,interval=.005)
                pg.press('enter')
                time.sleep(.25)

            def timestamps():
                with sqlite3.connect(db) as conn:
                    return conn.execute("SELECT m.id,m.role,m.text,t.sent_at FROM messages m LEFT JOIN message_times t ON t.message_id=m.id WHERE m.role IN ('user','agent') ORDER BY m.id").fetchall()

            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18776,app)
                    a=Utf8Client(); a.connect('v76','Message times and steering')
                    tool(a,'send_message',text='Ready for a long-running operation.',request_id='seed')
                    window(); time.sleep(.4)
                    click(1363,30); click(1122,85); click(1338,129)
                    assert tool(a,'get_terminal_environment')['enabled']
                    pg.press('esc'); time.sleep(.25)
                    send('Timestamp test.')
                    snap('queued.png')
                    before=timestamps()
                    assert len(before)==2 and all(r[3] is not None for r in before),before
                    p=tool(a,'read_inbox'); assert p['messages'][0]['content'][0]['text']=='Timestamp test.'
                    time.sleep(.3); snap('delivered.png')
                    tool(a,'ack_inbox',through_revision=p['inbox_revision']); time.sleep(.3); snap('read.png')
                    assert timestamps()==before
                    # Explicitly zero-wait, positive deadline and subsequent interruption by a real new message.
                    result=tool(a,'request_terminal',command="printf 'started\\n'; sleep 8; printf 'finished\\n'",request_id='long',wait_ms=0)
                    mid=result['message_id']; assert not result['finished'] and result['wait_reason']=='snapshot',result
                    start=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',wait_ms=3000)
                    assert start['data']=='started\n' and start['wait_reason']=='available',start
                    offset=start['next_offset']
                    deadline=tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=100)
                    assert not deadline['finished'] and deadline['wait_reason']=='deadline',deadline
                    deadline=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=offset,wait_ms=100)
                    assert deadline['timed_out'] and deadline['wait_reason']=='deadline',deadline
                    w1=Utf8Client(); w1.credentials=a.credentials.copy()
                    w2=Utf8Client(); w2.credentials=a.credentials.copy()
                    with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
                        f1=pool.submit(w1.tool,'wait_local_tool_result',message_id=mid,timeout_ms=12000)
                        f2=pool.submit(w2.tool,'read_local_tool_output',message_id=mid,stream='stdout',offset=offset,wait_ms=12000)
                        for _ in range(40):
                            observation=tool(a,'agent_status')['observation']
                            if observation['active_rpcs']>=3: break
                            time.sleep(.05)
                        else: raise AssertionError('Both long waits did not register')
                        assert not f1.done() and not f2.done()
                        begin=time.monotonic()
                        send('Inspect the running result before another command.')
                        r1=f1.result(timeout=3)['structuredContent']; r2=f2.result(timeout=3)['structuredContent']
                        elapsed=time.monotonic()-begin
                    assert elapsed<3 and r1['wait_reason']==r2['wait_reason']=='steering',(elapsed,r1,r2)
                    assert not r1['finished'] and r1['call']['status']=='running',r1
                    assert not r2['finished'] and not r2['timed_out'] and r2['next_offset']==offset,r2
                    for r in (r1,r2):
                        assert r['steering']['pending'] and r['steering']['messages'][0]['content'][0]['text']=='Inspect the running result before another command.',r
                    blocked=tool(a,'request_terminal',command='printf no',request_id='blocked')
                    assert blocked['code']=='STEERING_REQUIRED' and not blocked['executed'],blocked
                    page=tool(a,'read_inbox'); tool(a,'ack_inbox',through_revision=page['inbox_revision'])
                    final=tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=12000)
                    assert final['finished'] and final['wait_reason']=='finished' and final['call']['status']=='succeeded',final
                    output=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=offset)
                    assert output['finished'] and output['wait_reason']=='finished' and output['data']=='finished\n',output
                    tool(a,'send_message',text='The original operation finished without replay or cancellation.',request_id='settled')
                    time.sleep(.4); snap('settled.png')
                    saved=timestamps()
                    assert len(saved)==4 and all(r[3] is not None for r in saved),saved
                    with sqlite3.connect(db) as conn:
                        assert conn.execute("SELECT count(*) FROM messages WHERE request_id='long'").fetchone()[0]==1
                        assert conn.execute("SELECT count(*) FROM messages WHERE request_id='blocked'").fetchone()[0]==0
                        assert conn.execute("SELECT count(*) FROM message_times t JOIN messages m ON m.id=t.message_id WHERE m.role='tool'").fetchone()[0]==0
                    print(f'PASS both real long waits interrupted in {elapsed:.3f}s including GUI input; no cancellation or replay; deadline, snapshot and settlement distinct',flush=True)
                    wait_window().configure(width=720,height=1000); D.sync(); time.sleep(.5); snap('narrow.png')
                except Exception:
                    log.seek(0); print(log.read()[-3000:],flush=True); raise
                finally: stop(app)
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18776,app); window(); time.sleep(.4)
                    assert timestamps()==saved
                    snap('restart.png')
                    print('PASS persisted original send times and receipts after restart; native timestamp captures at 1400 and 720px',flush=True)
                finally: stop(app)
        finally: stop(xvfb)


if __name__=='__main__': main()
