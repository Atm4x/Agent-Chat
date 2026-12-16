"""Disposable MCP/Rune native review fixture. Set AGENT_CHAT_URL, DISPLAY and AGENT_CHAT_EVIDENCE."""
import os, subprocess, tempfile, time
from pathlib import Path
from http_acceptance import Client
from review_v20 import ok

def main():
    with tempfile.TemporaryDirectory(prefix='ac36-review-') as d:
        root=Path(d)
        def git(*args):
            return subprocess.check_output(['git','-C',d,*args],stderr=subprocess.STDOUT).decode()
        git('init','-q')
        base='pub fn score(n: u64) -> u64 {\n    n + 1\n}\n' + '\n'.join(f'// context {i}' for i in range(20)) + '\npub fn limit() -> u64 { 10 }\n'
        (root/'a_score.rs').write_text(base)
        git('add','.');git('-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','Baseline')
        (root/'a_score.rs').write_text(base.replace('    n + 1','    let value = n.saturating_add(1);\n    value').replace('{ 10 }','{ 42 }'))
        (root/'z_large.rs').write_text(''.join(f'let fixture_{i:05} = {i};\n' for i in range(1,30001)))
        git('add','.');patch=git('diff','--cached','--no-color','--no-ext-diff')
        a=Client();a.connect('review-v36','Native Diff Review')
        result=ok(a,'prepare_diff_review',title='Review real Git changes',patch=patch,notes=[{'path':'a_score.rs','side':'new','line':2,'text':'Saturating addition avoids overflow.'},{'path':'z_large.rs','side':'new','line':30000,'text':'Last line of the immutable 30,000-line fixture.'}])
        assert result['storage']=='snapshot';assert result['files'][1]['additions']==30000
        (root/'a_score.rs').unlink();(root/'z_large.rs').unlink()
        assert ok(a,'validate_message',text=result['text'])['valid']
        ok(a,'send_message',text='## Native code review\n\n'+result['text'],request_id='review-v36')
        print(f'PASS: {len(patch.encode())} bytes; 30,000 added lines, immutable snapshot after source deletion')
        if os.environ.get('DISPLAY'):
            from live_v9 import D,wait_window,snap
            w=wait_window();w.configure(x=0,y=0,width=1400,height=900);w.map();D.sync();time.sleep(1.0);snap('collapsed.png')
if __name__=='__main__':main()
