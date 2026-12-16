"""Disposable MCP/Rune native acceptance for hierarchical scene coordinates."""
import json
import os
import sqlite3
import sys
from pathlib import Path
from http_acceptance import Client


def checked(result):
    assert not result.get('isError'), result
    return result['structuredContent']


def fence(source):
    return '```agent-ui\n' + source.strip() + '\n```'


def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row = db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0] == 0
        return json.loads(row[0])[0]['vars'] if row else {}


def seed():
    c = Client()
    c.connect('groups-v52', 'Hierarchical graphics')
    for suffix in ['jsx', 'json']:
        text = fence(Path(f'tests/fixtures/v52_groups.{suffix}').read_text())
        assert checked(c.tool('validate_message', text=text))['valid']
    invalid = 'state x=1;<Graphics width={300} height={200}><SceneGroup rotation={missing}><SceneShape id="a" geometry={{kind:"circle",center:[20,20],radius:5}} fill="#fff"/></SceneGroup></Graphics>'
    assert not checked(c.tool('validate_message', text=fence(invalid)))['valid']
    checked(c.tool('send_message', text=fence(Path('tests/fixtures/v52_groups.jsx').read_text()), request_id='groups-fixture'))
    from nested_runtime_v46 import window
    window()('initial.png')
    print('PASS JSX/JSON validation, invalid group rejected, real MCP publication', flush=True)


if __name__ == '__main__':
    if sys.argv[1] == 'seed':
        seed()
    elif sys.argv[1] == 'click':
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]), int(sys.argv[3]))
        snap(sys.argv[4])
        expected = json.loads(sys.argv[5])
        values = state()
        defaults = {'turned': False, 'toolVisible': True, 'picked': '', 'clicks': 0}
        actual = {**defaults, **values}
        assert all(actual[k] == v for k,v in expected.items()), (actual, expected)
        print('PASS native click, expected state, zero user messages', actual, flush=True)
