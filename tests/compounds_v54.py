"""Disposable native/MCP acceptance for structural values and pure array queries."""
import json, os, sqlite3, sys
from pathlib import Path
from http_acceptance import Client

def checked(result):
    assert not result.get('isError'), result
    return result['structuredContent']

def fence(source):
    return '```agent-ui\n'+source.strip()+'\n```'

def state():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        row=db.execute('SELECT payload FROM visual_state ORDER BY message_id DESC LIMIT 1').fetchone()
        assert db.execute("SELECT count(*) FROM messages WHERE role='user'").fetchone()[0]==0
        return json.loads(row[0])[0]['vars'] if row else {}

def payload(value):
    if isinstance(value,dict) and set(value)=={'record'}:
        return {k:payload(v) for k,v in value['record'].items()}
    if isinstance(value,dict) and set(value)=={'array_type','items'}:
        return [payload(v) for v in value['items']]
    if isinstance(value,list):return [payload(v) for v in value]
    return value

if __name__=='__main__':
    from nested_runtime_v46 import window
    if sys.argv[1]=='seed':
        c=Client();c.connect('compounds-v54','Structural queries')
        for suffix in ['jsx','json']:
            assert checked(c.tool('validate_message',text=fence(Path('tests/fixtures/v54_compounds.'+suffix).read_text())))['valid']
        for bad in ["state a=[record({score:1})];<Text>{map(a,x=>x.missing)}</Text>","state a=typed_array('text',[]);<Button onClick={()=>setA([1])}>Bad</Button>","state a=[1];<Text>{map(a,x=>map(a,y=>map(a,z=>x+y+z)))}</Text>"]:
            assert not checked(c.tool('validate_message',text=fence(bad)))['valid']
        checked(c.tool('send_message',text=fence(Path('tests/fixtures/v54_compounds.jsx').read_text()),request_id='compound-query'))
        window()('initial.png');print('PASS JSX/JSON validation, invalid expressions reject, publication',flush=True)
    elif sys.argv[1]=='click':
        from visual_v9 import click
        from live_v9 import snap
        click(int(sys.argv[2]),int(sys.argv[3]));snap(sys.argv[4]);actual=state();expected=json.loads(sys.argv[5]);assert all(payload(actual[k])==v for k,v in expected.items()),(actual,expected)
        print('PASS native click',json.dumps(actual),flush=True)
    elif sys.argv[1]=='restore':
        window()('restored.png');actual=state();assert payload(actual['runs'])[0]['ms']==8;assert payload(actual['saved'])==['Baseline','Candidate'];print('PASS persistent structural values',flush=True)
