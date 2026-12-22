import json, os, urllib.request
BASE=os.environ.get('AGENT_CHAT_URL','http://127.0.0.1:18765/mcp')
class Client:
 def __init__(self, *, fixture_session=None, fixture_protocol='2025-11-25'):
  self.session=fixture_session; self.seq=0; self.protocol=fixture_protocol
  if fixture_session is not None:return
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
