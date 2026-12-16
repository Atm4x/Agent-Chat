"""Summarize Rune's existing opt-in keep diagnostic, never used for comparative timing.

Counts are paint invocations, not event counts or unique nodes. `as they were` is
only a local pre-scan reason, not a proof a subtree is copyable. A global-off log
can occur without a matching per-node record when recording is disabled.
"""
import argparse
import collections
import json
from pathlib import Path
import re

RECORD=re.compile(r'rune: paint keep: (\d+) of (\d+) nodes copied \(on: (true|false); unfit (\d+), new (\d+), moved (\d+), rebuilt (\d+), rows (\d+), as they were (\d+)\)')
OFF=re.compile(r'rune: paint keep off: raise (true|false), text flights (\d+), flying (\d+), rank (true|false)')
REASONS=('unfit','new','moved','rebuilt','rows','locally_unchanged')

def report(log):
    groups={k:collections.Counter() for k in ('on','off_recorded')}
    global_off=collections.Counter();records=[]
    for line in log.splitlines():
        if m:=RECORD.search(line):
            copied,total,on,*reasons=m.groups();copied,total=int(copied),int(total);reasons=list(map(int,reasons))
            assert 0<=copied<=total
            if on=='true':assert sum(reasons)==total,(line,sum(reasons))
            else:assert not any(reasons),(line,reasons)
            k='on' if on=='true' else 'off_recorded';g=groups[k];g.update({'paints':1,'nodes':total,'copied':copied,**dict(zip(REASONS,reasons))})
            records.append(dict(copied=copied,total=total,on=on=='true',**dict(zip(REASONS,reasons))))
        elif m:=OFF.search(line):
            raise_,text_flights,flying,rank=m.groups();global_off.update({'paints':1,'raise':raise_=='true','text_flights':int(text_flights)>0,'flying':int(flying)>0,'rank':rank=='true'})
    assert records or global_off,'no paint keep diagnostics'
    data={}
    for k,g in groups.items():
        data[k]=dict(g)
        data[k]['copied_pct']=100*g['copied']/g['nodes'] if g['nodes'] else None
    return {'groups':data,'global_off':dict(global_off),'records':records}

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('log',type=Path);a=p.parse_args();print(json.dumps(report(a.log.read_text()),indent=2))

if __name__=='__main__':main()
