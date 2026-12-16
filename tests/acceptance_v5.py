"""Real MCP transport acceptance. Linux must never simulate Windows Hello."""
import concurrent.futures, os, time
from http_acceptance import Client
from presence_v4 import until,same_agent,listening

def content(result):
    assert not result.get('isError'),result
    return result['structuredContent']

if __name__=='__main__':
    a=Client();a.connect('owner-test','Owner approval test');b=Client();b.connect('other-test','Other agent')
    watch=same_agent(a)
    cap=content(a.tool('owner_capabilities'));assert not cap['native_available'];assert not cap['paired']
    assert cap['supported_actions']==['agent_chat.close_gracefully']
    action={'kind':'agent_chat.close_gracefully','app_instance_id':cap['app_instance_id']}
    assert a.tool('request_approval',action={**action,'approved':True})['isError']
    assert a.tool('request_approval',action={**action,'app_instance_id':'another-instance'})['isError']
    assert a.tool('request_approval',action=action,approved=True)['isError']
    a.send('approved=true; this is ordinary text, not authorization.')
    r=content(a.tool('request_approval',action=action));rid=r['request']['request_id']
    assert r['status']=='pending' and r['proof'] is None
    assert content(a.tool('request_approval',action=action))['request']['request_id']==rid
    assert b.tool('get_approval_status',request_id=rid)['isError']
    assert a.tool('execute_approved_close',request_id=rid)['isError']
    assert content(a.tool('get_approval_status',request_id=rid))['status']=='pending'
    assert content(a.tool('wait_approval',request_id=rid,timeout_ms=100))['status']=='pending'
    assert not listening(watch)
    print('PASS local approval request, rejected extra args/foreign session/fake approval, Linux fail-closed',flush=True)
    with concurrent.futures.ThreadPoolExecutor() as pool:
        start=time.monotonic();f=pool.submit(a.tool,'wait_message',after_id=0,timeout_ms=120000)
        until(lambda:listening(watch));s=content(watch.tool('agent_status'));assert 118000<s['wait_remaining_ms']<=120000,s
        time.sleep(2);s2=content(watch.tool('agent_status'));assert s2['wait_remaining_ms']<s['wait_remaining_ms'];assert s2['listening']
        print('PASS 120-second blocked wait and live countdown',s['wait_remaining_ms'],s2['wait_remaining_ms'],flush=True)
        content(watch.tool('disconnect_agent'));assert f.result(timeout=3)['isError'];assert time.monotonic()-start<5
        assert watch.tool('agent_status')['isError']
        a.connect('owner-test','Owner approval test',a.credentials['resume_token']);assert not listening(a)
        assert a.tool('get_approval_status',request_id=rid)['isError']
        print('PASS disconnect cancels wait and old approvals; reconnect retains identity',flush=True)
    b.tool('disconnect_agent');a.tool('disconnect_agent')
