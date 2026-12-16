"""MCP admission and native code stacks, links and composer regression."""
import json, os, sqlite3, sys, time
from pathlib import Path
from http_acceptance import Client

VALID='```agent-ui\n'+json.dumps({'type':'document','state':{'n':2},'children':[{'type':'value','label':'Test count','value':{'op':'mul','args':[{'var':'n'},5]}},{'type':'slider','var':'n','label':'Multiplier','min':1,'max':5}]})+'\n```'
INVALID='Report\n\n```agent-ui\n{"type":"value","label":"Latency","value":{"var":"unknown"}}\n```'
FIXTURE='''## Implementation ready
Three source files are grouped below. Click a file to inspect it or copy it directly.

[Open documentation](https://example.com/agent-chat) · `/tmp/ac14-project/src/main.rs`

Source path: /tmp/ac14-project/src/main.rs

```rust file="src/main.rs"
mod report;

fn main() {
    println!("{}", report::score(21));
}
```

```rust file="src/report.rs"
pub fn score(n: u32) -> u32 {
    n * 2
}
```

```toml file="Cargo.toml"
[package]
name = "research-demo"
version = "0.1.0"
edition = "2024"
```

The report below is an illustrative reactive component, not a measured benchmark.

'''+VALID

def count():
    with sqlite3.connect(os.environ['AGENT_CHAT_DB']) as db:
        return db.execute('select count(*) from messages').fetchone()[0]

def check(a):
    names={x['name'] for x in a.rpc('tools/list',{})['tools']}
    assert 'validate_message' in names
    n=count()
    v=a.tool('validate_message',text=INVALID)['structuredContent'];assert not v['valid'] and v['diagnostics'][0]['line']==3 and 'unknown' in v['diagnostics'][0]['message'],v
    assert a.tool('validate_message',text=VALID)['structuredContent']['valid']
    assert count()==n
    r=a.tool('send_message',text=INVALID,request_id='invalid');assert r.get('isError'),r
    assert count()==n
    assert a.tool('send_message',text=INVALID,request_id='invalid',force='true').get('isError')
    assert count()==n
    assert a.tool('send_message',text=INVALID,request_id='invalid',force=True)['structuredContent']['validation']['valid']==False
    assert count()==n+1
    assert a.tool('send_message',text=VALID,request_id='correct')['structuredContent']['id']>0
    assert count()==n+2
    assert a.call('validate_message',agent_id='bad',session_token='bad',text=VALID).get('isError')
    print('PASS: authenticated dry run, semantic diagnostics with line, no persistence before valid/force, boolean force, valid send, session isolation',flush=True)

def main():
    if sys.argv[1]=='server':
        a=Client();a.connect('validation','Validation');check(a);return
    from live_v9 import wait_window,snap,tool
    from graphics_v10 import click,move
    wait_window();a=Client();a.connect('workspace-v14','Workspace agent');assert a.tool('validate_message',text=FIXTURE)['structuredContent']['valid']
    tool(a,'send_message',text=FIXTURE,request_id='workspace');time.sleep(1.2);snap('collapsed.png')
    b=Client();b.connect('validation-v14','Validation agent');check(b);time.sleep(.4);snap('after-validation.png')
    print('PASS: unsolicited native fixture and validation',flush=True)

if __name__=='__main__':main()
