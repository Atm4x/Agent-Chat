"""MCP admission and native snapshots for workspace widgets; all values illustrative."""
import json, os, sys, time, sqlite3
from http_acceptance import Client

def block(n): return '```agent-ui\n'+json.dumps(n,ensure_ascii=False)+'\n```'
def tree():
    return {'type':'file_tree','spec':{'title':'Workspace changes','root':'/tmp/ac16-project','entries':[{'path':'src/main.rs','status':'modified','detail':'Entry point'},{'path':'src/workspace/model.rs','status':'added','detail':'Headless model'},{'path':'src/workspace/view.rs','status':'added'},{'path':'tests/workspace.rs','status':'modified'},{'path':'README.md','status':'modified'},{'path':'src/obsolete.rs','status':'deleted'}]}}
def diff():
    return {'type':'diff','spec':{'title':'Review changes','root':'/tmp/ac16-project','files':[{'path':'src/workspace/model.rs','patch':'@@ -12,4 +12,5 @@ fn score\n pub fn score(n: u64) -> u64 {\n-    n + 1\n+    let value = n.saturating_add(1);\n+    value\n }\n \n'},{'path':'tests/workspace.rs','patch':'@@ -5,2 +5,3 @@\n fn check() {\n+    assert_eq!(score(u64::MAX), u64::MAX);\n }\n'}]}}
def benchmark():
    return {'type':'document','state':{'latency':8},'children':[{'type':'benchmark','spec':{'title':'AB comparison · demo data','baseline_label':'Baseline','candidate_label':'Candidate','rows':[{'label':'P95 latency','baseline':10,'candidate':{'var':'latency'},'unit':'ms','better':'lower'},{'label':'Throughput','baseline':100,'candidate':125,'unit':'k ops/s','better':'higher'},{'label':'Peak memory','baseline':64,'candidate':72,'unit':'MiB','better':'lower'},{'label':'Failures','baseline':0,'candidate':0,'better':'lower'}]}},{'type':'slider','label':'Candidate latency (what-if)','var':'latency','min':4,'max':16,'step':1}]}
def count():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db: return db.execute('select count(*) from messages').fetchone()[0]
def check(a):
    n=count()
    for node in [tree(),diff(),benchmark()]:
        r=a.tool('validate_message',text=block(node))['structuredContent'];assert r['valid'],r
    bad=[]
    t=tree();t['spec']['entries'][0]['path']='../escape';bad.append(t)
    t=tree();t['spec']['entries'].append({'path':'src'});bad.append(t)
    t=diff();t['spec']['files'][0]['patch']=t['spec']['files'][0]['patch'].replace('-12,4','-12,9');bad.append(t)
    t=diff();t['spec']['files'].append(t['spec']['files'][0]);bad.append(t)
    t=benchmark();t['children'][0]['spec']['rows'][0]['baseline']={'var':'missing'};bad.append(t)
    t=benchmark();t['children'][0]['spec']['rows'][0]['baseline']=-1;bad.append(t)
    for i,node in enumerate(bad):
        v=a.tool('validate_message',text=block(node))['structuredContent'];assert not v['valid'],v
        assert a.tool('send_message',text=block(node),request_id=f'invalid-{i}').get('isError')
    assert count()==n
    print('PASS: three workspace fixtures admitted, six malformed rejected, no invalid history rows',flush=True)
def main():
    a=Client();a.connect('workspace-v16-'+__import__('uuid').uuid4().hex[:8],'Workspace agent');check(a)
    if len(sys.argv)>1 and sys.argv[1]=='server':return
    from live_v9 import wait_window,snap,tool
    wait_window();time.sleep(.4)
    for name,title,fn in [('tree','Project files',tree),('diff','Code review',diff),('benchmark','Benchmark report',benchmark)]:
        tool(a,'send_message',text='## '+title+'\n\n'+block(fn())+'\n\n*Illustrative fixture.*',request_id=name);time.sleep(1.2);snap(name+'.png')
    print('PASS: three unsolicited workspace messages rendered',flush=True)
if __name__=='__main__':main()
