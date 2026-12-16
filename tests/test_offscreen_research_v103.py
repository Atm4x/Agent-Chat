"""Check optional patch stack and exact rollback in a disposable subset."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'tests/fixtures'
STACK = ['v99_paint', 'v102_fresh', 'v103_offscreen_diag', 'v103_empty_output_diag']
STANDALONE = 'v103_empty_output'

def paths(name):
    manifest = {'v99_paint': 'paint-probes.json', 'v102_fresh': 'fresh.json', 'v103_offscreen_diag': 'admission.json'}.get(name, 'gate.json')
    folder = BASE / name
    if not (folder / manifest).exists():
        manifest, = (p.name for p in folder.glob('*.json') if p.name != 'reasons.json')
    return set(map(Path, json.loads((folder / manifest).read_text())))

def apply(name, root, reverse=False, success=True):
    command = [sys.executable, str(BASE / name / 'apply.py'), str(root)]
    if reverse: command.append('--reverse')
    p = subprocess.run(command, capture_output=True, text=True)
    assert (p.returncode == 0) == success, p.stdout + p.stderr

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--active', type=int, default=0, choices=range(5), help='number of active stack patches')
    args = parser.parse_args()
    tracked = set().union(*(paths(name) for name in [*STACK, STANDALONE]))
    tracked |= {Path(*p.parts[:2]) / '.cargo-checksum.json' for p in tracked if p.parts[0] == 'vendor-rune'}
    with tempfile.TemporaryDirectory(prefix='ac103-patches-') as name:
        root = Path(name)
        for p in tracked:
            (root / p).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / p, root / p)
        snap = lambda: {p: (root / p).read_bytes() for p in tracked}
        for patch in reversed(STACK[:args.active]): apply(patch, root, True)
        initial = snap()
        for patch in [STANDALONE, *STACK]:
            before = snap()
            apply(patch, root)
            apply(patch, root, True)
            assert snap() == before
            p = root / sorted(paths(patch))[-1]
            original = p.read_bytes()
            p.write_bytes(original + b'\n// tamper\n')
            bad = snap()
            apply(patch, root, success=False)
            assert snap() == bad
            p.write_bytes(original)
            if patch != STANDALONE: apply(patch, root)
            print(patch, 'apply/reverse/tamper rejection PASS')
        for patch in reversed(STACK): apply(patch, root, True)
        assert snap() == initial
        print('complete stack exact restoration PASS')

if __name__ == '__main__': main()
