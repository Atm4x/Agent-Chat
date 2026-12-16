"""Compile the actual old/new register_node_hits bodies against modeled host queries/outputs.

This is not Rune Runtime equivalence: helpers, node layout and hit geometry inputs are
modeled. The actual function's branching, geometry and output order are retained.
"""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'tests/fixtures/v103_empty_output'
HIT = 'vendor-rune/rune/src/runtime/input/hit.rs'


def body(s, name):
    start = s.index('    pub(in crate::runtime) fn register_node_hits(')
    end = s.index('\n    }\n}', start) + len('\n    }')
    return s[start:end].replace('pub(in crate::runtime) fn register_node_hits', f'fn {name}', 1)


def generate(tmp):
    f = tmp / HIT
    f.parent.mkdir(parents=True)
    f.write_bytes((ROOT / HIT).read_bytes())
    manifest = json.loads((BASE / 'gate.json').read_text())[HIT]
    sha = lambda: hashlib.sha256(f.read_bytes()).hexdigest()
    assert sha() == manifest['before']
    old = body(f.read_text(), 'old_hits')
    subprocess.run(['git', 'apply', f'--include={HIT}', str(BASE / 'gate.patch')], cwd=tmp, check=True)
    assert sha() == manifest['after']
    new = body(f.read_text(), 'new_hits')
    (tmp / 'hit_impls.rs').write_text('impl RuntimeCore {\n' + old + '\n' + new + '\n}\n')
    shutil.copyfile(BASE / 'hit_oracle.rs', tmp / 'oracle.rs')


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--rustc', default='rustc')
    p.add_argument('--bench', action='store_true')
    args = p.parse_args()
    with tempfile.TemporaryDirectory(prefix='ac103-hit-') as name:
        tmp = Path(name)
        generate(tmp)
        for mode in (['release'] if args.bench else ['debug','release']):
            exe = tmp / 'oracle'
            subprocess.run([args.rustc, '--edition=2024', *(['-O'] if mode=='release' else []), str(tmp/'oracle.rs'), '-o', str(exe)], check=True)
            print(mode, flush=True)
            subprocess.run([str(exe), *(['bench'] if args.bench else [])], check=True)

if __name__ == '__main__':
    main()
