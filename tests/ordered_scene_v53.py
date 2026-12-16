"""Disposable native/MCP acceptance for ordered geometry and picking."""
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
        return {**{'picked': '', 'showGroup': True}, **(json.loads(row[0])[0]['vars'] if row else {})}


def seed():
    c = Client()
    c.connect('ordered-v53', 'Ordered graphics')
    for suffix in ['jsx', 'json']:
        text = fence(Path(f'tests/fixtures/v53_ordered_scene.{suffix}').read_text())
        assert checked(c.tool('validate_message', text=text))['valid']
    doc = json.loads(Path('tests/fixtures/v53_ordered_scene.json').read_text())
    doc['children'][0]['children'][1]['spec']['nodes'][2]['shapes'] = []
    assert not checked(c.tool('validate_message', text=fence(json.dumps(doc))))['valid']
    checked(c.tool('send_message', text=fence(Path('tests/fixtures/v53_ordered_scene.jsx').read_text()), request_id='ordered-fixture'))
    from nested_runtime_v46 import window
    window()('initial.png')
    print('PASS JSX/JSON validation, mixed arrays rejected, real MCP publication', flush=True)


if __name__ == '__main__':
    if sys.argv[1] == 'seed':
        seed()
    elif sys.argv[1] == 'exercise':
        from live_v9 import snap
        from visual_v9 import click
        # Locate the actual unoccluded background color; the left/top edges of
        # the 340x180 rect are at scene coordinates (10,10).
        initial = snap('initial.png')
        import numpy as np
        arr = np.asarray(initial)
        y, x = np.where(np.all(arr == [35,60,98], axis=2))
        assert len(x)>2000, 'Background not found'
        sx, sy = int(x.min())-10, int(y.min())-10
        # Check geometry paint order before dispatching real native clicks.
        for px, py, rgb in [(20,20,[35,60,98]),(100,55,[37,123,131]),(155,100,[164,117,206]),(180,105,[213,167,78]),(210,115,[227,91,98])]:
            assert np.array_equal(arr[sy+py,sx+px],rgb),(px,py,arr[sy+py,sx+px],rgb)
        def pick(px,py,name):
            click(sx+px,sy+py)
            assert state()['picked']==name,(state(),name)
            snap(f'picked-{name}.png')
        for px,py,name in [(20,20,'back'),(100,55,'middle'),(155,100,'core'),(180,105,'cap'),(210,115,'front')]:
            pick(px,py,name)
        print('PASS all five overlapping paint and pick priorities, zero user messages',state(),flush=True)
    elif sys.argv[1] == 'click':
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]),int(sys.argv[3]))
        snap(sys.argv[4])
        expected=json.loads(sys.argv[5]);actual=state()
        assert all(actual[k]==v for k,v in expected.items()),(actual,expected)
        print('PASS native click',actual,flush=True)
