"""Native timeline acceptance. Only the stress-history rows are synthetic test fixtures.
The last request uses real MCP, real local approval and real shell execution.
Run against a disposable database and workspace; never against a user's history.
"""
import json, os, sqlite3, sys, time
from pathlib import Path
from http_acceptance import Client
from live_v9 import wait_window, snap, tool
from graphics_v10 import click, move
from PIL import ImageChops

DB = os.environ['AGENT_CHAT_DB']
TEMP = Path(os.environ['AC19_TEST_DIR'])
CREDENTIALS = TEMP / 'client.json'
AGENT = 'timeline-v19'
SCRIPT = "grep sample fixture.txt\nprintf 'First live output\\n'\nsleep 8\nprintf 'Final live output\\n'\nprintf 'Example diagnostic\\n' >&2"


def insert_fixture(db, n, command, status='succeeded'):
    record = dict(operation=dict(kind='terminal', backend='sh', command=command, timeout_seconds=30), root=str(TEMP / 'project'), status=status, expires_at=0,
                  stdout=f'Synthetic history fixture {n}\n', stderr='fixture failure\n' if status=='failed' else '', exit_code=1 if status=='failed' else 0, elapsed_ms=12+n%65)
    cursor = db.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?, 'tool', ?, ?)", (AGENT,json.dumps(record),f'fixture-{n}'))
    db.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?,?,?,0)",(cursor.lastrowid,'synthetic-fixture-only',status))


def seed():
    w=wait_window(); print('window',w.get_geometry().width,w.get_geometry().height,flush=True)
    a=Client();a.connect(AGENT,'Workspace agent')
    tool(a,'send_message',text='Inspecting the workspace. The next 100 records are synthetic UI stress fixtures, not real command executions.',request_id='before-fixtures')
    with sqlite3.connect(DB) as db:
        cmds=['rg -n "fn main" src','git status --short','cat Cargo.toml','cargo check --offline','rg -n "impl Store" src']
        for i in range(100): insert_fixture(db,i,cmds[i%len(cmds)])
    tool(a,'send_message',text='**Checkpoint:** the long activity group stays compact. Below is a second group with a real terminal request.',request_id='between-groups')
    with sqlite3.connect(DB) as db:
        insert_fixture(db,100,'git status --short');insert_fixture(db,101,'cat fixture.txt');insert_fixture(db,102,'rg -n "sample" fixture.txt')
    req=tool(a,'request_terminal',command=SCRIPT,request_id='actual-exec',timeout_seconds=30)
    assert req['call']['status']=='pending'
    CREDENTIALS.write_text(json.dumps({'credentials':a.credentials,'mid':req['message_id']}));os.chmod(CREDENTIALS,0o600)
    time.sleep(.8);snap('collapsed-pending.png');print('PASS: 100 fixture calls and second group with actual MCP pending request',flush=True)


def actual_client():
    state=json.loads(CREDENTIALS.read_text());a=Client();a.credentials=state['credentials'];return a,state['mid']


def approve(x,y):
    a,mid=actual_client()
    assert tool(a,'get_local_tool_result',message_id=mid)['call']['status']=='pending'
    click(x,y);move(220,100)
    for _ in range(40):
        call=tool(a,'get_local_tool_result',message_id=mid)['call']
        if call['status']=='running' and 'First live output' in call['stdout']:break
        time.sleep(.12)
    assert call['status']=='running' and call['stdout']=='sample\nFirst live output\n',call
    time.sleep(.3);snap('live-details.png')
    first=snap('animation-a.png');time.sleep(.37);second=snap('animation-b.png')
    # The static command title and layout are unchanged; the running background moves.
    assert ImageChops.difference(first,second).getbbox() is not None
    result=tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=15000)
    assert result['finished'] and result['call']['exit_code']==0,result
    assert result['call']['stdout']=='sample\nFirst live output\nFinal live output\n'
    assert result['call']['stderr']=='Example diagnostic\n'
    time.sleep(.5);snap('completed-details.png')
    assert tool(a,'request_terminal',command=SCRIPT,request_id='actual-exec',timeout_seconds=30)['call']==result['call']
    print('PASS: actual approved command, live output, animated frames, exact stdout/stderr, one durable result',flush=True)


def finish():
    a,mid=actual_client();result=tool(a,'get_local_tool_result',message_id=mid)['call'];assert result['status']=='succeeded'
    tool(a,'send_message',text='**Done.** 100 stress-fixture rows and the second tool group are collapsed; the real shell call completed successfully.',request_id='after')
    time.sleep(.6);snap('collapsed-completed.png')
    with sqlite3.connect(DB) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE agent=? AND role='tool'",(AGENT,)).fetchone()[0]==104
        assert db.execute("SELECT count(*) FROM messages WHERE agent=? AND request_id='actual-exec'",(AGENT,)).fetchone()[0]==1
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
    print('PASS: durable 104 tool records, two message-delimited groups, no user message',flush=True)


if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='approve':approve(int(sys.argv[2]),int(sys.argv[3]))
    elif sys.argv[1]=='finish':finish()
    elif sys.argv[1]=='click':click(int(sys.argv[2]),int(sys.argv[3]));move(220,100);snap(sys.argv[4])
    elif sys.argv[1]=='snap':snap(sys.argv[2])
