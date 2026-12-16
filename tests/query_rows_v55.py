"""Native fixture for expression rows, fragments, stable local identity and persistence."""
import json
import os
import sqlite3
import sys
from pathlib import Path
from compounds_v54 import checked, fence, payload
from http_acceptance import Client
from nested_runtime_v46 import state, window


def verify(total, threshold, count, latency=None):
    s = state()
    v = s['vars']
    assert v.get('total', 0) == total and v.get('threshold', 15) == threshold, s
    assert v.get('selected') == 'a', s
    cells = s.get('instance_vars', {})
    assert len(cells) == 1, cells
    key, value = next(iter(cells.items()))
    assert key.startswith('@!') and '/61/' in key and key.endswith('/__cmp_run_count'), key
    assert value == count, cells
    if latency is not None:
        assert payload(v['runs'])[0]['ms'] == latency, v
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0] == 0


if __name__ == '__main__':
    if sys.argv[1] == 'seed':
        c = Client()
        c.connect('query-v55', 'Expression rows')
        for suffix in ['jsx', 'json']:
            source = Path('tests/fixtures/v55_query_rows.' + suffix).read_text()
            assert checked(c.tool('validate_message', text=fence(source)))['valid']
        checked(c.tool('send_message', text=fence(Path('tests/fixtures/v55_query_rows.jsx').read_text()), request_id='query-rows'))
        window()('initial.png')
        print('PASS independently authored JSON and JSX validation and native publication')
    elif sys.argv[1] == 'exercise':
        from visual_v9 import click
        from live_v9 import snap
        click(600, 395)
        click(1074, 561)
        click(1074, 561)
        verify(24, 15, 2)
        snap('baseline-count.png')
        click(980, 645)
        verify(24, 10, 2)
        snap('narrow.png')
        click(1158, 527)
        verify(24, 10, 2, 5)
        snap('reordered.png')
        click(1074, 480)
        verify(29, 10, 3, 5)
        snap('after-reorder-click.png')
        print('PASS selection, filter, reordering, per-key local count, current row values and zero user messages')
    elif sys.argv[1] == 'restore':
        window()('restored.png')
        verify(29, 10, 3, 5)
        print('PASS restored query, selected identity and component-local state')
