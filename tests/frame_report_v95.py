"""Summarize complete redraws with inclusive and own time, including commit subphases."""
import argparse,json,statistics
from pathlib import Path

STAGES=['Redraw','Runtime','View','ViewTimeline','Commit','CommitFlatten','CommitPlace','CommitTextFinish','Layout','Text','Apply','ApplyPrepare','ApplyDiff','ApplyFinalize','Paint','Encode']

def summary(p):
    p=Path(p);meta=json.loads((p/'measurement.json').read_text());rows=list(map(json.loads,(p/'frames.jsonl').read_text().splitlines()))
    for r in rows:
        if not r['complete']:continue
        stages=r['phases']
        assert sum(v['self_ns'] for v in stages.values())==stages['Redraw']['inclusive_ns'],(p,r['seq'],'exclusive accounting')
        if 'ApplyPrepare' in stages:
            parts=['ApplyPrepare','ApplyDiff','ApplyFinalize']
            assert all(x in stages for x in parts),(p,r['seq'],'missing Apply subphase')
            assert sum(stages[x]['inclusive_ns'] for x in parts)<=stages['Apply']['inclusive_ns'],(p,r['seq'],'Apply containment')
            assert len({stages[x]['calls'] for x in parts})==1,(p,r['seq'],'unpaired Apply scopes')
    chosen=[r for r in rows if meta['start_exclusive']<r['seq']<=meta['end_inclusive'] and r['complete'] and r['outcome']=='drawn' and 'View' in r['phases']]
    assert len(chosen)>=10,(p,len(chosen))
    out={'path':str(p),'samples':len(chosen),'complete':sum(r['complete'] for r in rows),'total':len(rows),'memory':{k:meta.get(k) for k in ['initial_memory','final_memory']},'stages':{}}
    for name in STAGES:
        v=[r['phases'][name] for r in chosen if name in r['phases']]
        if not v:continue
        self_values=[x['self_ns']/1e6 for x in v];incl=[x['inclusive_ns']/1e6 for x in v]
        out['stages'][name]={'n':len(v),'inclusive_median_ms':statistics.median(incl),'self_median_ms':statistics.median(self_values),'inclusive_mean_ms':statistics.mean(incl),'self_mean_ms':statistics.mean(self_values),'calls':sum(x['calls'] for x in v)}
    return out

def main():
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('paths',nargs='+');args=parser.parse_args();print(json.dumps([summary(p) for p in args.paths],indent=2))
if __name__=='__main__':main()
