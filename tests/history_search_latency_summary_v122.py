"""Summarize v122's pixel-bracket and nested UI/SQLite phase telemetry."""
import argparse
import csv
import json
from pathlib import Path
import statistics

NAMES=('search_query','availability','read_page','projection','timeline','presentation','initial_refresh','detail_refresh')
PHASES=('Runtime','View','Commit','Layout','Text','Paint','Encode','Present')

def arm(directory, cohort, version):
    r=json.loads((directory/'result.json').read_text())
    frames=[json.loads(line) for line in (directory/'frames.jsonl').read_text().splitlines()]
    for t in r['operations']:
        k=t['kind'];v=r[k+'_visible'];start=v['wall_click_ns'];end=v['wall_visible_upper_ns']
        drawn=[f for f in frames if start<=f['wall_end_ns']<=end and f['outcome']=='drawn' and f['complete']]
        yield dict(cohort=cohort,arm=directory.name,version=version,mode=r['mode'],placement=r['placement'],operation=k,
                   binary_sha256=r['sha256'],lower_ms=v['lower_ms'],upper_ms=v['upper_ms'],
                   input_wait_ms=(t['wall_start_ns']-start)/1e6,handler_ms=t['elapsed_ns']/1e6,
                   post_handler_ms=(end-t['wall_end_ns'])/1e6,drawn_frames=len(drawn),
                   **{n+'_ms':sum(p['elapsed_ns'] for p in t['parts'] if p['name']==n)/1e6 for n in NAMES},
                   **{n+'_self_ms':sum(f['phases'].get(n,{}).get('self_ns',0) for f in drawn)/1e6 for n in PHASES})

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('evidence',type=Path);args=p.parse_args();dest=args.evidence
    rows=[]
    for cohort in ('overlap','disjoint','instant-overlap','instant-disjoint','paired-disjoint'):
        for path in sorted((dest/cohort).glob('*/result.json')):
            version=path.parent.name.split('-')[-1] if cohort=='paired-disjoint' else 'candidate' if cohort.startswith('instant-') else 'baseline'
            rows.extend(arm(path.parent,cohort,version))
    with (dest/'summary.csv').open('w',newline='') as f:
        writer=csv.DictWriter(f,fieldnames=list(rows[0]));writer.writeheader();writer.writerows(rows)
    groups={}
    for row in rows:
        key=(row['cohort'],row['version'],row['mode'],row['placement'],row['operation']);groups.setdefault(key,[]).append(row)
    means=[]
    for key,rs in groups.items():
        means.append(dict(zip(('cohort','version','mode','placement','operation'),key),samples=len(rs),**{k:statistics.mean(r[k] for r in rs) for k,v in rs[0].items() if isinstance(v,(int,float))}))
    (dest/'summary.json').write_text(json.dumps(means,indent=2))
    for m in means:
        print(m['cohort'],m['version'],m['mode'],m['operation'],f"upper {m['upper_ms']:.2f} ms; handler {m['handler_ms']:.2f}; post {m['post_handler_ms']:.2f}; frames {m['drawn_frames']:.1f}; CPU encode {m['Encode_self_ms']:.2f}")

if __name__=='__main__':main()
