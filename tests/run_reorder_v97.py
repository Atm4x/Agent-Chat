"""Run the reorder workload ABBA with the same binary and probes."""
import argparse, hashlib, json, os, subprocess, sys, time
from pathlib import Path
from frame_acceptance_v97 import interval
import statistics
ROOT=Path(__file__).resolve().parents[1]

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--bin',type=Path,required=True);p.add_argument('--evidence',type=Path,required=True);p.add_argument('--order',choices=['ABBA','BAAB'],default='ABBA');a=p.parse_args()
    binary=a.bin.resolve();dest=a.evidence.resolve();dest.mkdir(parents=True,exist_ok=True);digest=hashlib.sha256(binary.read_bytes()).hexdigest()
    results=[]
    for i,arm in enumerate(a.order):
        d=dest/f'{i+1}-{arm}';d.mkdir();env=dict(os.environ,AC97_BIN=str(binary),AC97_EVIDENCE=str(d),AC96_PROJECTION='1' if arm=='B' else '0')
        start=time.monotonic()
        with (d/'native.log').open('w') as log:subprocess.run([sys.executable,str(ROOT/'tests/frame_reorder_v97.py')],cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,check=True)
        meta=json.loads((d/'reorder.json').read_text());rows=list(map(json.loads,(d/'frames.jsonl').read_text().splitlines()))
        assert meta['candidate']==env['AC96_PROJECTION']
        for r in rows:
            if r['complete']:assert sum(v['self_ns'] for v in r['phases'].values())==r['phases']['Redraw']['inclusive_ns'],(d,r['seq'])
        record={'arm':arm,'binary_sha256':digest,'elapsed_s':time.monotonic()-start,'meta':meta,'interval':interval(rows,meta['start_exclusive'],meta['end_inclusive'],meta['events'])}
        if 'start_counters' in meta:
            x,y=meta['start_counters'],meta['end_counters'];hz=x['ticks_per_second'];assert hz==y['ticks_per_second']
            record['cpu_ms_per_event']=1000*((y['user_ticks']-x['user_ticks'])+(y['system_ticks']-x['system_ticks']))/(hz*meta['events'])
            record['cgroup_cpu_delta']={k:y['cgroup_cpu'][k]-v for k,v in x['cgroup_cpu'].items()}
        (d/'summary.json').write_text(json.dumps(record,indent=2));results.append(record);print('PASS',d,flush=True)
    comparisons={}
    for kind in ('active','complete','drawn'):
        for field in ('count','median_ms','p95_ms','sum_ms_per_event'):
            v=[[r['interval'][kind][field] for r in results if r['arm']==arm] for arm in ('A','B')];x,y=map(statistics.mean,v);comparisons[f'{kind}/{field}']={'a':v[0],'b':v[1],'mean_a':x,'mean_b':y,'delta_pct':100*(y/x-1) if x else None}
    if all('cpu_ms_per_event' in r for r in results):
        v=[[r['cpu_ms_per_event'] for r in results if r['arm']==arm] for arm in ('A','B')];x,y=map(statistics.mean,v);comparisons['process_cpu_ms_per_event']={'a':v[0],'b':v[1],'mean_a':x,'mean_b':y,'delta_pct':100*(y/x-1) if x else None}
    (dest/'summary.json').write_text(json.dumps({'runs':results,'comparison':comparisons},indent=2))

if __name__=='__main__': main()
