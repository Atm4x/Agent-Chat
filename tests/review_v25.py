"""Large immutable Git review acceptance. Run against a disposable configured project only."""
import json, os, subprocess, sys, time, uuid
from pathlib import Path
from http_acceptance import Client
from review_v20 import ok


def main():
    root=Path(os.environ['AC25_PROJECT_ROOT']).resolve()
    assert root.is_dir() and not list(root.iterdir()), 'Use a fresh disposable project directory'
    def git(*args):
        return subprocess.check_output(['git','-C',str(root),*args],stderr=subprocess.STDOUT).decode()
    git('init','-q')
    (root/'small.rs').write_text('fn baseline() -> u32 { 1 }\n')
    git('add','.');git('-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','Baseline')
    n=30000
    (root/'large.rs').write_text(''.join(f'// generated fixture row {i:05d}\n' for i in range(1,n+1)))
    (root/'small.rs').write_text('fn baseline() -> u32 { 42 }\n')
    git('add','.');patch=git('diff','--cached','--no-ext-diff','--no-color')
    assert 65536<len(patch.encode())<2*1024*1024
    (root/'review.diff').write_text(patch)
    a=Client();a.connect('review-v25-'+uuid.uuid4().hex[:8],'A · Large Git review')
    notes=[{'path':'large.rs','side':'new','line':n,'text':'Last line of the immutable 30,000-line fixture.'}]
    result=ok(a,'prepare_diff_review',title='Large stored Git review',patch_path='review.diff',notes=notes)
    assert result['storage']=='snapshot' and result['node']['type']=='diff_ref'
    assert len(result['text'].encode())<200 and result['files'][0]['additions']==n
    repeat=ok(a,'prepare_diff_review',title='Large stored Git review',patch=patch,root=str(root),notes=notes,storage='snapshot')
    assert repeat['snapshot_id']==result['snapshot_id']
    assert a.tool('prepare_diff_review',title='Inline too large',patch=patch,storage='inline').get('isError')
    assert a.tool('prepare_diff_review',title='Wrong note',patch_path='review.diff',notes=[dict(notes[0],line=n+1)]).get('isError')
    assert a.tool('prepare_diff_review',title='Invalid',patch_path='../outside.diff').get('isError')
    assert a.tool('prepare_diff_review',title='Invalid',patch_path='review.diff',root=str(root)).get('isError')
    assert a.tool('prepare_diff_review',title='Invalid',patch=patch.replace(f'+1,{n}',f'+1,{n+1}')).get('isError')
    text='## Large immutable review\n\n'+result['text']+'\n\nOnly the selected file scrolls. The patch comes from a disposable Git repository.'
    assert ok(a,'validate_message',text=text)['valid']
    (root/'review.diff').unlink();(root/'large.rs').unlink()
    mid=ok(a,'send_message',text=text,request_id='large')['id']
    assert ok(a,'send_message',text=text,request_id='large')['id']==mid
    b=Client();b.connect('review-v25-other-'+uuid.uuid4().hex[:8],'B · Other chat')
    assert not ok(b,'validate_message',text=text)['valid']
    assert b.tool('send_message',text=text,request_id='forged',force=True).get('isError')
    missing=result['text'].replace(result['snapshot_id'],'0'*64)
    assert not ok(a,'validate_message',text=missing)['valid']
    assert a.tool('send_message',text=missing,request_id='missing',force=True).get('isError')
    # A review with more than 12 files is accepted without bloating the message.
    many=''.join(f'diff --git a/file{i}.txt b/file{i}.txt\nnew file mode 100644\n--- /dev/null\n+++ b/file{i}.txt\n@@ -0,0 +1 @@\n+x\n' for i in range(40))
    multi=ok(a,'prepare_diff_review',title='Forty files',patch=many)
    assert multi['storage']=='snapshot' and len(multi['files'])==40
    small=ok(a,'prepare_diff_review',title='Inline compatibility',patch=git('diff','--cached','--no-color','--','small.rs'))
    assert small['storage']=='inline' and small['node']['type']=='diff'
    print(f'PASS: real {len(patch.encode()):,}-byte Git patch, {n:,} added lines, {len(result["text"].encode())}-byte reference, 40-file snapshot; deduplication, deletion of original, ownership/force, note bounds, local path and old inline contract',flush=True)
    if 'gui' in sys.argv:
        from live_v9 import D,wait_window,snap
        from Xlib import X
        w=wait_window()
        if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
        time.sleep(1.0);snap('large-collapsed.png')

if __name__=='__main__':main()
