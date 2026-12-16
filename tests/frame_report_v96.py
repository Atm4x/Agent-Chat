"""Matched-probe report with append and physical scroll intervals kept separate."""
import argparse,json,statistics
from pathlib import Path
from frame_report_v95 import summary,STAGES
STAGES.extend(['FlattenWalk','FlattenFinish','FinalizeRetire','FinalizeMemo','FinalizePrune','FinalizeFlags','FinalizeModal','FinalizeLists','FinalizeLive','FinalizeFocus','FinalizeLoops'])

def envelope(p):
    p=Path(p);meta=json.loads((p/'measurement.json').read_text());rows=list(map(json.loads,(p/'frames.jsonl').read_text().splitlines()))
    values=[]
    for r in rows:
        if not (meta['start_exclusive']<r['seq']<=meta['end_inclusive'] and r['complete'] and r['outcome']=='drawn' and 'View' in r['phases']):continue
        phases=r['phases']
        if all(x in phases for x in ('FinalizePrune','FinalizeLive')):
            total=sum(phases[x]['inclusive_ns'] for x in ('FinalizePrune','FinalizeLive'))
            assert total<=phases['ApplyFinalize']['inclusive_ns'],(p,r['seq'],'envelope containment')
            values.append(total/1e6)
    return {'n':len(values),'median_ms':statistics.median(values) if values else None}

def scroll(p):
    p=Path(p); meta=json.loads((p/'scroll.json').read_text()); rows=list(map(json.loads,(p/'frames.jsonl').read_text().splitlines()))
    chosen=[r for r in rows if meta['start_exclusive']<r['seq']<=meta['end_inclusive'] and r['complete'] and r['outcome']=='drawn']
    assert chosen,(p,'no drawn scroll frames')
    out={'samples':len(chosen),'stages':{}}
    for name in STAGES:
        v=[r['phases'][name] for r in chosen if name in r['phases']]
        if v:out['stages'][name]={'n':len(v),'inclusive_median_ms':statistics.median(x['inclusive_ns']/1e6 for x in v),'self_median_ms':statistics.median(x['self_ns']/1e6 for x in v),'calls':sum(x['calls'] for x in v)}
    return out

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('paths',nargs='+');a=p.parse_args()
    result=[]
    for name in a.paths:
        path=Path(name);row=summary(path);row['candidate']=json.loads((path/'measurement.json').read_text())['candidate'];row['scroll']=scroll(path);row['prune_live_envelope']=envelope(path);result.append(row)
    comparison={}
    for name in ('Redraw','Commit','CommitFlatten','ApplyFinalize','FinalizePrune','FinalizeLive'):
        for workload in ('append','scroll'):
            vals=[]
            for arm in ('0','1'):
                group=[r['scroll']['stages'] if workload=='scroll' else r['stages'] for r in result if r['candidate']==arm]
                vals.append([s[name]['inclusive_median_ms'] for s in group if name in s])
            if all(vals):
                a,b=map(statistics.mean,vals)
                comparison[f'{workload}/{name}']={'reference_run_medians':vals[0],'candidate_run_medians':vals[1],'reference_mean_ms':a,'candidate_mean_ms':b,'change_percent':100*(b/a-1) if a else None}
    print(json.dumps({'runs':result,'comparison':comparison},indent=2))
if __name__=='__main__':main()
