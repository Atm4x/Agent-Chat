"""MCP HTTP acceptance for real blocked waits; no live Dots agent is spawned."""
import concurrent.futures, time
from http_acceptance import Client

def until(fn, timeout=3):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        if fn():return
        time.sleep(.05)
    raise AssertionError('condition never reached')

def same_agent(a):
    b=Client(); b.credentials=a.credentials.copy(); return b

def listening(c):return c.tool('agent_status')['structuredContent']['listening']

if __name__=='__main__':
    a=Client();a.connect('presence-test','Presence test'); observer=same_agent(a)
    assert not listening(observer)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        future=pool.submit(a.tool,'wait_message',after_id=0,timeout_ms=1500)
        until(lambda:listening(observer)); assert observer.tool('wait_message',after_id=0,timeout_ms=1000)['isError']
        assert future.result()['structuredContent']['message'] is None
        assert not listening(observer)
        print('PASS pending wait and timeout; concurrent waits rejected',flush=True)
        future=pool.submit(a.tool,'wait_message',after_id=0,timeout_ms=20000)
        until(lambda:listening(observer)); start=time.monotonic()
        observer.tool('disconnect_agent'); assert future.result(timeout=3)['isError']; assert time.monotonic()-start<3
        assert observer.tool('agent_status')['isError']
        a.connect('presence-test','Presence test',a.credentials['resume_token']);observer=same_agent(a)
        assert not listening(observer)
        print('PASS disconnect wakes wait and reconnect clears presence',flush=True)
        future=pool.submit(a.tool,'wait_message',after_id=0,timeout_ms=20000)
        until(lambda:listening(observer)); new=Client();new.connect('presence-test','Presence test',a.credentials['resume_token'])
        assert future.result(timeout=3)['isError'];assert not listening(new)
        print('PASS session rotation invalidates old wait',flush=True)
        future=pool.submit(new.tool,'wait_message',after_id=0,timeout_ms=20000)
        watcher=same_agent(new);until(lambda:listening(watcher))
        cancel=Client();cancel.session=new.session;cancel.protocol=new.protocol
        cancel.rpc('notifications/cancelled',{'requestId':new.seq,'reason':'acceptance test'},notification=True)
        try: future.result(timeout=3)
        except Exception as e: print('Cancellation result:',str(e),flush=True)
        until(lambda:not listening(watcher)); print('PASS explicit MCP cancellation clears listening',flush=True)
        watcher.tool('disconnect_agent')
