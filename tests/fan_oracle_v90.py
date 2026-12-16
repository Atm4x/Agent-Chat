"""Compile the actual pinned Rune ear clipper and local fan certificate in isolation.

This test is not a full Rune Runtime or GPU build. It preserves the native
source functions verbatim, omitting unrelated compound-triangulation code.
"""
import argparse
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--rustc', default='rustc')
    p.add_argument('--debug', action='store_true')
    args = p.parse_args()
    native = (ROOT / 'vendor-rune/rune-core-0.0.1/src/shape/triangulate.rs').read_text()
    start = native.index('pub fn triangulate(')
    end = native.index("/// A compound fill's geometry:", start)
    mask_start = native.index('fn mask(boundary:')
    mask_end = native.index('\nfn loop_bbox', mask_start)
    harness = (ROOT / 'tests/fixtures/v90_fan/oracle_main.rs').read_text()
    with tempfile.TemporaryDirectory(prefix='rune-fan-oracle-') as tmp:
        source = Path(tmp) / 'oracle.rs'
        exe = Path(tmp) / ('oracle.exe' if __import__('os').name == 'nt' else 'oracle')
        source.write_text(native[start:end] + '\n' + native[mask_start:mask_end] + '\nmod test_alloc {\n' + (ROOT / 'src/test_alloc.rs').read_text() + '\n}\n' + harness)
        cmd = [args.rustc, '--edition=2024', str(source), '-o', str(exe)]
        if not args.debug:
            cmd.append('-O')
        subprocess.run(cmd, check=True)
        subprocess.run([str(exe)], check=True)


if __name__ == '__main__':
    main()
