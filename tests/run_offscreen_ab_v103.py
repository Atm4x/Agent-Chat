"""Matched two-binary native output admission experiment, with expensive diagnostics off."""
import argparse
import hashlib
import json
import os
from pathlib import Path
from paint_profile_v100 import capture, report


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--reference', type=Path, required=True)
    p.add_argument('--candidate', type=Path, required=True)
    p.add_argument('--evidence', type=Path, required=True)
    p.add_argument('--workload', choices=['append','reorder'], required=True)
    p.add_argument('--order', choices=['ABBA','BAAB'], default='ABBA')
    a = p.parse_args()
    bins = {'A': a.reference, 'B': a.candidate}
    assert hashlib.sha256(bins['A'].read_bytes()).digest() != hashlib.sha256(bins['B'].read_bytes()).digest()
    for key in list(os.environ):
        if key.startswith('RUNE_PAINT_') or key == 'AC96_PROJECTION':
            del os.environ[key]
    a.evidence.mkdir(parents=True, exist_ok=False)
    paths = []
    for i, arm in enumerate(a.order):
        path = a.evidence / f'{i+1}-{arm}'
        capture(bins[arm], path, a.workload, arm)
        prov = path / 'provenance.json'
        data = json.loads(prov.read_text())
        data.update(variant='admission-reference' if arm == 'A' else 'empty-output-gate',
                    expensive_diagnostics=False)
        prov.write_text(json.dumps(data, indent=2))
        paths.append(path)
    (a.evidence / 'summary.json').write_text(json.dumps(report(paths,a.workload),indent=2))

if __name__ == '__main__': main()
