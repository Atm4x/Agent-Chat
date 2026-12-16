"""Run the two disposable native workloads on a binary built with v99 and v102 probes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys

from paint_fresh_v102 import report
from paint_profile_v100 import verify

ROOT = Path(__file__).resolve().parents[1]


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--evidence', type=Path, required=True)
    args = p.parse_args()
    binary = args.binary.resolve()
    dest = args.evidence.resolve()
    dest.mkdir(parents=True, exist_ok=False)
    sha = hashlib.sha256(binary.read_bytes()).hexdigest()
    env = dict(os.environ, RUNE_PAINT_FRESH_PROFILE='1')
    for key in ('RUNE_PAINT_KEEP', 'RUNE_PAINT_KEEP_LOG', 'RUNE_PAINT_KEEP_STRICT', 'RUNE_PAINT_COPY_PROFILE', 'RUNE_PAINT_COPY_HIST'):
        env.pop(key, None)
    results = {}
    for workload, script, options in (
        ('append', 'copy_append_v101.py', {'AC96_BIN': str(binary), 'AC96_EVIDENCE': str(dest/'append'), 'AC96_SEED': '24', 'AC96_ARRIVALS': '24'}),
        ('reorder', 'copy_reorder_v101.py', {'AC97_BIN': str(binary), 'AC97_EVIDENCE': str(dest/'reorder'), 'AC97_REORDERS': '16'}),
    ):
        with (dest / f'{workload}.log').open('w') as log:
            subprocess.run([sys.executable, str(ROOT/'tests'/script)], cwd=ROOT, env=dict(env, **options), stdout=log, stderr=subprocess.STDOUT, check=True)
        assert hashlib.sha256(binary.read_bytes()).hexdigest() == sha
        path = dest/workload
        results[workload] = {'profile': report(path), 'verified_paint_records': verify(path)}
        print(f'{workload}: PASS, {results[workload]["verified_paint_records"]} verified frame records', flush=True)
    (dest/'summary.json').write_text(json.dumps({'binary_sha256': sha, 'runs': results}, indent=2))


if __name__ == '__main__':
    main()
