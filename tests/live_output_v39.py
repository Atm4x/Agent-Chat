"""Disposable Linux/X11/MCP acceptance for v0.39 live byte output.
Requires a fresh GUI, a disposable fixture project, and the sh backend.
Never run on a live conversation database or user workspace.
"""
import base64, hashlib, os, time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from Xlib import X
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client
import pyautogui as pg

root = Path(os.environ['AC39_PROJECT_ROOT']).resolve()
assert (root/'fixture.txt').read_text() == 'disposable v39\n'
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.4)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.25)
def until(predicate, seconds=5):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        v=predicate()
        if v:return v
        time.sleep(.025)
    raise AssertionError('condition did not become true')
def raw(p):
    return p['data'].encode('utf-8') if p['encoding']=='utf8' else base64.b64decode(p['data'])

a=Client();a.connect('output-fixture','A Live output');tool(a,'send_message',text='Live output from a disposable command.',request_id='seed')
b=Client();b.connect('foreign-fixture','B Other chat');time.sleep(.5);click(90,122)
assert tool(a,'list_operation_permissions')['effective']['mode']=='disabled'
click(1363,30);click(1122,85);click(1338,129)
assert tool(a,'list_operation_permissions')['effective']['mode']=='host';snap('access-enabled.png');pg.press('esc');time.sleep(.3)
# The fixture controls progress using local marker files; no reliance on a sleep
# of an exact duration to keep the operation running while reading its output.
command=r"head -c 100000 /dev/zero | tr '\000' x; printf '\377A' >&2; touch ready; while [ ! -f release ]; do sleep 0.05; done; printf 'tail'; while [ ! -f finish ]; do sleep 0.05; done; printf 'end\n'"
started=tool(a,'request_terminal',request_id='live',command=command,wait_ms=0,timeout_seconds=30)
mid=started['message_id'];until(lambda:(root/'ready').exists())
assert tool(a,'get_local_tool_result',message_id=mid)['call']['status']=='running'
assert b.tool('read_local_tool_output',message_id=mid,stream='stdout').get('isError')
assert a.tool('read_local_tool_output',message_id=mid,stream='stdout',offset=100001).get('isError')
recovered=bytearray();pages=0
while len(recovered)<100000:
    p=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered),limit=32768,wait_ms=2000)
    assert p['live'] and not p['finished'];assert p['capture']['sha256'] is None
    recovered.extend(raw(p));pages+=1
    assert p['next_offset']==len(recovered) and pages<=10
assert recovered==b'x'*100000
p=tool(a,'read_local_tool_output',message_id=mid,stream='stderr',limit=10,wait_ms=1000)
assert raw(p)==b'\xffA' and p['encoding']=='base64'
p=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered),wait_ms=250)
assert p['timed_out'] and not p['finished'] and not p['has_more'] and not raw(p)
assert tool(a,'read_file',path='fixture.txt',request_id='read-during')['call']['stdout']=='disposable v39\n'
print(f'PASS: {len(recovered)} live stdout bytes in {pages} pages before process settlement, binary stderr, timeout, isolation and concurrent typed read',flush=True)

# A distinct transport with the same authenticated conversation exercises the
# outstanding RPC while the main client and the owner continue independently.
reader=Client();reader.credentials=a.credentials.copy()
with ThreadPoolExecutor(max_workers=1) as pool:
    start=time.monotonic()
    future=pool.submit(tool,reader,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered),wait_ms=8000)
    time.sleep(.4);click(650,860);pg.write('Keep collecting the output.',interval=.005);pg.press('enter')
    p=future.result(timeout=5)
    assert p['steering']['pending'] and not p['finished'] and not raw(p)
    assert time.monotonic()-start<5
    assert tool(a,'get_local_tool_result',message_id=mid)['call']['status']=='running'
    inbox=tool(a,'read_inbox');tool(a,'ack_inbox',through_revision=inbox['inbox_revision'])
    future=pool.submit(tool,reader,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered),wait_ms=8000)
    time.sleep(.3);start=time.monotonic();(root/'release').write_text('release')
    p=future.result(timeout=5);elapsed=(time.monotonic()-start)*1000
    assert raw(p)==b'tail' and p['live'] and not p['timed_out']
    recovered.extend(raw(p));assert p['next_offset']==len(recovered)
