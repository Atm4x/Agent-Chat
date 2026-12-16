"""Join actual first-rejection counters and their observational group masks.

This telemetry has no effect on admission and is not an equivalence certificate.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import unittest
from paint_fresh_v102 import parse as parse_fresh, OUTCOMES
from offscreen_admission_v103 import REASONS, PREFIX, FRESH

OBS = b'rune: paint observation v104: motion='
MOTION = ('own_dirty','ancestor_cascade','no_previous','identity_parent','rounded_rect','visual_pose','phase_flow','flags','exact_world_origin','rest_geometry','path_present')
INH = ('hot_opacity_scale_group','clip','paint_clip','hot_flags_mark_turn','cold_discriminator','cold_visual','fade','anchor_transform','rounded_outer','snap_offsets_phase','snap_parent','sticky_band')
UNKNOWN=1<<15
BASE=1<<13
OVERLAY=1<<14

def decode(raw, rejected):
    a,b=raw.split(OBS,1)[1].split(b' inherited=',1)
    groups=[json.loads(a),json.loads(b)]
    for kind, rows in enumerate(groups):
        assert len(rows)==3
        reason=(4,12)[kind]
        for i,row in enumerate(rows):
            previous=-1
            for mask,n in row:
                assert type(mask) is int and type(n) is int and n>0 and previous<mask<65536
                previous=mask
                if kind==0:
                    assert mask and not mask & ~((1<<11)-1|UNKNOWN), mask
                    assert mask & (3|UNKNOWN), mask
                else:
                    assert mask&(BASE|OVERLAY) and not mask&(1<<12), mask
                    if not mask&BASE: assert mask==OVERLAY,mask
                    if mask&UNKNOWN: assert mask&BASE and not mask&0xfff,mask
                    if mask&BASE and not mask&UNKNOWN: assert mask&0xfff,mask
            assert sum(n for _,n in row)==rejected[i][reason],(i,reason,row,rejected[i][reason])
    return groups

def parse_records(data,start,end):
    assert 0<=start<=end<=len(data)
    records=[];pending=[];dropped=0;offset=0
    for raw in data.splitlines(keepends=True):
        a,b=offset,offset+len(raw);offset=b
        if FRESH in raw:
            assert not pending,'missing observation triplet'
            pending=[(a,b,raw)]
        elif PREFIX in raw:
            assert len(pending)==1,'orphan rejection'
            pending.append((a,b,raw))
        elif OBS in raw:
            assert len(pending)==2,'orphan observation'
            pa,_,f=pending[0];_,_,r=pending[1];pending=[]
            if b<=start or pa>=end: continue
            if pa<start or b>end or not raw.endswith(b'\n'):
                dropped+=1;continue
            fresh=parse_fresh(f.decode('utf-8','replace'));rejects=json.loads(r.split(PREFIX,1)[1])
            assert len(rejects)==3 and all(len(row)==len(REASONS) for row in rejects)
            assert all(type(v) is int and v>=0 for row in rejects for v in row)
            for i,row in enumerate(rejects):assert sum(row)==fresh['rows'][i+3][0]
            records.append(decode(raw,rejects))
    if pending and pending[0][0]<end and pending[-1][1]>start:dropped+=1
    return records,dropped

def summarize(records,dropped):
    result={'records':len(records),'boundary_triplets_excluded':dropped,'outcomes':{}}
    for i,name in enumerate(OUTCOMES[3:]):
        outcome={}
        for kind,names in enumerate((MOTION,INH)):
            counts=Counter()
            for rec in records:counts.update(dict(rec[kind][i]))
            bits={label:sum(n for m,n in counts.items() if m&(1<<b)) for b,label in enumerate(names)}
            bits['unknown']=sum(n for m,n in counts.items() if m&UNKNOWN)
            classes=Counter()
            for mask,n in counts.items():
                if kind==0:
                    if mask&UNKNOWN:cls='unknown_or_late'
                    elif mask&(1<<2):cls='no_previous'
                    elif mask&1:cls='own_dirty_equal_pose' if not mask&0x7f8 else 'own_dirty_changed_or_path'
                    elif mask==2:cls='cascade_only_equal_observation'
                    elif mask==2|(1<<7):cls='cascade_only_flags_changed'
                    else:cls='cascade_other_change_or_path'
                else:
                    if not mask&BASE:cls='overlay_only'
                    elif mask&UNKNOWN:cls='base_unknown_both' if mask&OVERLAY else 'base_unknown'
                    else:cls='base_reconstructed_both' if mask&OVERLAY else 'base_reconstructed'
                classes[cls]+=n
            outcome[('motion','inherited')[kind]]={'total':sum(counts.values()),'classes':dict(classes),'bits':bits,'masks':dict(sorted(counts.items()))}
        result['outcomes'][name]=outcome
    return result

def report(path):
    data=(path/'app.log').read_bytes();records,dropped=parse_records(data,0,len(data));assert records
    out={'all':summarize(records,dropped),'intervals':{}}
    for name,(a,b) in json.loads((path/'copy-intervals.json').read_text()).items():
        records,dropped=parse_records(data,a,b);assert records,name
        out['intervals'][name]=summarize(records,dropped)
    return out

class Tests(unittest.TestCase):
    def fixture(self):
        fresh=[[0]*11 for _ in range(6)];fresh[3][0]=2;fresh[5][0]=3
        rejects=[[0]*29 for _ in range(3)];rejects[0][4]=2;rejects[2][12]=3
        motion=[[[2,1],[130,1]],[],[]];inh=[[],[],[[BASE|1024,2],[OVERLAY,1]]]
        return (FRESH+b' nodes=5 rows='+json.dumps(fresh).encode()+b'\n',PREFIX+json.dumps(rejects).encode()+b'\n',OBS+json.dumps(motion).encode()+b' inherited='+json.dumps(inh).encode()+b'\n')
    def test_exact_join(self):
        data=b''.join(self.fixture());r,d=parse_records(data,0,len(data));self.assertEqual((len(r),d),(1,0));s=summarize(r,d)
        self.assertEqual(s['outcomes']['painted']['motion']['classes'],{'cascade_only_equal_observation':1,'cascade_only_flags_changed':1})
        self.assertEqual(s['outcomes']['unpainted_offscreen']['inherited']['bits']['snap_parent'],2)
    def test_boundary(self):
        f,r,o=self.fixture();data=(f+r+o)*3
        self.assertEqual(tuple(map(lambda x: len(x) if isinstance(x,list) else x,parse_records(data,1,len(data)-1))),(1,2))
    def test_orphan_and_mismatch(self):
        f,r,o=self.fixture()
        for bad in [r+o,f+o,f+r+o.replace(b'130, 1',b'130, 2'),f+r+o.replace(b'9216, 2',b'0, 2'),f+r+f]:
            with self.assertRaises(AssertionError):parse_records(bad,0,len(bad))
    def test_incomplete(self):
        f,r,o=self.fixture();rec,d=parse_records(f+r,0,len(f+r));self.assertEqual((rec,d),([],1))

if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('path',nargs='?',type=Path);p.add_argument('--test',action='store_true');a=p.parse_args()
    if a.test:unittest.main(argv=['test'])
    else:print(json.dumps(report(a.path),indent=2))
