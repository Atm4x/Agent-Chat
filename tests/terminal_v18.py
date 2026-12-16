"""Live output acceptance using a disposable native window and actual MCP HTTP."""
import os, time, threading, sqlite3
from http_acceptance import Client
from live_v9 import wait_window, snap, tool
from graphics_v10 import click


def main():
    w = wait_window()
    g = w.get_geometry()
    assert (g.width, g.height) == (1600, 1200), (g.width,g.height)
    x=lambda v:round(v*g.width/1408)
    y=lambda v:round(v*g.height/1056)
    a=Client();a.connect('terminal-v18','Build agent')
    env=tool(a,'get_terminal_environment')
    assert env['enabled'] and env['live_output'] and env['wait_result_max_ms']==120000
    script="printf 'Compiling workspace...\\n'\nsleep 4\nprintf 'Running checks...\\n'; printf 'Example diagnostic\\n' >&2\nsleep 4\nprintf 'All fixture checks complete.\\n'"
    req=tool(a,'request_terminal',command=script,request_id='live-test',timeout_seconds=30)
    mid=req['message_id'];assert req['call']['status']=='pending'
    assert not tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=0)['finished']
    time.sleep(.8);snap('pending.png')
    # Five source lines in the review card, so button is one line below v17.
    click(x(520),y(327))
    for _ in range(25):
        call=tool(a,'get_local_tool_result',message_id=mid)['call']
        if call['status']=='running' and 'Compiling workspace' in call['stdout']:break
        time.sleep(.15)
    assert call['status']=='running' and call['stdout']=='Compiling workspace...\n',call
    assert call['exit_code'] is None
    time.sleep(.4);snap('live-first.png')
    short=tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=150)
    assert not short['finished'] and short['call']['status']=='running',short
    # A separate MCP transport can wait concurrently using the same authenticated chat session.
    waiter=Client();waiter.credentials=a.credentials.copy()
    result=[]
    thread=threading.Thread(target=lambda:result.append(tool(waiter,'wait_local_tool_result',message_id=mid,timeout_ms=20000)))
    thread.start()
    for _ in range(40):
        call=tool(a,'get_local_tool_result',message_id=mid)['call']
        if 'Running checks' in call['stdout']:break
        time.sleep(.15)
    assert call['status']=='running' and call['stderr']=='Example diagnostic\n',call
    assert thread.is_alive()
    time.sleep(.4);snap('live-second.png')
    thread.join(20);assert result and result[0]['finished'],result
    final=result[0]['call'];assert final['status']=='succeeded' and final['exit_code']==0,final
    assert final['stdout']=='Compiling workspace...\nRunning checks...\nAll fixture checks complete.\n'
    assert final['stderr']=='Example diagnostic\n'
    time.sleep(.4);snap('completed.png')
    assert tool(a,'request_terminal',command=script,request_id='live-test',timeout_seconds=30)['call']==final
    b=Client();b.connect('other','Other agent')
    assert b.tool('wait_local_tool_result',message_id=mid,timeout_ms=0).get('isError')
    assert a.tool('wait_local_tool_result',message_id=mid,timeout_ms=120001).get('isError')
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='tool'").fetchone()[0]==1
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
    print('PASS: actual output visible before exit; independent wait; bounded wait; one durable record; exact final result; session isolation; no user messages')

if __name__=='__main__':main()
