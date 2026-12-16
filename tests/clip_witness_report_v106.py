"""Join compact witness counters to the existing complete shadow records."""
import argparse,json,re,unittest
from pathlib import Path
from clip_shadow_report_v105 import parse,summarize
PATTERN=re.compile(rb'^rune: clip witness: carry=(\[[\d, ]+\]) proposed_carried=(\d+) overrides=(\d+) override_cap_bytes=(\d+) rows=(\d+)$')
def pairs(log,lo=0,hi=None):
 if hi is None:hi=len(log)
 assert 0<=lo<=hi<=len(log)
 if lo and log[lo-1:lo]!=b'\n':
    at=log.find(b'\n',lo,hi);lo=hi if at<0 else at+1
 if hi>lo and log[hi-1:hi]!=b'\n':hi=log.rfind(b'\n',lo,hi)+1 if b'\n' in log[lo:hi] else lo
 result=[];pending=None
 for line in log[lo:hi].splitlines():
    if line.startswith(b'rune: clip shadow:'):
        assert pending is None,'unpaired interior shadow row';pending=parse(line)
    elif line.startswith(b'rune: clip witness:'):
        m=PATTERN.fullmatch(line);assert m,line
        if pending is None:
            assert not result,'unpaired interior witness row';continue
        carry=json.loads(m[1]);proposed,overrides,cap,rows=map(int,m.groups()[1:]);assert len(carry)==4
        assert carry[1]<=carry[0] and carry[3]<=carry[2] and proposed<=pending['rows']
        assert overrides*408<=cap and cap%408==0
        result.append((pending,carry,proposed,overrides,cap,rows));pending=None
 return result

def report_rows(rows):
 if not rows:return None
 r=summarize([x[0] for x in rows]);r['carry']=dict(zip(('plain_attempted','plain_retained','shift_attempted','shift_retained'),[sum(x[1][i] for x in rows) for i in range(4)]));r['proposed_carried_rows']=sum(x[2] for x in rows);r['override_payloads']=sum(x[3] for x in rows);r['witness_rows']=sum(x[5] for x in rows);r['peak_combined_capacity_bytes']=max(x[0]['witness_cap_bytes']+x[4] for x in rows);r['peak_override_capacity_bytes']=max(x[4] for x in rows);return r

def report(path):
 log=(path/'app.log').read_bytes();intervals=json.loads((path/'copy-intervals.json').read_text());return {name:report_rows(pairs(log,*span)) for name,span in intervals.items()}

class Tests(unittest.TestCase):
 shadow=b'rune: clip shadow: reasons=[2, 4, 1, 0, 0, 3, 0, 0, 0, 0] mismatch=[0, 0, 0, 0, 0, 0, 0, 0, 0] roots=2 rows=5 verified=5 pass=2 incomplete=0 local_pass=12 local_hard=0 witness_size=112 witness_cap_bytes=1120\n'
 witness=b'rune: clip witness: carry=[15, 3, 6, 2] proposed_carried=4 overrides=1 override_cap_bytes=816 rows=8\n'
 def test_counts(self):
    r=report_rows(pairs(self.shadow+self.witness));self.assertEqual((r['proposed_carried_rows'],r['peak_combined_capacity_bytes'],r['carry']['shift_retained']),(4,1936,2))
 def test_bad_carry(self):
    with self.assertRaises(AssertionError):pairs(self.shadow+self.witness.replace(b'6, 2',b'6, 7'))
 def test_bad_proposal(self):
    with self.assertRaises(AssertionError):pairs(self.shadow+self.witness.replace(b'carried=4',b'carried=6'))
 def test_boundaries(self):
    log=self.shadow+self.witness+self.shadow+self.witness+self.shadow;self.assertEqual(len(pairs(log,len(self.shadow)+3,len(log)-5)),1)
 def test_unpaired(self):
    with self.assertRaises(AssertionError):pairs(self.shadow+self.shadow+self.witness)
if __name__=='__main__':
 p=argparse.ArgumentParser(description=__doc__);p.add_argument('path',nargs='?',type=Path);p.add_argument('--test',action='store_true');p.add_argument('--public',action='store_true');a=p.parse_args()
 if a.test:unittest.main(argv=['clip_witness_report_v106'],exit=True)
 elif a.public:print(json.dumps(report_rows(pairs((a.path/'1.stderr').read_bytes())),indent=2))
 else:print(json.dumps(report(a.path),indent=2))
