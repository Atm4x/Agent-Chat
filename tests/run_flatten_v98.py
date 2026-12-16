"""Compare exact production and optional Flatten binaries, with identical frame probes."""
import argparse
import hashlib
import json
import os
import statistics
import subprocess
import sys
import time
from pathlib import Path
from frame_acceptance_v97 import run, compare, pixels, interval
from PIL import Image, ImageChops

ROOT = Path(__file__).resolve().parents[1]


def cpu(meta, events):
    a, b = meta['start_counters'], meta['end_counters']
    hz = a['ticks_per_second']
    assert hz == b['ticks_per_second'] and b['monotonic_ns'] > a['monotonic_ns']
    assert b['user_ticks'] >= a['user_ticks'] and b['system_ticks'] >= a['system_ticks']
    return {'cpu_ms_per_event':1000*((b['user_ticks']-a['user_ticks'])+(b['system_ticks']-a['system_ticks']))/(hz*events),
            'cgroup_cpu_delta':{k:b['cgroup_cpu'][k]-v for k,v in a['cgroup_cpu'].items()}}


def comparison(rows, getter):
    vals = [[getter(r) for r in rows if r['provenance']['arm'] == arm] for arm in 'AB']
    assert len(vals[0]) == len(vals[1]) >= 2
    a, b = map(statistics.mean, vals)
    return {'a':vals[0], 'b':vals[1], 'mean_a':a, 'mean_b':b, 'delta_pct':100*(b/a-1) if a else None,
            'all_b_below_all_a':max(vals[1]) < min(vals[0])}


def stage_costs(rows, start, end, events):
    costs={}
    for r in rows:
        if not (start < r['seq'] <= end and r['complete'] and r['outcome']=='drawn'):
            continue
        for name, stage in r['phases'].items():
            c=costs.setdefault(name,{'calls':0,'inclusive_ns':0,'self_ns':0})
            for k in c:c[k]+=stage[k]
    assert sum(v['self_ns'] for v in costs.values()) == costs['Redraw']['inclusive_ns'], 'drawn interval exclusive accounting'
    return {name:{'calls':v['calls'],'inclusive_ms_per_event':v['inclusive_ns']/(1e6*events),'self_ms_per_event':v['self_ns']/(1e6*events)} for name,v in costs.items()}


def load_append(path):
    r = run(path)
    rows=list(map(json.loads,(path/'frames.jsonl').read_text().splitlines()))
    for key,meta in [('append',r['measurement']),('wheel',json.loads((path/'scroll.json').read_text()))]:
        events=r[key]['events']
        r[key].update(cpu(meta,events))
        r[key]['stage_costs']=stage_costs(rows,meta['start_exclusive'],meta['end_inclusive'],events)
    return r


def load_reorder(path):
    meta = json.loads((path/'reorder.json').read_text())
    prov = json.loads((path/'provenance.json').read_text())
    assert meta['candidate'] == ('1' if prov['arm']=='B' else '0')
    rows = list(map(json.loads, (path/'frames.jsonl').read_text().splitlines()))
    for r in rows:
        if r['complete']:
            assert sum(v['self_ns'] for v in r['phases'].values()) == r['phases']['Redraw']['inclusive_ns'], (path,r['seq'])
    data = interval(rows, meta['start_exclusive'], meta['end_inclusive'], meta['events'])
    data.update(cpu(meta, meta['events']))
    data['stage_costs']=stage_costs(rows,meta['start_exclusive'],meta['end_inclusive'],meta['events'])
    return {'provenance':prov, 'measurement':meta, 'reorder':data}


def summarize(paths, workload):
    rows = [(load_append if workload=='append' else load_reorder)(p) for p in paths]
    hashes = [{r['provenance']['binary_sha256'] for r in rows if r['provenance']['arm']==arm} for arm in 'AB']
    assert all(len(s)==1 for s in hashes) and hashes[0]!=hashes[1], hashes
    assert len({tuple(r['measurement']['window']) for r in rows})==1
    if workload=='append':
        assert len({(r['measurement']['arrivals'],r['measurement']['initial_messages']) for r in rows})==1
        results=compare(rows)
        images=pixels(paths)
    else:
        assert len({r['measurement']['events'] for r in rows})==1
        results={}
        for kind in ('active','complete','drawn'):
            for key in ('count','median_ms','p95_ms','sum_ms_per_event'):
                results[f'reorder/{kind}/{key}']=comparison(rows,lambda r:r['reorder'][kind][key])
        images=[]
        for path in paths[1:]:
            for name in ('before.png','reversed.png','after.png'):
                a=Image.open(paths[0]/name).convert('RGB'); b=Image.open(path/name).convert('RGB')
                assert a.size==b.size
                diff=ImageChops.difference(a,b)
                images.append({'reference':str(paths[0]),'other':str(path),'file':name,'full_bbox':diff.getbbox(),'content_bbox':diff.crop((430,260,1220,800)).getbbox()})
    for w in (('append','wheel') if workload=='append' else ('reorder',)):
        results[f'{w}/cpu_ms_per_event']=comparison(rows,lambda r:r[w]['cpu_ms_per_event'])
        names=sorted(set.union(*(set(r[w]['stage_costs']) for r in rows)))
        for name in names:
            for key in ('calls','inclusive_ms_per_event','self_ms_per_event'):
                results[f'{w}/all_drawn_stage/{name}/{key}']=comparison(rows,lambda r:r[w]['stage_costs'].get(name,{}).get(key,0))
    return {'runs':rows,'comparison':results,'pixels':images}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--reference',type=Path,required=True);p.add_argument('--candidate',type=Path,required=True)
    p.add_argument('--evidence',type=Path,required=True);p.add_argument('--workload',choices=['append','reorder'],required=True)
    p.add_argument('--order',choices=['ABBA','BAAB'],default='ABBA');a=p.parse_args()
    bins={'A':a.reference.resolve(),'B':a.candidate.resolve()}
    hashes={k:hashlib.sha256(v.read_bytes()).hexdigest() for k,v in bins.items()}
    assert hashes['A']!=hashes['B']
    dest=a.evidence.resolve();dest.mkdir(parents=True,exist_ok=False)
    paths=[]
    for i,arm in enumerate(a.order):
        d=dest/f'{i+1}-{arm}';d.mkdir();paths.append(d)
        env=dict(os.environ,AC96_PROJECTION='1' if arm=='B' else '0')
        if a.workload=='append':
            env.update(AC96_BIN=str(bins[arm]),AC96_EVIDENCE=str(d),AC96_SEED='24',AC96_ARRIVALS='24')
            script='frame_stages_v98.py'
        else:
            env.update(AC97_BIN=str(bins[arm]),AC97_EVIDENCE=str(d),AC97_REORDERS='16')
            script='frame_reorder_v97.py'
        start=time.monotonic()
        with (d/'native.log').open('w') as log:
            subprocess.run([sys.executable,str(ROOT/'tests'/script)],cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,check=True)
        assert hashlib.sha256(bins[arm].read_bytes()).hexdigest()==hashes[arm]
        (d/'provenance.json').write_text(json.dumps({'binary_sha256':hashes[arm],'arm':arm,'elapsed_s':time.monotonic()-start,'variant':'production' if arm=='A' else 'flatten-candidate'},indent=2))
        print('PASS',d,flush=True)
    (dest/'summary.json').write_text(json.dumps(summarize(paths,a.workload),indent=2))


if __name__=='__main__':main()
