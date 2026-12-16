"""Run against a fresh X11 desktop with AGENT_CHAT_TERMINAL_BACKEND=sh.
Use a disposable AGENT_CHAT_PROXY_ROOT, fresh database, and no existing chats.
The script creates only a small uniquely named fixture inside that directory.
"""
import os, time, uuid
from pathlib import Path
from http_acceptance import Client
from live_v9 import wait_window, snap, tool
from graphics_v10 import click

def main():
    root = Path(os.environ['AGENT_CHAT_PROXY_ROOT']).resolve()
    name = 'terminal-fixture-' + uuid.uuid4().hex[:8] + '.txt'
    target = root / name
    w = wait_window()
    g = w.get_geometry()
    if (g.width, g.height) != (1600, 1200):
        raise RuntimeError('Test requires 1600x1200 window')
    x = lambda v: round(v * g.width / 1408)
    y = lambda v: round(v * g.height / 1056)
    a = Client()
    a.connect('terminal-v17', 'Terminal agent')
    environment = tool(a, 'get_terminal_environment')
    assert environment['enabled'] and environment['backend'] == 'sh'
    assert Path(environment['root']) == root
    script = f"printf 'hello from shell\\n'\nprintf 'diagnostic\\n' >&2\nprintf 'local fixture' > {name}\nexit 0"
    req = tool(a, 'request_terminal', command=script, request_id='fixture')
    assert req['call']['status'] == 'pending' and not target.exists()
    time.sleep(0.8)
    snap('pending.png')
    click(x(520), y(309))
    for _ in range(50):
        call = tool(a, 'get_local_tool_result', message_id=req['message_id'])['call']
        if call['status'] not in ('pending', 'running'):
            break
        time.sleep(0.2)
    assert call['status'] == 'succeeded' and call['exit_code'] == 0, call
    assert call['stdout'] == 'hello from shell\n' and call['stderr'] == 'diagnostic\n'
    assert target.read_text() == 'local fixture'
    time.sleep(0.4)
    snap('collapsed.png')
    click(x(680), y(113))
    time.sleep(0.4)
    snap('completed.png')
    assert tool(a, 'request_terminal', command=script, request_id='fixture')['call'] == call
    assert a.tool('request_terminal', command='printf no', request_id='fixture').get('isError')
    b = Client()
    b.connect('terminal-other', 'Other agent')
    assert b.tool('get_local_tool_result', message_id=req['message_id']).get('isError')
    assert a.tool('request_terminal', command='printf x', request_id='invalid', timeout_seconds=601).get('isError')
    print('PASS: native approval, real shell execution, captured output, idempotency, session isolation and timeout validation')

if __name__ == '__main__':
    main()
