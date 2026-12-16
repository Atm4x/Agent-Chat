"""Disposable native/MCP cancellation acceptance. Requires enabled GUI project fixture.
Never run against a live database or user's project. Unix process group semantics only.
"""
import os, time
from pathlib import Path
from Xlib import X
from live_v9 import D, wait_window, snap, tool
from http_acceptance import Client
import pyautogui as pg

root = Path(os.environ['AC34_PROJECT_ROOT']).resolve()
w=wait_window();w.map();w.configure(width=1400,height=900);D.sync();w.set_input_focus(X.RevertToParent,X.CurrentTime);D.sync();time.sleep(.4)
origin=D.screen().root.translate_coords(w,0,0)
def click(x,y):
    pg.click(x+origin.x,y+origin.y);time.sleep(.25)
def until(predicate, seconds=5):
    deadline=time.monotonic()+seconds
    while time.monotonic()<deadline:
        value=predicate()
        if value:return value
        time.sleep(.025)
    raise AssertionError('condition did not become true')

a=Client();a.connect('cancel-fixture','A Process fixture');tool(a,'send_message',text='Running a disposable build and checking output.',request_id='seed')
b=Client();b.connect('foreign-fixture','B Other chat');time.sleep(.4);click(90,122)
click(1363,30);click(1122,85);snap('access-before.png');click(1338,129)
assert tool(a,'list_operation_permissions')['effective']['mode']=='host';pg.press('esc');time.sleep(.3)
assert tool(a,'get_terminal_environment')['running_cancellation']=='managed_process_group'
script="(printf 'child started\\n'; touch ready; sleep 6; touch forbidden) & wait"
r=tool(a,'request_terminal',request_id='child',command=script,wait_ms=0,timeout_seconds=30);mid=r['message_id']
until(lambda:(root/'ready').exists())
assert tool(a,'read_file',path='fixture.txt',request_id='read-during-process')['call']['stdout']=='fixture\n'
queued=tool(a,'request_terminal',request_id='queued',command='touch queued-forbidden',wait_ms=0);assert queued['call']['status']=='queued'
assert tool(a,'cancel_local_tool',message_id=queued['message_id'])['call']['status']=='cancelled'
assert b.tool('cancel_local_tool',message_id=mid).get('isError')
# Cancel is a control-plane operation even when user steering is pending.
click(650,860);pg.write('Stop the previous test.',interval=.005);pg.press('enter');time.sleep(.2)
assert tool(a,'inbox_status')['pending']
req=tool(a,'cancel_local_tool',message_id=mid);assert req['call']['cancel_requested']
done=until(lambda:(c if (c:=tool(a,'get_local_tool_result',message_id=mid)['call'])['status']!='running' else None))
assert done['status']=='cancelled',done
assert 'child started' in done['stdout'];assert done['output']['stdout']['complete']
assert tool(a,'read_local_tool_output',message_id=mid,stream='stdout',limit=4096)['data']=='child started\n'
assert tool(a,'cancel_local_tool',message_id=mid)['call']==done
assert tool(a,'request_terminal',request_id='child',command=script,wait_ms=0,timeout_seconds=30)['message_id']==mid
p=tool(a,'read_inbox');tool(a,'ack_inbox',through_revision=p['inbox_revision'])
assert tool(a,'request_terminal',request_id='fresh',command='printf settled',wait_ms=2000)['call']['stdout']=='settled'
print('PASS: real MCP process group cancellation, raw output, queued cancel, foreign-session rejection, steering, idempotency, capacity release',flush=True)
time.sleep(6.1);assert not (root/'forbidden').exists();assert not (root/'queued-forbidden').exists()
snap('cancelled.png')
print('PASS: neither child nor queued mutation produced delayed side effects',flush=True)
