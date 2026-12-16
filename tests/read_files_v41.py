"""Native MCP/Rune acceptance for bounded structured read_file. Disposable fixture only."""
import json, os, time
from pathlib import Path
from Xlib import X
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client
import pyautogui as pg

root=Path(os.environ['AC41_PROJECT_ROOT']).resolve()
assert (root/'fixture.txt').read_bytes()==b'first\r\nsecond\r\nlast'
large=('alpha α\\"\t\r\n'*12000).encode()
(root/'large.txt').write_bytes(large)
(root/'binary.dat').write_bytes(b'\x00\xff')
(root/'link.txt').symlink_to(root/'fixture.txt')
(root/'empty.txt').write_bytes(b'')
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.4)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.25)
def settle(client,result):
    deadline=time.monotonic()+10
    while result['call']['status'] in ('queued','running','pending'):
        assert time.monotonic()<deadline
        time.sleep(.025)
        result=tool(client,'get_local_tool_result',message_id=result['message_id'])
    assert result['call']['status']=='succeeded',result
    return result

a=Client();a.connect('read-fixture','A Read files');a.send('Read fixture files and ranges.')
b=Client();b.connect('foreign-fixture','B Other chat');time.sleep(.5);click(90,122)
assert a.tool('read_file',request_id='disabled',files=[{'path':'fixture.txt'}]).get('isError')
click(1363,30);click(1122,85);click(1338,129)
assert tool(a,'list_operation_permissions')['effective']['mode']=='host';pg.press('esc');time.sleep(.3)
legacy=settle(a,tool(a,'read_file',request_id='legacy',path='fixture.txt'))
assert legacy['call']['stdout']=='first\r\nsecond\r\nlast'
start=time.monotonic()
result=settle(a,tool(a,'read_file',request_id='range',path='large.txt',start_line=11000,end_line=11004))
page=json.loads(result['call']['stdout'])[0]
assert page['start_line']==11000 and page['end_line']==11004 and page['total_lines']==12000
assert page['text'].encode()==large.splitlines(keepends=True)[10999:11004][0]*5
assert not page['truncated']
assert a.tool('read_file',request_id='range',path='large.txt',start_line=11001,end_line=11004).get('isError')
assert settle(a,tool(a,'read_file',request_id='range',path='large.txt',start_line=11000,end_line=11004))['message_id']==result['message_id']
assert b.tool('get_local_tool_result',message_id=result['message_id']).get('isError')
assert a.tool('read_file',request_id='ambiguous',path='fixture.txt',files=[{'path':'fixture.txt'}]).get('isError')
assert a.tool('read_file',request_id='outside',files=[{'path':'../outside'}]).get('isError')
print('PASS: unchanged legacy response, far range in file above 64 KiB, replay/collision, access isolation and schema rejection',flush=True)
files=[{'path':'large.txt'},{'path':'fixture.txt','start_line':2,'end_line':2},{'path':'missing'},{'path':'link.txt'},{'path':'binary.dat'},{'path':'empty.txt'}]
result=settle(a,tool(a,'read_file',request_id='batch',files=files))
raw=result['call']['stdout'];page=json.loads(raw);assert len(raw.encode())<=65536
assert page[0]['truncated'] and page[1]['text']=='second\r\n'
assert [x['status'] for x in page]==['ok','ok','error','error','error','ok']
assert page[-1]['total_lines']==0
recovered=page[0]['text'].encode();next_line=page[0]['next_start_line'];calls=1
while next_line is not None:
    r=settle(a,tool(a,'read_file',request_id=f'page-{calls}',path='large.txt',start_line=next_line))
    raw=r['call']['stdout'];p=json.loads(raw)[0];assert len(raw.encode())<=65536
    assert p['start_line']==next_line and p['status']=='ok'
    recovered+=p['text'].encode();new=p['next_start_line'];assert new is None or new>next_line
    next_line=new;calls+=1
assert recovered==large
print(f'PASS: six ordered entries, partial errors, exact {len(recovered)} bytes reconstructed in {calls} bounded read calls',flush=True)
# User steering does not disable typed research; a new write remains fenced.
click(650,860);pg.write('Please keep inspecting.',interval=.005);pg.press('enter');time.sleep(.25)
result=settle(a,tool(a,'read_file',request_id='steered-read',files=[{'path':'fixture.txt','start_line':1}]))
assert json.loads(result['call']['stdout'])[0]['text']=='first\r\nsecond\r\nlast'
assert tool(a,'inbox_status')['pending']
blocked=a.tool('request_terminal',request_id='blocked',command='printf no')['structuredContent'];assert blocked['code']=='STEERING_REQUIRED' and blocked['executed'] is False and blocked['side_effects']=='none'
assert a.tool('request_local_tool',request_id='bypass',operation={'kind':'read_files','files':[{'path':'fixture.txt'}]}).get('isError')
snap('read-files.png')
print('PASS: pending steering permits typed read, blocks new mutation, no alternate generic typed route',flush=True)
