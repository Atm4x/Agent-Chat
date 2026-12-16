"""Verify optional paint-probe patch in a scratch tree, never changing production."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[1]
FIX=ROOT/'tests/fixtures/v99_paint'


def sha(path):return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');args=p.parse_args()
    m=json.loads((FIX/'paint-probes.json').read_text())
    with tempfile.TemporaryDirectory(prefix='ac99-paint-probes-') as tmp:
        t=Path(tmp);files=set(m)|{'vendor-rune/rune/.cargo-checksum.json'}
        orig={p:sha(ROOT/p) for p in files}
        for p in files:
            (t/p).parent.mkdir(parents=True,exist_ok=True);shutil.copy2(ROOT/p,t/p)
        cmd=[sys.executable,str(FIX/'apply.py'),str(t)]
        subprocess.run(cmd,check=True)
        assert all(sha(t/p)==v['after'] for p,v in m.items());assert all(sha(ROOT/p)==v for p,v in orig.items())
        exe=t/'frame-profile-test'
        subprocess.run([args.rustc,'--edition=2024','--test',str(t/'src/frame_profile.rs'),'-o',str(exe)],check=True)
        subprocess.run([str(exe)],check=True)
        subprocess.run(cmd+['--reverse'],check=True)
        assert all(sha(t/p)==v for p,v in orig.items())
        p=t/'vendor-rune/rune/src/frame/stage.rs';p.write_bytes(p.read_bytes()+b'\n');changed={k:sha(t/k) for k in files}
        q=subprocess.run(cmd,capture_output=True);assert q.returncode!=0
        assert all(sha(t/p)==v for p,v in changed.items());assert all(sha(ROOT/p)==v for p,v in orig.items())
    print('paint probe patch apply/reverse/tamper rejection and production preservation PASS')


if __name__=='__main__':main()
