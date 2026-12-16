"""Validate observational shadow counters and aggregate disjoint event-log intervals.
No timing claims; the observer allocates and compares state at each recorded node.
"""
import argparse,json,re,unittest
from pathlib import Path
REASON_NAMES=['proposed','inside_proposal','missing_root_witness','no_clip_change','other_input_change','remaining_shift_gate','visible_plan','unsupported_root','missing_descendant_witness','unsupported_descendant']
MISMATCH_NAMES=['incoming_clips','local_operator','outgoing_clips','other_incoming_or_origin','other_outgoing_or_origin','drawn_scale_seen','output_or_keep','future_keys','shift_bounds_flags']
PATTERN=re.compile(rb'^rune: clip shadow: reasons=(\[[\d, ]+\]) mismatch=(\[[\d, ]+\]) roots=(\d+) rows=(\d+) verified=(\d+) pass=(\d+) incomplete=(\d+) local_pass=(\d+) local_hard=(\d+) witness_size=(\d+) witness_cap_bytes=(\d+)$')

def parse(line):
 m=PATTERN.fullmatch(line)
 if not m:raise ValueError(f'invalid shadow record: {line[:100]!r}')
 reasons,fail=map(json.loads,m.groups()[:2]);roots,rows,verified,passed,incomplete,local_pass,local_hard,size,cap=map(int,m.groups()[2:])
 assert len(reasons)==10 and len(fail)==9
 assert roots==reasons[0] and rows>=roots and verified<=rows and passed+incomplete<=roots
 checked=roots-incomplete
 assert checked<=verified and all(v<=checked-passed for v in fail) and sum(fail)>=checked-passed
 assert size>0 and cap%size==0
 if incomplete==0:assert verified==rows
 return {'reasons':reasons,'mismatches':fail,'roots':roots,'rows':rows,'verified':verified,'pass':passed,'incomplete':incomplete,'local_pass':local_pass,'local_hard':local_hard,'witness_size':size,'witness_cap_bytes':cap}

def records(log,lo,hi):
 assert 0<=lo<=hi<=len(log)
 # Only whole lines contained in the byte interval. Partial first/last record is never counted.
 if lo and log[lo-1:lo]!=b'\n':
    at=log.find(b'\n',lo,hi);lo=hi if at<0 else at+1
 if hi>lo and log[hi-1:hi]!=b'\n':hi=log.rfind(b'\n',lo,hi)+1 if b'\n' in log[lo:hi] else lo
 return [parse(line) for line in log[lo:hi].splitlines() if line.startswith(b'rune: clip shadow:')]

def summarize(rows):
 assert rows,'no complete shadow records'
 result={'frames':len(rows),'reasons':dict(zip(REASON_NAMES,[sum(r['reasons'][i] for r in rows) for i in range(10)])),'mismatches':dict(zip(MISMATCH_NAMES,[sum(r['mismatches'][i] for r in rows) for i in range(9)]))}
 for key in ('roots','rows','verified','pass','incomplete','local_pass','local_hard'):result[key]=sum(r[key] for r in rows)
 result['checked']=result['roots']-result['incomplete'];result['failed']=result['checked']-result['pass'];result['first_base_mismatch_visits']=sum(result['reasons'].values())
 assert len({r['witness_size'] for r in rows})==1
 result['witness_size']=rows[0]['witness_size'];result['peak_witness_capacity_bytes']=max(r['witness_cap_bytes'] for r in rows)
 return result

def report(path):
 log=(path/'app.log').read_bytes();intervals=json.loads((path/'copy-intervals.json').read_text());return {name:summarize(records(log,*span)) for name,span in intervals.items()}

class Tests(unittest.TestCase):
 sample=b'rune: clip shadow: reasons=[2, 4, 1, 0, 0, 3, 0, 0, 0, 0] mismatch=[0, 0, 0, 1, 0, 0, 0, 0, 0] roots=2 rows=5 verified=5 pass=1 incomplete=0 local_pass=12 local_hard=0 witness_size=516 witness_cap_bytes=5160'
 def test_counts(self):
    r=summarize([parse(self.sample)]);self.assertEqual((r['checked'],r['failed'],r['first_base_mismatch_visits']),(2,1,10))
 def test_boundary(self):
    log=self.sample+b'\n'+self.sample+b'\n'+self.sample+b'\n';self.assertEqual(len(records(log,3,len(log)-4)),1)
 def test_mismatch_bound(self):
    with self.assertRaises(AssertionError):parse(self.sample.replace(b'pass=1',b'pass=2'))
 def test_incomplete(self):
    r=parse(self.sample.replace(b'verified=5 pass=1 incomplete=0',b'verified=3 pass=0 incomplete=1'));self.assertEqual(r['incomplete'],1)
 def test_invalid(self):
    with self.assertRaises(ValueError):parse(self.sample.rsplit(b'=',1)[0]+b'=')
if __name__=='__main__':
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('path',nargs='?',type=Path);p.add_argument('--test',action='store_true');a=p.parse_args()
 if a.test:unittest.main(argv=['clip_shadow_report_v105'],exit=True)
 else:print(json.dumps(report(a.path),indent=2))
