"""Compile the exact old and new Finder and actual NodeIndex in a standalone release oracle."""
import argparse, shutil, subprocess, tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]

def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--rustc',default='rustc');parser.add_argument('--shared-hash-candidate',action='store_true');args=parser.parse_args()
    vendor=ROOT/'vendor-rune/rune/src/runtime'
    with tempfile.TemporaryDirectory(prefix='ac95-index-') as name:
        tmp=Path(name)
        # Reverse the actual complete patch against a minimal copy so the baseline is exact.
        import json
        patch=ROOT/'vendor_patches/rune-commit-index.patch'
        manifest=json.loads(patch.with_suffix('.json').read_text())
        for p in manifest:
            dst=tmp/'vendor-rune'/p;dst.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(ROOT/'vendor-rune'/p,dst)
        subprocess.run(['git','apply','-R',str(patch)],cwd=tmp,check=True)
        def extract(p):
            s=p.read_text();return s[s.index('/// Finds new nodes' if '/// Finds new nodes' in s else '/// Independent cursor'):s.index('/// Resolves `old` against')]
        (tmp/'old_finder.rs').write_text(extract(tmp/'vendor-rune/rune/src/runtime/paint/tracks.rs'))
        (tmp/'new_finder.rs').write_text(extract(vendor/'paint/tracks.rs'))
        # include! cannot contain a leading inner doc comment; only drop module documentation.
        text=(vendor/'node_index.rs').read_text()
        if args.shared_hash_candidate:
            text=text[:text.index('/// Lazily indexed previous committed tree')]+(ROOT/'tests/fixtures/v95_commit/shared_hash_candidate.rs').read_text()
        (tmp/'index.rs').write_text('\n'.join(l for l in text.splitlines() if not l.startswith('//!'))+'\n')
        shutil.copyfile(ROOT/'src/test_alloc.rs',tmp/'test_alloc.rs')
        shutil.copyfile(ROOT/'tests/fixtures/v95_commit/index_oracle.rs',tmp/'main.rs')
        lib=tmp/'librustc_hash.rlib'
        subprocess.run([args.rustc,'--edition=2021','--crate-name','rustc_hash','--crate-type','rlib','--cfg','feature="std"','-O',str(ROOT/'vendor/rustc-hash/src/lib.rs'),'-o',str(lib)],check=True)
        exe=tmp/'oracle'
        subprocess.run([args.rustc,'--edition=2024','-O',str(tmp/'main.rs'),'--extern',f'rustc_hash={lib}','-o',str(exe)],check=True)
        subprocess.run([str(exe)],check=True)
if __name__=='__main__':main()
