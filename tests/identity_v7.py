"""Real MCP transport acceptance; no simulated platform authenticator in production."""
import concurrent.futures
import secrets
from http_acceptance import Client
from presence_v4 import same_agent
from verify_external_identity import b64

def content(result):
    assert not result.get('isError'), result
    return result['structuredContent']

if __name__ == '__main__':
    a=Client();a.connect('v7-agent','External verifier relay');b=Client();b.connect('v7-other','Other agent');watch=same_agent(a)
    names={x['name'] for x in a.rpc('tools/list',{})['tools']}
    assert {'request_owner_registration','request_owner_message_confirmation','wait_owner_identity','get_owner_identity_status'} <= names
    challenge=b64(secrets.token_bytes(32));args={'audience':'controller-test','verifier_challenge':challenge}
    assert a.tool('request_owner_registration',**args,approved=True)['isError']
    r=content(a.tool('request_owner_registration',**args));rid=r['request']['request_id'];assert r['status']=='pending' and r['evidence'] is None
    assert content(a.tool('request_owner_registration',**args))['request']['request_id']==rid
    assert b.tool('request_owner_registration',**args)['isError']
    assert b.tool('get_owner_identity_status',request_id=rid)['isError']
    assert a.tool('request_owner_message_confirmation',**args,message_id=1)['isError']
    a.send('This text is not a trusted registration decision.')
    assert content(a.tool('wait_owner_identity',request_id=rid,timeout_ms=50))['status']=='pending'
    with concurrent.futures.ThreadPoolExecutor() as pool:
        f=pool.submit(a.tool,'wait_owner_identity',request_id=rid,timeout_ms=120000)
        content(watch.tool('disconnect_agent'));assert f.result(timeout=3)['isError']
    a.connect('v7-agent','External verifier relay',a.credentials['resume_token']);assert a.tool('get_owner_identity_status',request_id=rid)['isError'];assert a.tool('request_owner_registration',**args)['isError']
    print('PASS MCP registration, fresh challenge, session isolation, waiting, reconnect invalidation, no fake proof')
