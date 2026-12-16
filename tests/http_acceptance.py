import json, os, time, urllib.request, uuid
BASE=os.environ.get('AGENT_CHAT_URL','http://127.0.0.1:18765/mcp')
class Client:
 def __init__(self):
  self.session=None; self.seq=0; self.protocol='2025-11-25'
  r=self.rpc('initialize',{'protocolVersion':self.protocol,'capabilities':{},'clientInfo':{'name':'Agent Chat acceptance','version':'1.0'}})
  self.protocol=r['protocolVersion']; self.rpc('notifications/initialized',{},notification=True)
 def rpc(self,method,params,notification=False):
  self.seq+=1; data={'jsonrpc':'2.0','method':method,'params':params}
  if not notification:data['id']=self.seq
  h={'Content-Type':'application/json','Accept':'application/json, text/event-stream','MCP-Protocol-Version':self.protocol}
  if self.session:h['Mcp-Session-Id']=self.session
  with urllib.request.urlopen(urllib.request.Request(BASE,json.dumps(data).encode(),h),timeout=135) as r:
   self.session=r.headers.get('Mcp-Session-Id') or self.session
   if notification:return None
   if 'text/event-stream' in r.headers.get('Content-Type',''):
    for line in r:
     if line.startswith(b'data: ') and line[6:].strip():
      obj=json.loads(line[6:]);
      if obj.get('id')==self.seq:break
    else:raise RuntimeError('No matching SSE result')
   else:obj=json.load(r)
   if 'error' in obj:raise RuntimeError(obj['error'])
   return obj['result']
 def call(self,tool_name,**args):
  return self.rpc('tools/call',{'name':tool_name,'arguments':args})
 def connect(self,id,name,resume=None):
  a={'agent_id':id,'name':name}
  if resume:a['resume_token']=resume
  self.credentials=self.call('connect_agent',**a)['structuredContent'];return self.credentials
 def tool(self,name,**args):
  return self.call(name,agent_id=self.credentials['agent_id'],session_token=self.credentials['session_token'],**args)
 def send(self,text):return self.tool('send_message',text=text,request_id=str(uuid.uuid4()))['structuredContent']
if __name__=='__main__':
 a=Client(); b=Client(); names={x['name'] for x in a.rpc('tools/list',{})['tools']};assert {"connect_agent","pull_messages","wait_message","send_message","ack_message","message_status","agent_status","disconnect_agent","read_chat_skill"}.issubset(names); print('PASS initialize and tools/list',sorted(names))
 assert 'skill' in a.call('read_chat_skill')['structuredContent']; print('PASS skill')
 a.connect('cfmd-demo','CFMD · Research'); b.connect('neuromita-demo','NeuroMita · UI'); print('PASS connect two agents')
 a.send('Connection established. This is a real MCP HTTP acceptance client, not a live Dots subagent.')
 a.send('## Research checkpoint\nThe chat transport is **working**. The following numbers are illustrative UI data, not measured CFMD results.\n\n```agent-ui\n{"type":"metrics","items":[{"label":"Checks","value":"42 / 42"},{"label":"Latency","value":"1.8 ms"},{"label":"Stage","value":"R&D"}]}\n```\n\n```agent-ui\n{"type":"bars","title":"Illustrative latency (ms)","items":[{"label":"Baseline","value":12.4},{"label":"Candidate","value":4.2}]}\n```\n\nNext: waiting for your message.')
 b.send('## UI integration\nThe Rune desktop client has connected successfully.\n\n| Component | State |\n|---|---|\n| MCP transport | Ready |\n| SQLite | Ready |\n| Markdown | Ready |\n\n```rust\nlet reply = pull_messages(after_id);\n```\n\nFormula source: $E = mc^2$.')
 assert a.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
 assert b.call('pull_messages',agent_id='cfmd-demo',session_token=b.credentials['session_token'],after_id=0)['isError']; print('PASS agent isolation')
 key='dedup-test';m=a.tool('send_message',text='Ready for a new instruction.',request_id=key)['structuredContent'];assert a.tool('send_message',text='Ready for a new instruction.',request_id=key)['structuredContent']==m; print('PASS idempotent retry')
 print('Clients ready; waiting for UI to send a message',flush=True)
 result=a.tool('wait_message',after_id=0,timeout_ms=20000)['structuredContent']['message'];assert result and result['text']=='Check the chat round trip.';print('PASS user -> MCP wait_message',result['id'],flush=True)
 assert a.tool('ack_message',message_id=result['id'])['structuredContent']['read']
 assert a.tool('pull_messages',after_id=result['id'])['structuredContent']['message'] is None
 assert b.tool('pull_messages',after_id=0)['structuredContent']['message'] is None
 a.send('**Received your message via MCP.** The round trip is complete.');print('PASS MCP -> GUI response',flush=True)
 old=a.credentials.copy();assert a.tool('disconnect_agent')['structuredContent']['disconnected'];assert a.tool('pull_messages',after_id=0)['isError']; a.connect('cfmd-demo','CFMD · Research',old['resume_token']);assert a.credentials['session_token']!=old['session_token'];print('PASS disconnect/reconnect',flush=True)
 b.tool('disconnect_agent'); print('PASS all HTTP acceptance checks',flush=True)
