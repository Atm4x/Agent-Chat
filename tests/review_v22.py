"""Large real Git diff through MCP. Optionally capture native window for manual scroll checks."""
import os, subprocess, sys, tempfile, time, uuid
from pathlib import Path
from http_acceptance import Client
from review_v20 import ok


def main():
    with tempfile.TemporaryDirectory(prefix='ac22-review-') as d:
        root=Path(d)
        def git(*args):
            return subprocess.check_output(['git','-C',str(root),*args],stderr=subprocess.STDOUT).decode()
        git('init','-q')
        (root/'small.txt').write_text('before\n')
        git('add','.');git('-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','Baseline')
        (root/'large.txt').write_text(''.join(f'{"FIRST" if i==0 else "LAST" if i==9999 else "x"}\n' for i in range(10000)))
        (root/'small.txt').write_text('after\n')
        git('add','.');patch=git('diff','--cached','--no-ext-diff','--no-color')
        a=Client();a.connect('review-v22-'+uuid.uuid4().hex[:8],'Large diff review')
        result=ok(a,'prepare_diff_review',title='Large Git review',patch=patch)
        files=result['node']['spec']['files'];assert len(files)==2
        assert files[0]['patch'].count('\n+')==10000
        files[0]['notes']=[{'side':'new','line':10000,'text':'Last line review note.'}]
        import json
        text='```agent-ui\n'+json.dumps(result['node'],ensure_ascii=False,separators=(',',':'))+'\n```'
        assert 32768<len(text.encode())<65536
        assert ok(a,'validate_message',text=text)['valid']
        assert a.tool('prepare_diff_review',title='Invalid',patch=patch.replace('+1,10000','+1,10001')).get('isError')
        ok(a,'send_message',text='Large patch from a disposable repository.\n\n'+text,request_id='large-review')
        print('PASS: actual 10000-line Git patch, exact validation, last-line annotation, malformed header rejected',flush=True)
        if 'gui' in sys.argv:
            from live_v9 import D,wait_window,snap
            from Xlib import X
            w=wait_window()
            if w.get_attributes().map_state!=X.IsViewable:w.map();D.sync()
            time.sleep(1);snap('collapsed.png')
if __name__=='__main__':main()
