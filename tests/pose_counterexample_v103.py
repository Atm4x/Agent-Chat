"""Run exact real Scene counterexamples against the pinned compiled rune-motion crate."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--rustc', default='rustc')
    p.add_argument('--target', type=Path, default=ROOT/'target/release')
    a = p.parse_args()
    rlibs = list(a.target.rglob('librune_motion-*.rlib'))
    assert len(rlibs) == 1, rlibs
    print('rune-motion SHA-256:',hashlib.sha256(rlibs[0].read_bytes()).hexdigest(),flush=True)
    deps = sorted({str(p.parent.resolve()) for p in a.target.rglob('*.rlib')})
    src = ROOT/'tests/fixtures/v103_offscreen_diag/pose_counterexample.rs'
    with tempfile.TemporaryDirectory(prefix='ac103-pose-') as name:
        exe = Path(name)/'pose'
        subprocess.run([a.rustc, '--edition=2024', str(src), '--extern', f'rune_motion={rlibs[0].resolve()}', *[x for d in deps for x in ('-L', f'dependency={d}')], '-o', str(exe)],check=True)
        subprocess.run([str(exe)],check=True)

if __name__ == '__main__': main()
