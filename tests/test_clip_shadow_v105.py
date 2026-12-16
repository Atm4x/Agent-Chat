"""Verify optional patch including addition/removal of a vendor source file."""
import argparse,hashlib,json,shutil,subprocess,sys,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1];FIX=ROOT/'tests/fixtures/v105_clip_shadow'
def main(root):
 manifest=json.loads((FIX/'shadow.json').read_text());files=set(manifest)|{str(Path(*Path(p).parts[:2])/'.cargo-checksum.json') for p in manifest}
 with tempfile.TemporaryDirectory() as td:
    dst=Path(td)
    for p in files:
        (dst/p).parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(root/p,dst/p)
    def snap():return {p:hashlib.sha256((dst/p).read_bytes()).hexdigest() if (dst/p).is_file() else None for p in files}
    def run(*args,ok=True):
        r=subprocess.run([sys.executable,str(FIX/'apply.py'),str(dst),*args],capture_output=True,text=True)
        assert (r.returncode==0)==ok,(r.stdout,r.stderr)
    after=snap();run('--reverse');before=snap();assert sum(v is None for v in before.values())==1;run();assert snap()==after;print('create/reverse/apply exact: PASS')
    run(ok=False);assert snap()==after;print('wrong state refusal: PASS')
    run('--reverse');assert snap()==before
    new=next(p for p,v in before.items() if v is None);(dst/new).write_text('unexpected existing file');bad=snap();run(ok=False);assert snap()==bad;print('unexpected new file refusal: PASS');(dst/new).unlink()
    existing=next(p for p in manifest if p!=new);data=(dst/existing).read_bytes();(dst/existing).write_bytes(data+b'\n');bad=snap();run(ok=False);assert snap()==bad;print('source tamper refusal: PASS');(dst/existing).write_bytes(data)
    run();assert snap()==after
    checksum=next(p for p in files if p.endswith('.cargo-checksum.json'));data=json.loads((dst/checksum).read_text());key=str(Path(new).relative_to(Path(checksum).parent));del data['files'][key];(dst/checksum).write_text(json.dumps(data));bad=snap();run('--reverse',ok=False);assert snap()==bad;print('missing new checksum refusal: PASS')
if __name__=='__main__':
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('--root',type=Path,default=ROOT);main(p.parse_args().root)
