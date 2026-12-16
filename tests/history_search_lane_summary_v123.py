"""Summarize paired v122/v123 measurements from raw operation and frame timestamps."""
import argparse
import csv
import json
from pathlib import Path
import statistics


def read_arm(path, cohort):
    r=json.loads((path/'result.json').read_text())
    frames=[json.loads(line) for line in (path/'frames.jsonl').read_text().splitlines()]
    search=r['search_visible']; operations=r['operations']; submit=operations[0]
    async_search=submit['kind']=='search_submit'
    expected=['search_submit','search_adopt','reveal'] if async_search else ['search','reveal']
    assert [t['kind'] for t in operations]==expected
    version=path.name.split('-',1)[1]
    assert async_search==(version=='candidate')
    worker=operations[1]['search_worker'] if async_search else None
    drawn=[f['wall_end_ns'] for f in frames if f['outcome']=='drawn' and f['complete'] and submit['wall_start_ns']<=f['wall_end_ns']<=search['wall_visible_upper_ns']]
    assert drawn
    before_adopt=sum(t<operations[1]['wall_start_ns'] for t in drawn) if async_search else 0
    sql=worker['sql_ns'] if async_search else sum(p['elapsed_ns'] for p in submit['parts'] if p['name']=='search_query')
    db=r['database'];assert db['tools']==5000 and db['output_bytes']==44890000 and db['count']==(41 if cohort=='arrival-abba' else 40)
    assert db['seen']==db['latest']
    arrival=r.get('concurrent_arrival')
    if arrival:
        assert arrival['returned_before_result_capture']
        assert arrival['returned_before_adoption'] if async_search else arrival['overlap_submit_handler']
    return dict(cohort=cohort,arm=path.name,version=version,sha256=r['sha256'],first_draw_ms=(min(drawn)-search['wall_click_ns'])/1e6,
                search_lower_ms=search['lower_ms'],search_upper_ms=search['upper_ms'],submit_ms=submit['elapsed_ns']/1e6,sql_ms=sql/1e6,
                reader_ms=worker['reader_ns']/1e6 if worker else None,queue_ms=worker['queue_ns']/1e6 if worker else None,
                adopt_ms=operations[1]['elapsed_ns']/1e6 if worker else None,draws_before_adopt=before_adopt,
                reveal_upper_ms=r['reveal_visible']['upper_ms'],search_cpu_s=r['frames']['search']['process_cpu_s'],
                search_rss_mib=r['frames']['search']['end_memory_kib']['VmRSS']/1024,
                arrival_ms=arrival['elapsed_ms'] if arrival else None,seen=db['seen'],latest=db['latest'])


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('evidence',type=Path);args=p.parse_args();dest=args.evidence
    rows=[]
    for cohort in ('abba','arrival-abba'):
        arms=sorted((dest/cohort).glob('*/result.json'))
        assert len(arms)==4
        rs=[read_arm(x.parent,cohort) for x in arms]
        assert [x['version'] for x in rs]==['baseline','candidate','candidate','baseline']
        assert rs[0]['sha256']==rs[3]['sha256']!=rs[1]['sha256']==rs[2]['sha256']
        rows.extend(rs)
    with (dest/'summary.csv').open('w',newline='') as f:
        w=csv.DictWriter(f,fieldnames=list(rows[0]));w.writeheader();w.writerows(rows)
    means=[]
    for cohort in ('abba','arrival-abba'):
        for version in ('baseline','candidate'):
            rs=[r for r in rows if r['cohort']==cohort and r['version']==version]
            metrics={k:statistics.mean(r[k] for r in rs) for k,v in rs[0].items() if isinstance(v,(int,float))}
            means.append(dict(cohort=cohort,version=version,samples=len(rs),**metrics))
    (dest/'summary.json').write_text(json.dumps(means,indent=2))
    for m in means:
        print(m['cohort'],m['version'],f"first_draw={m['first_draw_ms']:.3f}ms; submit={m['submit_ms']:.3f}ms; sql={m['sql_ms']:.3f}ms; visible={m['search_upper_ms']:.3f}ms; arrival={m.get('arrival_ms','n/a')}")

if __name__=='__main__':main()
