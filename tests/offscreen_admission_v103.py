"""Join actual keep-admission rejects to fresh outcomes on complete diagnostic log pairs."""
import argparse
import json
from pathlib import Path
import re
import unittest
from paint_fresh_v102 import parse as parse_fresh, OUTCOMES

REASONS = tuple(json.loads((Path(__file__).parent / 'fixtures/v103_offscreen_diag/reasons.json').read_text()))
PREFIX = b'rune: offscreen admission v103: rejected='
FRESH = b'rune: fresh paint v102:'


def parse_pairs(data, start, end):
    assert 0 <= start <= end <= len(data)
    results = []
    dropped = 0
    offset = 0
    pending = None
    for raw in data.splitlines(keepends=True):
        a, b = offset, offset + len(raw)
        offset = b
        if FRESH in raw:
            if pending is not None:
                raise AssertionError('missing admission pair')
            pending = (a, b, raw)
        elif PREFIX in raw:
            assert pending is not None, 'orphan admission record'
            pa, pb, fresh = pending
            pending = None
            if b <= start or pa >= end:
                continue
            if pa < start or b > end or not raw.endswith(b'\n') or not fresh.endswith(b'\n'):
                dropped += 1
                continue
            f = parse_fresh(fresh.decode('utf-8', 'replace'))
            rows = json.loads(raw.split(PREFIX, 1)[1])
            assert len(rows) == 3 and all(len(r) == len(REASONS) for r in rows)
            assert all(type(v) is int and v >= 0 for row in rows for v in row)
            for i, row in enumerate(rows):
                assert sum(row) == f['rows'][i + 3][0], (row, f)
            results.append((f, rows))
    if pending is not None:
        pa, pb, raw = pending
        if pa < end and pb > start:
            dropped += 1
    return results, dropped


def summarize(records, dropped):
    by_outcome = {OUTCOMES[i + 3]: dict(zip(REASONS, (sum(row[i][j] for _, row in records) for j in range(len(REASONS))))) for i in range(3)}
    return {'records': len(records), 'boundary_pairs_excluded': dropped,
            'fresh_nodes': {k: sum(v.values()) for k, v in by_outcome.items()},
            'first_rejection_by_outcome': by_outcome,
            'note': 'First actual rejection at admission, not a proof of eligibility if that rejection were removed; ancestor rejection and child rejection can coexist. Only fresh visits reaching full geometry are counted. Painted outcome includes cache-visible nodes.'}


def report(path):
    data = (path / 'app.log').read_bytes()
    all_records, dropped = parse_pairs(data, 0, len(data))
    assert all_records
    result = {'all': summarize(all_records, dropped), 'intervals': {}}
    for key, (a, b) in json.loads((path / 'copy-intervals.json').read_text()).items():
        rows, dropped = parse_pairs(data, a, b)
        assert rows, key
        result['intervals'][key] = summarize(rows, dropped)
    return result


class Tests(unittest.TestCase):
    def fixture(self):
        rows = [[0] * 11 for _ in range(6)]
        rows[0][0] = 1
        rows[2][:2] = [2, 6]
        rows[3][0] = 4
        rows[4][0] = 3
        rows[5][0] = 5
        f = f'rune: fresh paint v102: nodes=19 rows={json.dumps(rows)}\n'.encode()
        rejects = [[0] * len(REASONS) for _ in range(3)]
        for i, k in enumerate((0, 7, 28)):
            rejects[i][k] = rows[i + 3][0]
        r = PREFIX + json.dumps(rejects).encode() + b'\n'
        return f, r, rejects

    def test_exact_join(self):
        f, r, _ = self.fixture()
        data = f + r + f + r
        rows, dropped = parse_pairs(data, 0, len(data))
        self.assertEqual(len(rows), 2)
        self.assertEqual(dropped, 0)
        s = summarize(rows, dropped)
        self.assertEqual(s['first_rejection_by_outcome']['unpainted_offscreen']['shift_bounds_x'], 10)
        self.assertEqual(s['fresh_nodes']['painted'], 8)

    def test_boundaries(self):
        f, r, _ = self.fixture()
        data = f + r + f + r + f + r
        rows, dropped = parse_pairs(data, len(f) - 1, len(data) - 1)
        self.assertEqual(len(rows), 1)
        self.assertEqual(dropped, 2)

    def test_incomplete(self):
        f, r, _ = self.fixture()
        rows, dropped = parse_pairs(f + r + f, 0, len(f + r + f))
        self.assertEqual((len(rows), dropped), (1, 1))
        with self.assertRaises(AssertionError):
            parse_pairs(f + f + r, 0, len(f + f + r))
        with self.assertRaises(AssertionError):
            parse_pairs(r, 0, len(r))

    def test_inconsistent(self):
        f, _, rejects = self.fixture()
        rejects[1][0] = 1
        r = PREFIX + json.dumps(rejects).encode() + b'\n'
        with self.assertRaises(AssertionError):
            parse_pairs(f + r, 0, len(f + r))


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('path', type=Path, nargs='?')
    p.add_argument('--test', action='store_true')
    a = p.parse_args()
    if a.test:
        unittest.main(argv=['test'])
    else:
        print(json.dumps(report(a.path), indent=2))
