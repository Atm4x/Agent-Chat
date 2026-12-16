"""Build the optional Flatten variant and restore the exact production vendor.

Use a disposable restored source tree and a previously verified production release binary.
The candidate and reference are copied outside target. Do not run other Cargo jobs or
native profiles concurrently. A killed process may leave candidate source; inspect the
manifest and run the existing reverse helper before rebuilding. No production promotion.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys

ROOT=Path(__file__).resolve().parents[1]
FIX=ROOT/'tests/fixtures/v97_flatten'

def sha(path):return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--reference',type=Path,required=True)
    mode=p.add_mutually_exclusive_group(required=True);mode.add_argument('--candidate',type=Path);mode.add_argument('--check-only',action='store_true')
    p.add_argument('--reference-sha256',required=True);p.add_argument('--cargo',default='cargo');p.add_argument('--jobs',type=int,default=2)
    a=p.parse_args();ref=a.reference.resolve();dst=a.candidate.resolve() if a.candidate else None
    target=ROOT/'target/release/agent-chat'
    assert ref!=target and (dst is None or (ref!=dst and dst!=target and not dst.exists()))
    assert sha(ref)==a.reference_sha256
    manifest=json.loads((FIX/'flatten-rnd.json').read_text())
    for rel,h in manifest.items():assert sha(ROOT/rel)==h['before'],rel
    def run(*cmd):subprocess.run(cmd,cwd=ROOT,check=True)
    def patch(*args):run(sys.executable,str(FIX/'apply.py'),str(ROOT),*args)
    run(sys.executable,'apply_vendor_patches.py')
    patch()
    try:
        run(a.cargo,'clean','--release','--locked','--offline','-p','rune')
        run(a.cargo,'check' if a.check_only else 'build','--locked','--offline','--release','-j',str(a.jobs))
        assert sha(ref)==a.reference_sha256
        for rel,h in manifest.items():assert sha(ROOT/rel)==h['after'],rel
        if a.check_only:
            print('candidate typecheck PASS (no executable produced)',flush=True)
        else:
            assert target.is_file() and sha(target)!=a.reference_sha256
            dst.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(target,dst)
            print('candidate_sha256',sha(dst),flush=True)
    finally:
        patch('--reverse')
        for rel,h in manifest.items():assert sha(ROOT/rel)==h['before'],rel
        run(sys.executable,'apply_vendor_patches.py')
        run(a.cargo,'clean','--release','--locked','--offline','-p','rune')
        target.parent.mkdir(parents=True,exist_ok=True);shutil.copy2(ref,target)
        assert sha(target)==a.reference_sha256
        print('production source and executable restored',sha(target),flush=True)

if __name__=='__main__':main()
