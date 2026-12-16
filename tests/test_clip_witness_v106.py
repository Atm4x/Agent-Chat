"""Verify the optional compact witness patch and checksum ownership on a disposable tree."""
import hashlib,json,shutil,subprocess,sys,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1];FIX=ROOT/'tests/fixtures/v106_witness'
manifest=json.loads((FIX/'witness.json').read_text());checksum=Path('vendor-rune/rune/.cargo-checksum.json');files={Path(p) for p in manifest}|{checksum}
with tempfile.TemporaryDirectory() as name:
 root=Path(name)
 for p in files:
    (root/p).parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(ROOT/p,root/p)
 def snap():return {p:hashlib.sha256((root/p).read_bytes()).hexdigest() for p in files}
 def run(*args,ok=True):
    r=subprocess.run([sys.executable,str(FIX/'apply.py'),str(root),*args],capture_output=True,text=True)
    assert (r.returncode==0)==ok,(r.stdout,r.stderr)
 after=snap();run('--reverse');before=snap();run();assert snap()==after;print('reverse/apply exact: PASS')
 run(ok=False);assert snap()==after;print('wrong state refusal: PASS')
 run('--reverse');assert snap()==before
 p=root/next(iter(manifest));data=p.read_bytes();p.write_bytes(data+b'\n');bad=snap();run(ok=False);assert snap()==bad;print('source tamper refusal: PASS');p.write_bytes(data)
 p=root/checksum;data=p.read_bytes();d=json.loads(data);k=Path(next(iter(manifest))).relative_to(checksum.parent).as_posix();d['files'][k]='0'*64;p.write_text(json.dumps(d));bad=snap();run(ok=False);assert snap()==bad;print('checksum tamper refusal: PASS');p.write_bytes(data)
 run();assert snap()==after
