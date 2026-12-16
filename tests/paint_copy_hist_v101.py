"""Validate and report copy-length diagnostics; timings include observer overhead."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

from paint_copy_profile_v100 import parse as parse_copy, summarize as summarize_copy

ROOT = Path(__file__).resolve().parents[1]
FIX = ROOT / 'tests/fixtures/v101_hist'
KEEP = 'vendor-rune/rune/src/runtime/paint/keep.rs'
CHECKSUM = 'vendor-rune/rune/.cargo-checksum.json'
KINDS = ('same', 'visible', 'offscreen')
BINS = ('1', '2–3', '4–7', '8–15', '16–31', '32–63', '64–127', '128+')
THRESHOLDS = (16, 32, 64)
HIST = re.compile(r'rune: paint copy hist v101: frame=(\d+) same=(\[[^]]*\]) visible=(\[[^]]*\]) offscreen=(\[[^]]*\])$')


def parse(lines):
    lines = list(lines)
    rows = parse_copy(lines)
    hist = []
    for line in lines:
        if 'rune: paint copy hist v101:' not in line:
            continue
        m = HIST.search(line.strip())
        assert m, line
        hist.append((int(m[1]), [json.loads(m[i]) for i in range(2, 5)]))
    assert len(rows) == len(hist), (len(rows), len(hist))
    for row, (frame, vals) in zip(rows, hist):
        assert row['frame'] == frame
        for name, v in zip(KINDS, vals):
            c = row['kinds'][name]
            assert len(v) == 20 and all(isinstance(x, int) and x >= 0 for x in v)
            calls, nodes, share, max_len = v[:8], v[8:16], v[16:19], v[19]
            assert sum(calls) == c['calls'] and sum(nodes) == c['nodes'], (name, c, v)
            assert c['nodes'] >= share[0] >= share[1] >= share[2]
            assert (max_len == 0) == (c['calls'] == 0)
            assert max_len <= row['nodes']
            for i, (n, size) in enumerate(zip(calls, nodes)):
                lo = 1 << i
                hi = min(max_len, (1 << (i + 1)) - 1) if i < 7 else max_len
                assert n * lo <= size <= n * hi
            if max_len:
                assert calls[min(max_len.bit_length() - 1, 7)] > 0
            for i, threshold in enumerate(THRESHOLDS):
                assert share[i] <= sum(nodes[threshold.bit_length()-1:])
            c.update(hist_calls=calls, hist_nodes=nodes, aligned_share=share, max_len=max_len)
    return rows


def summarize(rows):
    result = summarize_copy(rows)
    for name in KINDS:
        c = result['kinds'][name]
        items = [r['kinds'][name] for r in rows]
        c['hist_calls'] = dict(zip(BINS, (sum(v['hist_calls'][i] for v in items) for i in range(8))))
        c['hist_nodes'] = dict(zip(BINS, (sum(v['hist_nodes'][i] for v in items) for i in range(8))))
        c['aligned_share_rows'] = dict(zip(map(str, THRESHOLDS), (sum(v['aligned_share'][i] for v in items) for i in range(3))))
        c['max_len'] = max(v['max_len'] for v in items)
        c['mean_len'] = c['nodes'] / c['calls'] if c['calls'] else 0
    result['note'] += ' Fixed-grid share estimates assume 128-node old pages. Only Same copies preserve PaintRec fields without a per-node inheritance update. These counts do not measure actual reusable packed pages or speedup.'
    return result


def interval_lines(data, a, b):
    assert 0 <= a <= b <= len(data)
    # Align to complete pairs even if the boundary lands inside a line or between metrics and histogram.
    offset = 0
    pending = None
    result = []
    excluded = 0
    for raw in data.splitlines(keepends=True):
        start, end = offset, offset + len(raw)
        offset = end
        line = raw.decode('utf-8', 'replace').rstrip('\n\r')
        if 'rune: paint copy v100:' in line:
            pending = (start, end, line)
        elif 'rune: paint copy hist v101:' in line:
            assert pending is not None, line
            if pending[0] >= a and end <= b:
                result.extend([pending[2], line])
            elif pending[0] < b and end > a:
                excluded += 1
            pending = None
    return result, excluded


def report(path):
    data = (path/'app.log').read_bytes()
    result = {'all': summarize(parse(data.decode('utf-8', 'replace').splitlines())), 'intervals': {}}
    if (path/'copy-intervals.json').exists():
        bounds = json.loads((path/'copy-intervals.json').read_text())
        for name, (a, b) in bounds.items():
            lines, excluded = interval_lines(data, a, b)
            result['intervals'][name] = summarize(parse(lines))
            result['intervals'][name]['boundary_pairs_excluded'] = excluded
    return result


def sha(p):
    return hashlib.sha256(p.read_bytes()).hexdigest()


def test(rustc):
    m = json.loads((FIX/'hist.json').read_text())
    files = set(m) | {CHECKSUM}
    orig = {p: sha(ROOT/p) for p in files}
    with tempfile.TemporaryDirectory(prefix='ac101-hist-') as name:
        work = Path(name)
        for p in files:
            (work/p).parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(ROOT/p, work/p)
        cmd = [sys.executable, str(FIX/'apply.py'), str(work)]
        active = sha(work/KEEP) == m[KEEP]['after']
        if not active:
            subprocess.run(cmd, check=True)
        source = (work/KEEP).read_text()
        rec = source[source.index('#[derive(Clone, Copy)]\npub(in crate::runtime) struct PaintRec'):source.index('#[derive(Clone, Copy)]\nenum CopyKind')].replace('pub(in crate::runtime) ', '')
        helpers = source[source.index('#[derive(Clone, Copy)]\nenum CopyKind'):source.index('#[derive(Default)]\npub(in crate::runtime) struct PaintKeep')]
        code = '''#![allow(dead_code)]
#[derive(Clone,Copy)] struct NodeId(u64);
''' + rec + helpers + '''
fn main() {
    let mut cases=0;
    for old in 0..128 {for len in 0..1025 {for t in [16,32,64] {
        let mut want=0;let mut pos=old;
        while pos<old+len {let next=(old+len).min((pos/128+1)*128);let width=next-pos;if width>=t {want+=width;}pos=next;}
        assert_eq!(aligned_share(old,len,t),want);cases+=1;
    }}}
    println!("{} exact aligned-page count cases",cases);
    let mut m=CopyMetrics::default();m.begin(true);
    let r=PaintRec { inst:[2,7], hits:[4,7], wheel:[5,9], overlay:[1,3], help:[0,1], drop:[4,4], pages:[1,2], glyphs:[7,19], ..Default::default() };
    m.record(CopyKind::Same,127,129,r,100);m.record(CopyKind::Same,0,1,r,150);
    m.record(CopyKind::ShiftVisible,30,31,r,200);m.record(CopyKind::ShiftOffscreen,90,90,r,300);
    m.decide_calls=4;m.decide_ns=1000;m.report(7,512,true,true,251);
}
'''
        (work/'test.rs').write_text(code)
        exe = work/'test'
        subprocess.run([rustc, '--edition=2024', str(work/'test.rs'), '-O', '-o', str(exe)], check=True)
        run = subprocess.run([str(exe)], capture_output=True, text=True, check=True)
        print(run.stdout.strip());print(run.stderr.strip())
        rows = parse(run.stderr.splitlines());r = rows[0]
        assert r['kinds']['same']['aligned_share'] == [128,128,128]
        assert r['kinds']['same']['hist_calls'][0] == 1 and r['kinds']['same']['hist_nodes'][-1] == 129
        assert r['kinds']['visible']['aligned_share'] == [31,0,0]
        assert r['kinds']['offscreen']['aligned_share'] == [90,90,0]
        data = run.stderr.encode(); assert len(interval_lines(data,0,len(data))[0]) == 2
        assert interval_lines(data,1,len(data))[1] == 1
        try:
            parse(run.stderr.splitlines()[:-1]);raise RuntimeError('missing histogram accepted')
        except AssertionError: pass
        after = {p: sha(work/p) for p in files}
        subprocess.run(cmd+['--reverse'],check=True)
        before = {p:sha(work/p) for p in files}
        subprocess.run(cmd,check=True);assert all(sha(work/p)==v for p,v in after.items())
        subprocess.run(cmd+['--reverse'],check=True);assert all(sha(work/p)==v for p,v in before.items())
        bad=work/KEEP;good=bad.read_bytes();bad.write_bytes(good+b'\n');changed={p:sha(work/p) for p in files}
        assert subprocess.run(cmd,capture_output=True).returncode!=0 and all(sha(work/p)==v for p,v in changed.items())
        assert all(sha(ROOT/p)==v for p,v in orig.items())
    print('Exact extraction, histogram totals, interval pairing, reversible patch, tamper rejection PASS')


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('path',type=Path,nargs='?');p.add_argument('--rustc',default='rustc');args=p.parse_args()
    if args.path:print(json.dumps(report(args.path),indent=2))
    else:test(args.rustc)


if __name__=='__main__':main()
