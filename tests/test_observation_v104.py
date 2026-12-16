"""Exercise the v104 manifest in a disposable copy of the active diagnostic files."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[1]
FIX=ROOT/'tests/fixtures/v104_observation'

def main(root):
    manifest=json.loads((FIX/'observation.json').read_text())
    files=set(manifest)
    files.update(str(Path(*Path(p).parts[:2])/'.cargo-checksum.json') for p in manifest if p.startswith('vendor-rune/'))
    with tempfile.TemporaryDirectory() as td:
        dst=Path(td)
        for p in files:
            (dst/p).parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(root/p,dst/p)
        def snapshot():return {p:hashlib.sha256((dst/p).read_bytes()).hexdigest() for p in files}
        def run(*args,ok=True):
            r=subprocess.run([sys.executable,str(FIX/'apply.py'),str(dst),*args],capture_output=True,text=True)
            assert (r.returncode==0)==ok,(r.stdout,r.stderr)
        after=snapshot();run('--reverse');before=snapshot();run();assert snapshot()==after
        print('reverse/apply exact: PASS')
        run(ok=False);assert snapshot()==after;print('wrong state refusal: PASS')
        run('--reverse');assert snapshot()==before
        last=sorted(manifest)[-1];data=(dst/last).read_bytes();(dst/last).write_bytes(data+b'\n')
        corrupt=snapshot();run(ok=False);assert snapshot()==corrupt
        print('tamper refusal before mutation: PASS')
        (dst/last).write_bytes(data);run();assert snapshot()==after
        checksum=next(p for p in files if p.endswith('.cargo-checksum.json'))
        d=json.loads((dst/checksum).read_text());key=next(k for k in d['files'] if str(Path(checksum).parent/k) in manifest)
        d['files'][key]='0'*64;(dst/checksum).write_text(json.dumps(d));corrupt=snapshot()
        run('--reverse',ok=False);assert snapshot()==corrupt
        print('checksum tamper refusal: PASS')

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--root',type=Path,default=ROOT);main(p.parse_args().root)
