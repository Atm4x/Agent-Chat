"""Summarize measured complete drawn frames; reject unbalanced timing samples."""
import json, statistics, sys
from pathlib import Path

def summarize(path):
    p=Path(path);meta=json.loads((p/'measurement.json').read_text());rows=list(map(json.loads,(p/'frames.jsonl').read_text().splitlines()))
    for r in rows:
        if r['complete']:
            stages=r['phases']
            assert sum(v['self_ns'] for v in stages.values())==stages['Redraw']['inclusive_ns'],(p,r['seq'])
    selected=[r for r in rows if meta['start_exclusive']<r['seq']<=meta['end_inclusive'] and r['complete'] and r['outcome']=='drawn' and 'View' in r['phases']]
    assert len(selected)>=10
    result={'path':str(p),'samples':len(selected),'complete':sum(r['complete'] for r in rows),'total':len(rows),'stages':{}}
    for name in ['Redraw','Runtime','View','ViewKit','ViewChrome','ViewTimeline','ViewComposer','ViewRoot','Commit','Layout','Text','Paint','Encode']:
        values=[r['phases'][name] for r in selected if name in r['phases']]
        if values:
            result['stages'][name]={'n':len(values),'inclusive_median_ms':statistics.median(v['inclusive_ns'] for v in values)/1e6,'self_median_ms':statistics.median(v['self_ns'] for v in values)/1e6}
    return result
if __name__=='__main__':
    print(json.dumps([summarize(path) for path in sys.argv[1:]],indent=2))
