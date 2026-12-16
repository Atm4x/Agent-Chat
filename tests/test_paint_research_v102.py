"""Verify optional paint patches on a disposable subset of a restored tree."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
FIXTURES = ROOT / 'tests/fixtures'
PATCHES = {name: FIXTURES / folder for name, folder in [('probes','v99_paint'),('fusion','v102_emission'),('fresh','v102_fresh'),('fade','v102_fade')]}
MANIFESTS = {name: json.loads(next(folder.glob('*.json')).read_text()) for name, folder in PATCHES.items()}


def apply(name, root, reverse=False, expect_success=True):
    p = subprocess.run([sys.executable, str(PATCHES[name] / 'apply.py'), str(root), *(['--reverse'] if reverse else [])], capture_output=True, text=True)
    assert (p.returncode == 0) == expect_success, p.stdout + p.stderr


def snapshot(root, paths):
    return {p: (root / p).read_bytes() for p in paths}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--active-fresh', action='store_true', help='source contains v99 probes and v102 fresh patches')
    args = parser.parse_args()
    paths = {Path(p) for m in MANIFESTS.values() for p in m}
    paths |= {Path(*p.parts[:2]) / '.cargo-checksum.json' for p in paths if p.parts[0] == 'vendor-rune'}
    with tempfile.TemporaryDirectory(prefix='ac102-patches-') as name:
        root = Path(name)
        for p in paths:
            (root / p).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT / p, root / p)
        if args.active_fresh:
            apply('fresh', root, True)
            apply('probes', root, True)
        initial = snapshot(root, paths)
        for name in ('fusion', 'fade', 'fresh'):
            if name == 'fresh':
                apply('probes', root)
            before = snapshot(root, paths)
            apply(name, root)
            apply(name, root, True)
            assert snapshot(root, paths) == before
            p = root / list(MANIFESTS[name])[-1]
            original = p.read_bytes()
            p.write_bytes(original + b'\n// tamper\n')
            tampered = snapshot(root, paths)
            apply(name, root, expect_success=False)
            assert snapshot(root, paths) == tampered
            p.write_bytes(original)
            if name == 'fresh':
                apply('probes', root, True)
            assert snapshot(root, paths) == initial
            print(f'{name}: apply, reverse, tamper rejection before mutation PASS')


if __name__ == '__main__':
    main()
