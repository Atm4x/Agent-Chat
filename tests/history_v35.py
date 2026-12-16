"""Large history fixture for a fresh disposable Agent Chat database and 1400x900 X11 window.
Run seed, then verify. Synthetic tool records are never executed; messages use real MCP.
Inspect native-far/updated/return screenshots for correct visible output and scroll position.
"""
import json, os, sqlite3, sys, time
from pathlib import Path
import pyautogui as pg
from live_v9 import D, wait_window, snap, tool, Client

DB = Path(os.environ['AGENT_CHAT_DB'])
BASE = Path(os.environ['AC35_TEST_DIR'])
AGENT = 'history-v35'


def click(x, y):
    origin = D.screen().root.translate_coords(wait_window(), 0, 0)
    pg.click(x + origin.x, y + origin.y)


def seed():
    with sqlite3.connect(DB) as c:
        assert c.execute('SELECT count(*) FROM messages').fetchone()[0] == 0
    a = Client()
    a.connect(AGENT, 'A History fixture')
    tool(a, 'send_message', text='**Projection stress fixture.** 5000 recorded tool calls follow.', request_id='first')
    with sqlite3.connect(DB, timeout=5) as c:
        for i in range(5000):
            record = dict(operation=dict(kind='terminal', backend='sh', command=f'rg -n symbol_{i:05d} src/module.rs', timeout_seconds=30), root='/disposable/history-fixture', status='succeeded', expires_at=0, stdout=f'history-output-{i:05d}\n'+'diagnostic line\n'*512, stderr='', exit_code=0, elapsed_ms=4)
            mid = c.execute("INSERT INTO messages(agent,role,text,request_id) VALUES(?,'tool',?,?)", (AGENT,json.dumps(record),f'fixture-{i}')).lastrowid
            c.execute("INSERT INTO proxy_calls(message_id,session_id,status,expires) VALUES(?,?,'succeeded',0)", (mid,'synthetic-history-fixture'))
            if i == 4800:
                target = mid
    b = Client()
    b.connect('history-v35-other', 'B Other chat')
    tool(b, 'send_message', text='Independent conversation.', request_id='other')
    path = BASE/'state.json'
    path.write_text(json.dumps(dict(credentials=a.credentials,target=target)))
    os.chmod(path,0o600)
    time.sleep(2)
    snap('native-collapsed.png')
    print('Seeded 5000 synthetic operations and two real MCP messages.')


def verify():
    state = json.loads((BASE/'state.json').read_text())
    click(90,123)
    time.sleep(2)
    # Dismiss the transient error if the external stress-fixture writer held SQLite's lock.
    click(1184,871)
    click(1319,30)
    time.sleep(.5)
    click(550,85)
    pg.write('history-output-04800',.015)
    click(1357,83)
    time.sleep(1.5)
    snap('native-search-result.png')
    click(650,138)
    time.sleep(2)
    snap('native-far.png')
    with sqlite3.connect(DB,timeout=3) as c:
        row = json.loads(c.execute('SELECT text FROM messages WHERE id=?',(state['target'],)).fetchone()[0])
        row['stdout'] = 'updated-live-result-04800\n'+'diagnostic line\n'*512
        row['elapsed_ms'] = 7
        c.execute('UPDATE messages SET text=? WHERE id=?',(json.dumps(row),state['target']))
    time.sleep(2)
    snap('native-updated.png')
    a = Client()
    a.credentials = state['credentials']
    message = tool(a,'send_message',text='New live message while browsing history.',request_id='v35-live')
    time.sleep(1)
    with sqlite3.connect(DB) as c:
        assert c.execute('SELECT seen FROM agents WHERE id=?',(AGENT,)).fetchone()[0] < message['id']
    click(1343,76)
    time.sleep(2)
    with sqlite3.connect(DB) as c:
        assert c.execute('SELECT seen FROM agents WHERE id=?',(AGENT,)).fetchone()[0] >= message['id']
    snap('native-latest.png')
    click(90,172)
    time.sleep(2)
    snap('native-other-chat.png')
    click(90,123)
    time.sleep(2)
    snap('native-return.png')
    print('PASS archive read frontier; inspect screenshots for search, update and switching.')


if __name__ == '__main__':
    {'seed':seed,'verify':verify}[sys.argv[1]]()
