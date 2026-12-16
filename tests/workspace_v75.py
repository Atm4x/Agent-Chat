"""Disposable native desktop/MCP acceptance: no project, owner trust and steering."""
import os, subprocess, tempfile, time, sqlite3
from pathlib import Path
ROOT=Path.cwd()
DEST=ROOT/'evidence/v75/workspace'
BIN=ROOT/'target/debug/agent-chat'

def main():
    DEST.mkdir(parents=True,exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='ac75-workspace-') as tmp:
        env=dict(os.environ,DISPLAY=':175',XAUTHORITY=tmp+'/xauth',RUNE_CPU_FIRST='only',AGENT_CHAT_EVIDENCE=str(DEST),AGENT_CHAT_PORT='18775',AGENT_CHAT_URL='http://127.0.0.1:18775/mcp',AGENT_CHAT_DB=tmp+'/chat.sqlite')
        for k in ('AGENT_CHAT_PROXY_ROOT','AGENT_CHAT_TERMINAL_BACKEND'):
            env.pop(k,None);os.environ.pop(k,None)
        Path(env['XAUTHORITY']).touch();os.environ.update(env)
        file=Path(tmp)/'fixture.txt';file.write_text('old\n')
        from ui_gallery_v64 import wait_port,stop
        xvfb=subprocess.Popen(['Xvfb',env['DISPLAY'],'-screen','0','1600x1200x24','-ac'],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
        try:
            time.sleep(.5)
            from transport_v74 import Utf8Client
            from live_v9 import D,snap,tool,wait_window
            from nested_runtime_v46 import window
            from visual_v9 import click
            import pyautogui as pg
            with open(DEST/'app.log','w+') as log:
                app=subprocess.Popen([str(BIN)],cwd=tmp,env=env,stdout=log,stderr=log)
                try:
                    wait_port(18775,app);a=Utf8Client();credentials=a.connect('optional-project','Optional workspace')
                    workspace=credentials['workspace'];assert workspace['project_required'] is False,workspace
                    ctx=tool(a,'get_project_context');assert ctx['root'] is None and not ctx['available'] and not ctx['project_required'],ctx
                    e=tool(a,'get_terminal_environment');assert e['root']==str(Path(tmp).resolve()) and e['root_source']=='application_cwd' and not e['enabled'] and not e['typed_read_enabled'],e
                    assert a.tool('read_file',path='fixture.txt',request_id='before-read').get('isError')
                    assert a.tool('request_terminal',command='pwd',request_id='before-shell').get('isError')
                    tool(a,'send_message',text='Project is optional. Waiting for local execution trust.',request_id='seed');window();time.sleep(.4);snap('initial.png')
                    click(1363,30);click(1122,85);snap('access-disabled.png');click(1338,129);snap('access-enabled.png')
                    e=tool(a,'get_terminal_environment');assert e['enabled'] and e['typed_read_enabled'] and e['typed_write_enabled'] and e['tool_route']=='agent_chat',e
                    pg.press('esc');time.sleep(.25)
                    assert tool(a,'read_file',path='fixture.txt',request_id='read')['call']['stdout']=='old\n'
                    assert tool(a,'request_terminal',command='cat fixture.txt',request_id='shell',wait_ms=3000)['call']['stdout']=='old\n'
                    patch='*** Begin Patch\n*** Update File: fixture.txt\n@@\n-old\n+new\n*** End Patch'
                    assert tool(a,'apply_patch',request_id='patch',patch=patch)['call']['status']=='succeeded';assert file.read_text()=='new\n'
                    click(600,961);pg.write('Inspect before editing again.',interval=.005);pg.press('enter');time.sleep(.5)
                    r=a.tool('read_file',path='fixture.txt',request_id='steering-read');assert not r.get('isError'),r
                    assert 'Inspect before editing again.' in str(r),r
                    read_id=r['structuredContent']['message_id']
                    blocked=tool(a,'request_terminal',command='pwd',request_id='blocked');assert blocked['code']=='STEERING_REQUIRED' and blocked['executed'] is False,blocked
                    page=tool(a,'read_inbox');assert page['messages'][0]['content'][0]['text']=='Inspect before editing again.',page
                    assert tool(a,'ack_inbox',through_revision=page['inbox_revision'])['mutation_gate']=='open'
                    assert tool(a,'wait_local_tool_result',message_id=read_id,timeout_ms=5000)['call']['stdout']=='new\n'
                    shell=tool(a,'request_terminal',command='pwd',request_id='after-ack',wait_ms=3000);assert shell['call']['stdout'].strip()==str(Path(tmp).resolve()),shell
                    snap('timeline.png')
                    b=Utf8Client();b.connect('untrusted','Untrusted');assert b.tool('read_file',path='fixture.txt',request_id='no-read').get('isError')
                    assert b.tool('request_terminal',command='pwd',request_id='no-shell').get('isError')
                    print('PASS optional project, explicit owner trust, native default shell, direct read/patch, steering delivery and gating, chat isolation',flush=True)
                except Exception:
                    log.seek(0);print(log.read()[-3000:],flush=True);raise
                finally:stop(app)
        finally:stop(xvfb)

if __name__=='__main__':main()
