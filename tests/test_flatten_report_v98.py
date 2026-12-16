"""Exercise the two-binary report on temporary synthetic provenance, not new benchmarks."""
import json
from pathlib import Path
import shutil
import tempfile
from run_flatten_v98 import summarize

ROOT=Path(__file__).resolve().parents[1]

def main():
    with tempfile.TemporaryDirectory() as d:
        for workload,source in [('append','projection-abba'),('reorder','reorder-baab')]:
            paths=[]
            for p in sorted((ROOT/'evidence/v97'/source).glob('[1-4]-*')):
                dst=Path(d,workload,p.name);shutil.copytree(p,dst);paths.append(dst)
                arm=p.name[-1]
                (dst/'provenance.json').write_text(json.dumps({'arm':arm,'binary_sha256':arm*64,'variant':'synthetic-report-fixture'}))
                if workload=='append':
                    for name in ['measurement.json','scroll.json']:
                        q=dst/name;m=json.loads(q.read_text())
                        m.update(start_counters={'user_ticks':1,'system_ticks':2,'ticks_per_second':100,'cgroup_cpu':{'usage_usec':1},'monotonic_ns':1},
                                 end_counters={'user_ticks':201,'system_ticks':102,'ticks_per_second':100,'cgroup_cpu':{'usage_usec':3000001},'monotonic_ns':3000000001})
                        q.write_text(json.dumps(m))
            r=summarize(paths,workload)
            assert len(r['runs'])==4 and len(r['pixels'])>=9
            for row in r['runs']:
                for name in (['append','wheel'] if workload=='append' else ['reorder']):
                    v=row[name]
                    assert abs(v['stage_costs']['Redraw']['inclusive_ms_per_event']-v['drawn']['sum_ms_per_event'])<1e-8
            print('PASS synthetic report replay',workload,len(r['comparison']),'metrics',len(r['pixels']),'image comparisons')
            for p in paths:
                f=p/'provenance.json';m=json.loads(f.read_text());m['binary_sha256']='A'*64;f.write_text(json.dumps(m))
            try:summarize(paths,workload)
            except AssertionError:print('PASS identical-hash rejection',workload)
            else:raise AssertionError(workload)

if __name__=='__main__':main()
