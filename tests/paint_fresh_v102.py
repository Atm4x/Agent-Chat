"""Validate opt-in fresh paint stage attribution and report complete log records inside workload byte intervals."""
import argparse
import json
from pathlib import Path
import re
import unittest

PATTERN = re.compile(r'rune: fresh paint v102: nodes=(\d+) rows=(\[.*\])$')
OUTCOMES = ('missing_pose','suppressed','copied','painted','unpainted_visible','unpainted_offscreen')
FIELDS = ('visits','copied_nodes','emitted_instances','emitted_glyphs','text_nodes','nonempty_emission','prelude_ns','geometry_ns','primitive_ns','finish_ns','keep_painted_ns')


def parse(line):
    if 'rune: fresh paint v102:' not in line:
        return None
    m = PATTERN.search(line.strip())
    assert m, line
    n = int(m[1]); rows = json.loads(m[2])
    assert len(rows) == len(OUTCOMES), rows
    assert all(len(r) == len(FIELDS) and all(type(v) is int and v >= 0 for v in r) for r in rows), rows
    for i, row in enumerate(rows):
        assert row[4] <= row[0] and row[5] <= row[0], row
        assert row[2] >= row[5], row
        if i != 2:
            assert row[1] == 0, row
        if i < 3:
            assert not any(row[2:6]) and not any(row[7:]), row
        if row[0] == 0:
            assert not any(row), row
    assert rows[2][1] >= rows[2][0]
    visited = sum(r[0] for r in rows)
    assert visited + rows[2][1] - rows[2][0] == n, (n, visited, rows[2])
    return {'nodes':n,'rows':rows}


def parse_interval(data, start, end):
    assert 0 <= start <= end <= len(data)
    rows = []; excluded = 0; offset = 0
    for raw in data.splitlines(keepends=True):
        a, b = offset, offset + len(raw); offset = b
        if b <= start or a >= end: continue
        if b'rune: fresh paint v102:' not in raw: continue
        if a < start or b > end or not raw.endswith(b'\n'):
            excluded += 1
            continue
        rows.append(parse(raw.decode('utf-8','replace')))
    return rows, excluded


def summarize(rows, excluded=0):
    by_outcome = {name:dict(zip(FIELDS,(sum(r['rows'][i][j] for r in rows) for j in range(len(FIELDS))))) for i,name in enumerate(OUTCOMES)}
    total = {field:sum(r[field] for r in by_outcome.values()) for field in FIELDS}
    fresh = {field:sum(by_outcome[k][field] for k in OUTCOMES[3:]) for field in FIELDS}
    ns = sum(total[f] for f in FIELDS[6:])
    fresh_ns = sum(fresh[f] for f in FIELDS[6:])
    return {'paint_records':len(rows),'boundary_records_excluded':excluded,'nodes':sum(r['nodes'] for r in rows),
            'by_outcome':by_outcome,'total':total,'fresh':fresh,'observed_ns':ns,'fresh_observed_ns':fresh_ns,
            'fresh_phase_shares':{f:fresh[f]/fresh_ns if fresh_ns else None for f in FIELDS[6:]},
            'note':'Instrumented per-node wall-time attribution includes clock and trace overhead. The prelude of copied nodes includes copy execution. Emission counts are net positive deltas inside paint_node_box only, not final full frame output. Log-byte and drawn-frame sequence boundaries differ; no baseline speed claims.'}


def report(path):
    data=(path/'app.log').read_bytes();rows, excluded=parse_interval(data,0,len(data))
    assert rows, 'no complete v102 fresh records'
    result={'all':summarize(rows,excluded),'intervals':{}}
    for name,(a,b) in json.loads((path/'copy-intervals.json').read_text()).items():
        rows, excluded=parse_interval(data,a,b);assert rows,name
        result['intervals'][name]=summarize(rows,excluded)
    return result


class Tests(unittest.TestCase):
    def row(self):
        rows=[[0]*len(FIELDS) for _ in OUTCOMES]
        rows[0][0]=1;rows[0][6]=2
        rows[2][0]=2;rows[2][1]=7;rows[2][6]=20
        rows[3]=[3,0,20,16,2,2,4,8,7,5,4]
        rows[5]=[2,0,0,0,1,0,3,4,2,5,6]
        return 13,rows
    def line(self,n,rows):return f'rune: fresh paint v102: nodes={n} rows={json.dumps(rows)}\n'.encode()
    def test_exact_coverage_and_sum(self):
        n,rows=self.row();raw=self.line(n,rows);item=parse(raw.decode());s=summarize([item])
        self.assertEqual(s['nodes'],13);self.assertEqual(s['total']['visits'],8)
        self.assertEqual(s['total']['copied_nodes'],7);self.assertEqual(s['fresh']['visits'],5)
        self.assertEqual(s['fresh_observed_ns'],48);self.assertEqual(s['observed_ns'],70)
    def test_boundary_and_truncation(self):
        n,rows=self.row();raw=self.line(n,rows);data=b'prefix\n'+raw+raw+raw[:-1]
        got,x=parse_interval(data,8,len(data));self.assertEqual(len(got),1);self.assertEqual(x,2)
    def test_rejects_inconsistent_counts(self):
        n,rows=self.row()
        for change in (lambda r:r[2].__setitem__(1,6),lambda r:r[1].__setitem__(7,5),lambda r:r[3].__setitem__(5,4),lambda r:r[4].__setitem__(6,1)):
            t=[list(r) for r in rows];change(t)
            with self.assertRaises(AssertionError):parse(self.line(n,t).decode())


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('path',nargs='?',type=Path);p.add_argument('--test',action='store_true');args=p.parse_args()
    if args.test:unittest.main(argv=['test'],exit=True)
    else:print(json.dumps(report(args.path),indent=2))
if __name__=='__main__':main()
