"""Aggregate matched native runs; retain the complete-frame and event-normalized metrics."""
import argparse
import json
import statistics
from pathlib import Path
from PIL import Image, ImageChops
from frame_report_v96 import summary, scroll, envelope


def percentile(values, p):
    s = sorted(values)
    x = (len(s) - 1) * p
    i = int(x)
    return s[i] if i == len(s) - 1 else s[i] + (s[i + 1] - s[i]) * (x - i)


def interval(rows, start, end, work):
    window = [r for r in rows if start < r['seq'] <= end]
    assert window and work > 0
    assert len({r['seq'] for r in window}) == len(window)
    complete = [r for r in window if r['complete']]
    drawn = [r for r in complete if r['outcome'] == 'drawn']
    active = [r for r in drawn if 'View' in r['phases']]
    assert drawn and complete
    def aggregate(records):
        return {
            'count': len(records),
            'median_ms': statistics.median(r['phases']['Redraw']['inclusive_ns'] for r in records) / 1e6 if records else None,
            'p95_ms': percentile([r['phases']['Redraw']['inclusive_ns'] / 1e6 for r in records], .95) if records else None,
            'sum_ms': sum(r['phases']['Redraw']['inclusive_ns'] for r in records) / 1e6,
            'sum_ms_per_event': sum(r['phases']['Redraw']['inclusive_ns'] for r in records) / (1e6 * work),
        }
    return {
        'events': work,
        'records': len(window),
        'incomplete': len(window) - len(complete),
        'drawn': aggregate(drawn),
        'complete': aggregate(complete),
        'active': aggregate(active),
        'phase_calls': {name: sum(r['phases'].get(name, {}).get('calls', 0) for r in complete) for name in sorted({s for r in complete for s in r['phases']})},
    }


def run(path):
    meta = json.loads((path / 'measurement.json').read_text())
    sc = json.loads((path / 'scroll.json').read_text())
    prov = json.loads((path / 'provenance.json').read_text())
    rows = list(map(json.loads, (path / 'frames.jsonl').read_text().splitlines()))
    assert meta['candidate'] == ('1' if prov['arm'] == 'B' else '0')
    assert sc['wheel_events'] == 36
    assert meta['final_messages'] - meta['initial_messages'] == meta['arrivals']
    base = summary(path)
    base.update({'scroll': scroll(path), 'prune_live_envelope': envelope(path), 'provenance': prov, 'measurement': meta,
                 'append': interval(rows, meta['start_exclusive'], meta['end_inclusive'], meta['arrivals']),
                 'wheel': interval(rows, sc['start_exclusive'], sc['end_inclusive'], sc['wheel_events'])})
    return base


def compare(rows):
    arms = [[r for r in rows if r['provenance']['arm'] == arm] for arm in ('A', 'B')]
    assert len(arms[0]) >= 2 and len(arms[0]) == len(arms[1])
    out = {}
    def add(key, get):
        vals = [[get(r) for r in arm] for arm in arms]
        if any(v is None for seq in vals for v in seq):
            return
        a, b = map(statistics.mean, vals)
        out[key] = {'a': vals[0], 'b': vals[1], 'mean_a': a, 'mean_b': b, 'delta_pct': 100 * (b/a-1) if a else None,
                    'all_b_below_all_a': max(vals[1]) < min(vals[0]), 'all_b_above_all_a': min(vals[1]) > max(vals[0])}
    for w in ('append', 'wheel'):
        for kind in ('active', 'drawn', 'complete'):
            for k in ('count', 'median_ms', 'p95_ms', 'sum_ms_per_event'):
                add(f'{w}/{kind}/{k}', lambda r: r[w][kind][k])
        add(f'{w}/incomplete', lambda r: r[w]['incomplete'])
    for w in ('stages', 'scroll'):
        get = (lambda r: r['stages']) if w == 'stages' else (lambda r: r['scroll']['stages'])
        names = sorted(set.intersection(*(set(get(r)) for r in rows)))
        for name in names:
            for k in ('inclusive_median_ms', 'self_median_ms'):
                add(f'{w}/{name}/{k}', lambda r: get(r)[name][k])
    add('append/prune_live_envelope_ms', lambda r: r['prune_live_envelope']['median_ms'])
    for p in ('initial_memory', 'final_memory'):
        for k in ('VmRSS_kib', 'RssAnon_kib', 'RssFile_kib', 'VmHWM_kib'):
            add(f'memory/{p}/{k}', lambda r: r['measurement'][p][k])
    return out


def pixels(paths):
    # Fixed content crop, excludes timestamps in this exact fixture. Also retain full-window bbox.
    ref = paths[0]
    out = []
    for other in paths[1:]:
        for name in ('before.png', 'after.png', 'scrolled-up.png', 'scrolled.png'):
            a = Image.open(ref / name).convert('RGB')
            b = Image.open(other / name).convert('RGB')
            assert a.size == b.size
            d = ImageChops.difference(a, b)
            c = d.crop((430, 330, 1220, 778))
            out.append({'reference': str(ref), 'other': str(other), 'file': name, 'full_bbox': d.getbbox(), 'content_bbox': c.getbbox()})
    return out


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('paths', nargs='+', type=Path)
    a = p.parse_args()
    rows = [run(x) for x in a.paths]
    assert len({r['provenance']['binary_sha256'] for r in rows}) == 1
    assert len({(r['measurement']['arrivals'], r['measurement']['initial_messages'], tuple(r['measurement']['window'])) for r in rows}) == 1
    print(json.dumps({'runs': rows, 'comparison': compare(rows), 'pixels': pixels(a.paths)}, indent=2))


if __name__ == '__main__':
    main()
