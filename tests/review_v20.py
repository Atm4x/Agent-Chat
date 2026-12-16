"""MCP regression with a genuine Git patch from a disposable repository.
Optional GUI seeding; no changes to any user project. Public HTTP check is opt-in.
"""
import json, os, subprocess, sys, tempfile, uuid
from pathlib import Path
from http_acceptance import Client

def ok(a, name, **args):
    r=a.tool(name, **args)
    assert not r.get('isError'), r
    return r['structuredContent']

def git_patch(root):
    def git(*args):
        return subprocess.check_output(['git','-C',str(root),*args],stderr=subprocess.STDOUT).decode()
    git('init','-q')
    (root/'src').mkdir()
    (root/'src'/'score.rs').write_text('pub fn score(n: u64) -> u64 {\n    n + 1\n}\n')
    (root/'README.md').write_text('Score returns n + 1.\n')
    git('add','.')
    git('-c','user.name=Review fixture','-c','user.email=fixture@example.invalid','commit','-qm','Baseline')
    (root/'src'/'score.rs').write_text('pub fn score(n: u64) -> u64 {\n    let value = n.saturating_add(1);\n    value\n}\n')
    (root/'README.md').write_text('Score uses saturating addition.\n')
    return git('-c','core.quotePath=false','diff','--no-ext-diff','--no-color')

def block(node):
    return '```agent-ui\n'+json.dumps(node,ensure_ascii=False)+'\n```'

def main():
    a=Client();a.connect('review-v20-'+uuid.uuid4().hex[:8],'Review agent')
    with tempfile.TemporaryDirectory(prefix='ac20-review-') as d:
        patch=git_patch(Path(d))
        result=ok(a,'prepare_diff_review',title='Review real Git changes',patch=patch)
        assert result['validation']['valid']
        files=result['node']['spec']['files'];assert [f['path'] for f in files]==['README.md','src/score.rs'],files
        assert '-    n + 1' in files[1]['patch'] and '+    let value' in files[1]['patch']
        assert a.tool('prepare_diff_review',title='Bad',patch=patch+'[output truncated]').get('isError')
        assert a.tool('prepare_diff_review',title='Bad',patch=patch,github_url='https://github.com/a/b/pull/1').get('isError')
        assert a.tool('prepare_diff_review',title='Bad',github_url='https://example.com/a/b/pull/1').get('isError')
        assert a.tool('prepare_diff_review',title='Bad',patch=patch,unexpected=True).get('isError')
        assert a.tool('prepare_diff_review',title='Missing call',tool_message_id=999999).get('isError')
        files[1]['notes']=[{'side':'old','line':2,'text':'Overflow at u64::MAX.'},{'side':'new','line':2,'text':'Saturating addition avoids overflow.'}]
        text=block(result['node']);assert ok(a,'validate_message',text=text)['valid']
        files[1]['notes'][1]['line']=999
        bad=block(result['node']);assert not ok(a,'validate_message',text=bad)['valid']
        assert a.tool('send_message',text=bad,request_id='bad-note').get('isError')
        files[1]['notes'][1]['line']=2
        if 'gui' in sys.argv:
            # Select first chat before sending so incoming records remain visible.
            from live_v9 import wait_window,snap
            import time
            wait_window()
            ok(a,'send_message',text='## Code review\n\nReal patch from a disposable Git repository. Annotations are demo review comments.\n\n'+block(result['node']),request_id='review')
            time.sleep(1);snap('review-collapsed.png')
            # Keep code in a separate chat to avoid scrolling across expanded hunks.
            ok(a,'send_message',text='## Numbered code\n\n```rust file=src/score.rs\npub fn score(n: u64) -> u64 {\n    let value = n.saturating_add(1);\n    value\n}\n```\n\n```python file=tests/check.py\n# Unicode: проверка\nassert score(42) == 43\n```',request_id='numbered')
            time.sleep(1);snap('numbered-collapsed.png')
        b=Client();b.connect('review-v20-other-'+uuid.uuid4().hex[:8],'Other agent')
        assert b.call('prepare_diff_review',agent_id=a.credentials['agent_id'],session_token=b.credentials['session_token'],title='Bad',patch=patch).get('isError')
        print('PASS: real Git patch, exact two files, admission, line notes, source exclusivity, isolation, bad URLs, malformed/truncated input',flush=True)
    if 'github' in sys.argv:
        # This is deliberately separate from offline validation; network may be unavailable.
        url=os.environ['AC20_GITHUB_PR']
        r=a.tool('prepare_diff_review',title='Public PR access check',github_url=url)
        if r.get('isError'):
            print('GitHub check did not succeed:',r.get('content'),flush=True)
        else:
            assert r['structuredContent']['validation']['valid'];print('PASS: public GitHub PR import',flush=True)
if __name__=='__main__':main()
