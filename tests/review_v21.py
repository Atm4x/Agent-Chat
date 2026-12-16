"""Real Git metadata and text diff admission. All Git operations are on a disposable repo."""
import json, os, subprocess, sys, tempfile, time, uuid
from pathlib import Path
from http_acceptance import Client
from review_v20 import ok, block


def fixture(root):
    def git(*args):
        return subprocess.check_output(['git', '-C', str(root), *args], stderr=subprocess.STDOUT).decode()
    git('init', '-q')
    (root/'score.rs').write_text('pub fn score(n: u64) -> u64 {\n    n.saturating_add(1)\n}\n')
    (root/'old.txt').write_text('Unchanged content for rename.\n')
    (root/'image.bin').write_bytes(b'\x00before\xff')
    (root/'run.sh').write_text('#!/bin/sh\necho demo\n')
    git('add', '.')
    git('-c', 'user.name=Review fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'Baseline')
    (root/'score.rs').write_text('pub fn score(n: u64) -> u64 {\n    n.saturating_add(42)\n}\n')
    git('mv', 'old.txt', 'new.txt')
    (root/'image.bin').write_bytes(b'\x00after\xfe')
    (root/'empty.txt').touch()
    git('add', '.')
    git('update-index', '--chmod=+x', 'run.sh')
    return git('-c', 'core.quotePath=false', 'diff', '--cached', '--no-ext-diff', '--no-color', '-M')


def main():
    a=Client();a.connect('review-v21-'+uuid.uuid4().hex[:8],'Review agent')
    with tempfile.TemporaryDirectory(prefix='ac21-review-') as d:
        patch=fixture(Path(d))
        print(patch,flush=True)
        result=ok(a,'prepare_diff_review',title='Review real Git changes',patch=patch)
        files={f['path']:f for f in result['node']['spec']['files']}
        assert set(files)=={'score.rs','new.txt','image.bin','empty.txt','run.sh'},files
        assert files['new.txt']['metadata']['status']=='renamed' and files['new.txt']['old_path']=='old.txt'
        assert files['new.txt']['metadata']['similarity']==100 and not files['new.txt']['patch']
        assert files['image.bin']['metadata']['binary'] and not files['image.bin']['patch']
        assert files['empty.txt']['metadata']['status']=='added' and not files['empty.txt']['patch']
        assert files['run.sh']['metadata']['old_mode']=='100644' and files['run.sh']['metadata']['new_mode']=='100755'
        files['score.rs']['notes']=[{'side':'new','line':2,'text':'Example review note: changed the increment from 1 to 42.'}]
        text=block(result['node']);assert ok(a,'validate_message',text=text)['valid']
        files['image.bin']['notes']=[{'side':'new','line':1,'text':'Invalid line note'}]
        assert not ok(a,'validate_message',text=block(result['node']))['valid'];files['image.bin'].pop('notes')
        assert a.tool('prepare_diff_review',title='Invalid',patch=patch.replace('rename to new.txt','rename to other.txt')).get('isError')
        assert a.tool('prepare_diff_review',title='Invalid',patch=patch.replace('Binary files a/image.bin and b/image.bin differ','GIT binary patch\nliteral 4\nabc')).get('isError')
        ok(a,'send_message',text='## Mixed Git review\n\nFive real changes from a disposable repository.\n\n'+text,request_id='review-v21')
        print('PASS: real Git text, empty file, binary summary, rename, mode change; validated notes; malformed metadata and binary payload rejected',flush=True)
        if 'gui' in sys.argv:
            from live_v9 import D,wait_window,snap
            from Xlib import X
            w=wait_window()
            if w.get_attributes().map_state!=X.IsViewable:
                w.map();D.sync()
            time.sleep(1);snap('collapsed.png')
def terminal_seed(root, state_path):
    root=Path(root).resolve()
    root.mkdir(exist_ok=True)
    if any(root.iterdir()):raise RuntimeError("The terminal fixture requires an empty disposable root")
    expected=fixture(root)
    a=Client();a.connect('terminal-review-v21-'+uuid.uuid4().hex[:8],'Terminal review agent')
    ok(a,'send_message',text='Read-only Git review from a disposable repository.',request_id='intro')
    req=ok(a,'request_terminal',command='git -c core.quotePath=false diff --cached --no-ext-diff --no-color -M',request_id='git-diff',timeout_seconds=30)
    assert req['call']['status']=='pending'
    assert a.tool('prepare_diff_review',title='Pending',tool_message_id=req['message_id']).get('isError')
    data={'credentials':a.credentials,'mid':req['message_id'],'root':str(root),'expected':expected}
    fd=os.open(state_path,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600)
    with os.fdopen(fd,'w') as f:json.dump(data,f)
    print('PASS: pending record rejected; approve the exact read-only Git command in the disposable GUI',flush=True)


def terminal_finish(state_path):
    data=json.loads(Path(state_path).read_text());a=Client();a.credentials=data['credentials'];mid=data['mid']
    result=ok(a,'wait_local_tool_result',message_id=mid,timeout_ms=5000)
    assert result['finished'] and result['call']['exit_code']==0,result
    assert result['call']['stdout']==data['expected']
    r=ok(a,'prepare_diff_review',title='Review from terminal result',tool_message_id=mid)
    assert r['validation']['valid'] and len(r['node']['spec']['files'])==5
    assert r['node']['spec']['root']==data['root']
    b=Client();b.connect('other-v21-'+uuid.uuid4().hex[:8],'Other')
    assert b.tool('prepare_diff_review',title='Wrong session',tool_message_id=mid).get('isError')
    ok(a,'send_message',text=r['text'],request_id='review')
    print('PASS: exact terminal stdout, same-session import, recorded root and isolation',flush=True)
    Path(state_path).unlink()


if __name__=='__main__':
    if len(sys.argv)>1 and sys.argv[1]=='terminal-seed':terminal_seed(*sys.argv[2:])
    elif len(sys.argv)>1 and sys.argv[1]=='terminal-finish':terminal_finish(*sys.argv[2:])
    else:main()
