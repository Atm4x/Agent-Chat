"""Disposable frozen authoring comparison against a specified local executable."""
import json, os, socket, subprocess, sys, tempfile, time
from pathlib import Path
from transport_v74 import Utf8Client
import http_acceptance
from compounds_v54 import fence

ROOT=Path.cwd()
FIRST=ROOT/'evidence/v83/first-pass/review.jsx'
FIXED=ROOT/'tests/fixtures/v83_scope_cache/review.jsx'

def main():
    binary=Path(sys.argv[1]).resolve()
    port=18783
    baseline='--baseline' in sys.argv
    with tempfile.TemporaryDirectory(prefix='ac83-authoring-') as tmp:
        env=dict(os.environ,AGENT_CHAT_DB=str(Path(tmp)/'chat.sqlite'),AGENT_CHAT_PORT=str(port))
        http_acceptance.BASE=f'http://127.0.0.1:{port}/mcp'
        with open(Path(tmp)/'app.log','w+') as log:
            app=subprocess.Popen([str(binary),'--server-only'],cwd=tmp,env=env,stdout=log,stderr=log)
            try:
                for _ in range(100):
                    if app.poll() is not None:raise RuntimeError('server exited')
                    try:
                        with socket.create_connection(('127.0.0.1',port),timeout=.2):break
                    except OSError:time.sleep(.1)
                else:raise RuntimeError('server did not start')
                c=Utf8Client();c.connect('authoring-v83','Authoring audit')
                for name,p,expected in [('first-pass',FIRST,False),('baseline-compatible',ROOT/'evidence/v83/baseline-compatible.jsx',True),('setter-only-correction',FIXED,not baseline)]:
                    result=c.tool('validate_message',text=fence(p.read_text()))['structuredContent']
                    print(name,json.dumps(result,ensure_ascii=False),flush=True)
                    assert result['valid'] is expected,result
            finally:
                app.terminate()
                try:app.wait(5)
                except subprocess.TimeoutExpired:app.kill();app.wait()

if __name__=='__main__':main()