print(f'PASS: owner steering wakes empty output wait without cancelling command; next bytes wake wait in {elapsed:.1f} ms',flush=True)
(root/'finish').write_text('finish')
final=tool(a,'wait_local_tool_result',message_id=mid,timeout_ms=5000)['call'];assert final['status']=='succeeded'
p=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered),wait_ms=3000);assert p['finished'] and not p['live'] and p['capture']['complete'];recovered.extend(raw(p))
assert recovered==b'x'*100000+b'tailend\n'
assert p['capture']['sha256']==hashlib.sha256(recovered).hexdigest()
assert p['next_offset']==len(recovered) and not p['has_more']
assert tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=len(recovered))['data']==''
resume=a.credentials['resume_token'];a.connect('output-fixture','A Live output',resume)
p=tool(a,'read_local_tool_output',message_id=mid,stream='stdout',offset=100000,limit=32);assert raw(p)==b'tailend\n'
assert reader.tool('read_local_tool_output',message_id=mid,stream='stdout').get('isError')
snap('settled.png')
print('PASS: exact live-to-settled cursor, SHA-256, authenticated resume and old-session rejection',flush=True)

# Remaining v0.30 acceptance: explicit owner opt-in for parallel shell;
# capacity, automatic release, and stale queued mutations in real execution.
click(1363,30);click(1122,85);click(1350,190)
assert tool(a,'list_operation_permissions')['effective']['mode']=='host_parallel'
snap('parallel-access.png');pg.press('esc');time.sleep(.25)
def launch(i):
    script=f"printf 'worker {i}'; touch parallel-{i}; while [ ! -f release-{i} ]; do sleep 0.05; done"
    return tool(a,'request_terminal',request_id=f'parallel-{i}',command=script,wait_ms=0,timeout_seconds=30)['message_id']
ids=[launch(i) for i in range(4)]
until(lambda:all((root/f'parallel-{i}').exists() for i in range(4)))
assert all(tool(a,'get_local_tool_result',message_id=m)['call']['status']=='running' for m in ids)
fifth=launch(4);assert tool(a,'get_local_tool_result',message_id=fifth)['call']['status']=='queued'
p=tool(a,'read_local_tool_output',message_id=fifth,stream='stdout',wait_ms=250)
assert p['status']=='queued' and p['capture']['limitation']=='capture_not_started' and p['timed_out'] and not (root/'parallel-4').exists()
assert tool(a,'read_file',path='fixture.txt',request_id='read-four-running')['call']['stdout']=='disposable v39\n'
(root/'release-0').touch();until(lambda:(root/'parallel-4').exists())
assert tool(a,'get_local_tool_result',message_id=ids[0])['call']['status']=='succeeded'
ids=ids[1:]+[fifth]
assert all(tool(a,'get_local_tool_result',message_id=m)['call']['status']=='running' for m in ids)
sixth=launch(5);assert tool(a,'get_local_tool_result',message_id=sixth)['call']['status']=='queued'
click(650,860);pg.write('Do not start the queued command.',interval=.005);pg.press('enter')
until(lambda:tool(a,'inbox_status')['pending'])
assert tool(a,'get_local_tool_result',message_id=sixth)['call']['status']=='expired'
assert all(tool(a,'get_local_tool_result',message_id=m)['call']['status']=='running' for m in ids)
inbox=tool(a,'read_inbox');tool(a,'ack_inbox',through_revision=inbox['inbox_revision'])
for i in range(1,5):(root/f'release-{i}').touch()
for m in ids:assert tool(a,'wait_local_tool_result',message_id=m,timeout_ms=5000)['call']['status']=='succeeded'
assert not (root/'parallel-5').exists()
assert tool(a,'get_local_tool_result',message_id=sixth)['call']['status']=='expired'
print('PASS: four real shell workers overlap under explicit owner policy, fifth queues and starts on settlement, typed read remains available, steering expires sixth without killing running workers',flush=True)
