"""Capture and verify matched 48-stage paint profiles, preserving all frames and timings."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time
from frame_report_v96 import STAGES
from run_flatten_v98 import load_append,load_reorder,summarize

ROOT=Path(__file__).resolve().parents[1]
PAINT=['PaintPrepare','PaintKeepSwap','PaintKeepPrepare','PaintKeepMap','PaintKeepScan','PaintWalk','PaintFinish','PaintKeepFinish']
STAGES.extend(s for s in PAINT if s not in STAGES)


def verify(path):
    n=0
    for r in map(json.loads,(path/'frames.jsonl').read_text().splitlines()):
        if not r['complete']:continue
        p=r['phases'];assert sum(v['self_ns'] for v in p.values())==p['Redraw']['inclusive_ns'],(path,r['seq'],'balance')
        if 'PaintPrepare' not in p:
            assert all(s not in p for s in PAINT),(path,r['seq'],'paint probe missing prepare')
            continue
        n+=1
        assert all(s in p for s in ('Paint','PaintKeepSwap','PaintKeepPrepare','PaintWalk','PaintFinish','PaintKeepFinish')),(path,r['seq'],'paint scope missing')
        for parent,children in [('Paint',['PaintPrepare','PaintWalk','PaintFinish']),('PaintPrepare',['PaintKeepSwap','PaintKeepPrepare']),('PaintKeepPrepare',['PaintKeepMap','PaintKeepScan']),('PaintFinish',['PaintKeepFinish'])]:
            assert sum(p[c]['inclusive_ns'] for c in children if c in p)<=p[parent]['inclusive_ns'],(path,r['seq'],parent,'containment')
            assert all(p[c]['calls']<=p[parent]['calls'] for c in children if c in p),(path,r['seq'],parent,'calls')
        assert len({p[s]['calls'] for s in ('PaintPrepare','PaintWalk','PaintFinish','PaintKeepSwap','PaintKeepPrepare','PaintKeepFinish')})==1,(path,r['seq'],'paired scopes')
    assert n>0,(path,'no 48-stage paint records')
    return n


def capture(binary,path,workload,arm):
    binary=binary.resolve();path=path.resolve();path.mkdir(parents=True,exist_ok=False)
    sha=hashlib.sha256(binary.read_bytes()).hexdigest()
    env=dict(os.environ,AC96_PROJECTION='1' if arm=='B' else '0')
    for key in ('RUNE_PAINT_KEEP','RUNE_PAINT_KEEP_LOG','RUNE_PAINT_KEEP_STRICT'):
        env.pop(key,None)
    if workload=='append':
        env.update(AC96_BIN=str(binary),AC96_EVIDENCE=str(path),AC96_SEED='24',AC96_ARRIVALS='24');script='frame_stages_v98.py'
    else:
        env.update(AC97_BIN=str(binary),AC97_EVIDENCE=str(path),AC97_REORDERS='16');script='frame_reorder_v97.py'
    start=time.monotonic()
    with (path/'native.log').open('w') as log:
        subprocess.run([sys.executable,str(ROOT/'tests'/script)],cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,check=True)
    assert hashlib.sha256(binary.read_bytes()).hexdigest()==sha
    (path/'provenance.json').write_text(json.dumps({'binary_sha256':sha,'arm':arm,'elapsed_s':time.monotonic()-start,'variant':'paint-probe-reference' if arm=='A' else 'paint-topology-candidate'},indent=2))
    print('PASS',path,'paint records',verify(path),flush=True)


def report(paths,workload):
    rows=[]
    for p in paths:
        n=verify(p);r=(load_append if workload=='append' else load_reorder)(p);r['verified_paint_records']=n;rows.append(r)
    costs={}
    for w in (['append','wheel'] if workload=='append' else ['reorder']):
        costs[w]={}
        for stage in ['Redraw','Paint',*PAINT]:
            costs[w][stage]={}
            for k in ('inclusive_ms_per_event','self_ms_per_event','calls'):
                for arm in 'AB':
                    vals=[r[w]['stage_costs'].get(stage,{}).get(k,0) for r in rows if r['provenance']['arm']==arm]
                    if vals:costs[w][stage][k+'_'+arm]=statistics.mean(vals)
    result={'runs':rows,'paint_costs':costs}
    if {r['provenance']['arm'] for r in rows}=={'A','B'}:
        result['comparison']=summarize(paths,workload)['comparison'];result['pixels']=summarize(paths,workload)['pixels']
    return result


def main():
    p=argparse.ArgumentParser(description=__doc__);sub=p.add_subparsers(dest='command',required=True)
    c=sub.add_parser('capture');c.add_argument('--binary',type=Path,required=True);c.add_argument('--path',type=Path,required=True);c.add_argument('--workload',choices=['append','reorder'],required=True);c.add_argument('--arm',choices=['A','B'],default='A')
    a=sub.add_parser('abba');a.add_argument('--reference',type=Path,required=True);a.add_argument('--candidate',type=Path,required=True);a.add_argument('--evidence',type=Path,required=True);a.add_argument('--workload',choices=['append','reorder'],required=True);a.add_argument('--order',choices=['ABBA','BAAB'],default='ABBA')
    r=sub.add_parser('report');r.add_argument('--workload',choices=['append','reorder'],required=True);r.add_argument('paths',nargs='+',type=Path)
    args=p.parse_args()
    if args.command=='capture':capture(args.binary,args.path,args.workload,args.arm)
    elif args.command=='report':print(json.dumps(report(args.paths,args.workload),indent=2))
    else:
        bins={'A':args.reference,'B':args.candidate};assert hashlib.sha256(bins['A'].read_bytes()).digest()!=hashlib.sha256(bins['B'].read_bytes()).digest()
        args.evidence.mkdir(parents=True,exist_ok=False);paths=[]
        for i,arm in enumerate(args.order):
            path=args.evidence/f'{i+1}-{arm}';capture(bins[arm],path,args.workload,arm);paths.append(path)
        (args.evidence/'summary.json').write_text(json.dumps(report(paths,args.workload),indent=2))


if __name__=='__main__':main()
