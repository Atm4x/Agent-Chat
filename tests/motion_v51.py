"""Disposable MCP/Rune acceptance for reactive layout transitions."""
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


if sys.argv[1] == 'seed':
    client = Client()
    client.connect('motion-v51', 'Reactive motion')
    for suffix in ['jsx', 'json']:
        text = fence(Path(f'tests/fixtures/v51_motion.{suffix}').read_text())
        assert checked(client.tool('validate_message', text=text))['valid']
    assert not checked(client.tool('validate_message', text=fence('state n=1;<Box opacity={2}/>')))['valid']
    checked(client.tool('send_message', text=fence(Path('tests/fixtures/v51_motion.jsx').read_text()), request_id='motion-fixture'))
    from nested_runtime_v46 import window
    window()('initial.png')
    print('PASS JSX/JSON validation and real MCP publication', flush=True)
elif sys.argv[1] == 'click':
    from visual_v9 import click
    from live_v9 import snap
    click(int(sys.argv[2]), int(sys.argv[3]))
    snap(sys.argv[4])
    values = state()
    assert values.get('expanded', False) == (sys.argv[5] == 'true'), values
    print('PASS native click, logical target state, no user message', values, flush=True)
