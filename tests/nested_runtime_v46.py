"""Disposable MCP/Rune acceptance for nested collection scopes and derived values."""
import json, os, sys, time, sqlite3
from pathlib import Path
from http_acceptance import Client

def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
    return json.loads(row[0])[0] if row else {'vars':{},'instance_vars':{},'collections':{}}

def cell(group,run):
    prefix='@groups/'+group.encode().hex()+'/runs/'+run.encode().hex()+'/'
    return {k.rsplit('/',1)[1].removeprefix('__cmp_cell_'):v for k,v in state().get('instance_vars',{}).items() if k.startswith(prefix)}

def window():
    from live_v9 import D,wait_window,snap
    from Xlib import X
    w=wait_window();w.map();w.configure(width=1400,height=1000);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(1.2)
    return snap

def seed():
    c=Client();c.connect('nested-v46','Nested scopes')
    source=Path('tests/fixtures/v46_nested.ui').read_text()
    text='```agent-ui\n'+source.strip()+'\n```'
    assert c.tool('validate_message',text=text)['structuredContent']['valid']
    c.send('### Nested scopes\n\n'+text)
    window()('initial.png')
    print('PASS native markup compilation and publication',flush=True)

if __name__=='__main__':
    if sys.argv[1]=='seed':seed()
    elif sys.argv[1]=='click':
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);print(state(),flush=True)
    elif sys.argv[1]=='exercise':
        from visual_v9 import click
        from live_v9 import snap
        click(467,441);assert cell('A','X')=={'count':18.0,'enabled':True};assert not cell('B','X')
        click(863,441);assert cell('B','X')=={'count':45.0,'enabled':True};assert state()['vars']['updates']==2
        click(598,153);assert state()['vars']['scale']==3
        click(507,476);assert cell('A','X')['count']==42;assert cell('B','X')['count']==45
        click(617,735);assert [r['id'] for r in state()['collections']['groups']]==['B','A'];snap('reordered.png')
        print('PASS independent nested instances, derived score after scale update, reorder',flush=True)
    elif sys.argv[1]=='after-restart':
        snap=window();snap('restored.png');from visual_v9 import click
        assert cell('A','X')['count']==42 and cell('B','X')['count']==45
        click(1140,735);assert not cell('A','X') and cell('B','X')['count']==45;snap('removed.png')
        click(480,797);assert [r['id'] for r in state()['collections']['groups']]==['B','A'];assert not cell('A','X') and cell('B','X')['count']==45;snap('reinserted.png')
        with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
            assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
        print('PASS restart, parent removal, fresh reinsertion, zero user messages',flush=True)
    elif sys.argv[1]=='restore':window()('restored.png');print(state(),flush=True)
