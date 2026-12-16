"""Check the exact native indexed emitter functions in isolation.

Instance and pack_fade are minimal test doubles; this is not a GPU/pixel test.
The real painter is covered separately by Agent Chat desktop pixel tests.
"""
import argparse
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--rustc', default='rustc')
    args = parser.parse_args()
    root = ROOT / 'vendor-rune/rune/src/runtime/paint'
    painter = (root / 'shape.rs').read_text()
    first = painter.index('fn push_indexed_triangles(')
    last = painter.index('\n#[cfg(test)]', first)
    snap = (root / 'pixel_snap.rs').read_text()
    a = snap.index('fn quantize_px(')
    b = snap.index('\n}', a) + 2
    harness = (ROOT / 'tests/fixtures/v90_fan/vertex_main.rs').read_text()
    with tempfile.TemporaryDirectory(prefix='rune-vertex-oracle-') as tmp:
        src = Path(tmp) / 'oracle.rs'
        exe = Path(tmp) / ('oracle.exe' if os.name == 'nt' else 'oracle')
        src.write_text(painter[first:last] + '\n' + snap[a:b] + '\n' + harness)
        subprocess.run([args.rustc, '--edition=2024', '-O', str(src), '-o', str(exe)], check=True)
        subprocess.run([str(exe)], check=True)


if __name__ == '__main__':
    main()
