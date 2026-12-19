"""Exercise Windows stdio broker against isolated managed Worker fixture."""
import hashlib
import json
import os
import secrets
import subprocess
import sys
from pathlib import Path

sys.path.insert(0,str(Path(__file__).resolve().parents[1]/"tools"))
from agent_chat_worker import LocalMcp, connect_runtime, poll_worker_inbox

children=[]
def start(argv, env=None):
    child=subprocess.Popen(argv,stdin=subprocess.PIPE,stdout=subprocess.PIPE,
                           stderr=subprocess.DEVNULL,env=env)
    children.append(child)
    return child

def marker(child, prefix):
    for line in child.stdout:
        if line.startswith(prefix):
            return json.loads(line[len(prefix):])
    raise AssertionError("Fixture route metadata missing")

def send(child, obj):
    child.stdin.write(json.dumps(obj).encode()+b"\n")
    child.stdin.flush()

def run(fixture, verifier):
    f=start([fixture,"mcp::managed::lifecycle_http_tests::private_local_worker_cli_fixture",
             "--exact","--ignored","--nocapture"],dict(os.environ,
            AGENT_CHAT_PRIVATE_CLI_FIXTURE="1",AGENT_CHAT_FIXTURE_HOST_VERIFIER="1"))
    pin=marker(f,b"PRIVATE_CLI_TRUSTED_PIN ")["public_fingerprint"]
    boot=marker(f,b"PRIVATE_CLI_ROUTE ")
    m=LocalMcp(boot["url"]);m.initialize()
    _,auth,aid=connect_runtime(m.call,boot["run_id"],boot["invitation"])
    aid,page=poll_worker_inbox(m.call,auth,aid,wait_ms=5000)
    message=page["messages"][0]["id"]
    pipe,key=secrets.token_hex(24),secrets.token_hex(32)
    cmd=[sys.executable,"-B","tools/agent_chat_verifier_stdio.py"]
    b=start(cmd+["--broker"])
    send(b,dict(pipe=pipe,ipc_key=key,url=boot["url"],**auth,assignment_id=aid,
                verifier_path=verifier,verifier_sha256=hashlib.sha256(Path(verifier).read_bytes()).hexdigest(),
                owner_pin=pin))
    assert b.stdout.readline().strip()==b"ready","Broker startup failed"
    s=start(cmd,dict(os.environ,AC_VERIFIER_PIPE=pipe,AC_VERIFIER_KEY=key))
    def rpc(i,method,params):
        send(s,dict(jsonrpc="2.0",id=i,method=method,params=params))
        return json.loads(s.stdout.readline())["result"]
    assert len(rpc(1,"tools/list",{})["tools"])==1
    for i,(id_,expected) in enumerate(((message+1,False),(message,True),(message,False)),2):
        result=rpc(i,"tools/call",dict(name="verify_agent_chat_owner",
                   arguments=dict(message_id=id_)))["structuredContent"]
        assert result.get("reason")!="broker_unavailable","Named pipe unavailable"
        assert result["origin_verified"] is expected
    print("Stdio + authenticated pipe + Agent Chat HTTP: wrong ID and replay rejected; valid accepted.")

if __name__=="__main__":
    try:
        run(*sys.argv[1:])
    finally:
        for p in reversed(children):
            if p.poll() is None:
                p.terminate()
            p.wait(timeout=5)
