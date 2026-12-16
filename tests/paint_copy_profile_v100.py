"""Verify optional copy counters and summarize separate instrumented PaintWalk runs."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[1]
BASE=ROOT/'tests/fixtures/v99_paint';TOP=ROOT/'tests/fixtures/v100_paint';FIX=ROOT/'tests/fixtures/v100_copy'
KEEP='vendor-rune/rune/src/runtime/paint/keep.rs';CHECKSUM='vendor-rune/rune/.cargo-checksum.json'
FIELDS=['calls','nodes','ns','instances','hits','wheel','overlay','help','drop','pages','glyphs']
PATTERN=re.compile(r'rune: paint copy v100: frame=(\d+) nodes=(\d+) on=(true|false) recording=(true|false) kept=(\d+) decide_calls=(\d+) decide_ns=(\d+) same=(\[[^]]*\]) visible=(\[[^]]*\]) offscreen=(\[[^]]*\])$')


def parse(lines):
    out=[]
    for line in lines:
        if 'rune: paint copy v100:' not in line:continue
        match=PATTERN.search(line.strip());assert match,line
        f,n,on,rec,kept,calls,ns,same,vis,off=match.groups()
        row={'frame':int(f),'nodes':int(n),'on':on=='true','recording':rec=='true','kept':int(kept),'decide_calls':int(calls),'decide_ns':int(ns),'kinds':{}}
        for name,value in [('same',same),('visible',vis),('offscreen',off)]:
            v=json.loads(value);assert len(v)==len(FIELDS) and all(isinstance(x,int) and x>=0 for x in v)
            row['kinds'][name]=dict(zip(FIELDS,v))
        c=list(row['kinds'].values());copied=sum(x['nodes'] for x in c);copy_ns=sum(x['ns'] for x in c)
        assert copied<=row['kept']<=row['nodes'],row
        assert sum(x['calls'] for x in c)<=row['decide_calls'] and copy_ns<=row['decide_ns'],row
        assert all(row['kinds']['offscreen'][k]==0 for k in FIELDS[3:]),row
        assert row['kinds']['visible']['overlay']==0,row
        if not row['on']:assert copied==0,row
        row['copied_nodes']=copied;row['copy_ns']=copy_ns;row['decision_exclusive_ns']=row['decide_ns']-copy_ns
        out.append(row)
    assert out,'no copy-profile records'
    return out


def summarize(rows):
    kinds={name:{k:sum(r['kinds'][name][k] for r in rows) for k in FIELDS} for name in ['same','visible','offscreen']}
    return {'paints':len(rows),'recording_paints':sum(r['recording'] for r in rows),'copy_enabled_paints':sum(r['on'] for r in rows),'summed_node_visits':sum(r['nodes'] for r in rows),'copied_nodes':sum(r['copied_nodes'] for r in rows),'decide_calls':sum(r['decide_calls'] for r in rows),'decide_ns':sum(r['decide_ns'] for r in rows),'copy_ns':sum(r['copy_ns'] for r in rows),'decision_exclusive_ns':sum(r['decision_exclusive_ns'] for r in rows),'kinds':kinds,'note':'Opt-in wall time includes per-copy and per-decision timestamp overhead. Not comparable to uninstrumented end-to-end timing.'}


def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()


def test(rustc):
    b,t,m=[json.loads((p/name).read_text()) for p,name in [(BASE,'paint-probes.json'),(TOP,'topology.json'),(FIX,'copy-profile.json')]]
    files=set(b)|set(t)|set(m)|{CHECKSUM};orig={p:sha(ROOT/p) for p in files}
    with tempfile.TemporaryDirectory(prefix='ac100-copy-') as name:
        work=Path(name)
        for p in files:
            (work/p).parent.mkdir(parents=True,exist_ok=True);shutil.copy2(ROOT/p,work/p)
        def cmd(folder):return [sys.executable,str(folder/'apply.py'),str(work)]
        had_top=sha(work/KEEP)==t[KEEP]['after'];had_probe=had_top or sha(work/KEEP)==b[KEEP]['after']
        if had_top:subprocess.run(cmd(TOP)+['--reverse'],check=True)
        if not had_probe:subprocess.run(cmd(BASE),check=True)
        before={p:sha(work/p) for p in files}
        subprocess.run(cmd(FIX),check=True)
        source=(work/KEEP).read_text()
        rec=source[source.index('#[derive(Clone, Copy)]\npub(in crate::runtime) struct PaintRec'):source.index('#[derive(Clone, Copy)]\nenum CopyKind')].replace('pub(in crate::runtime) ','')
        helpers=source[source.index('#[derive(Clone, Copy)]\nenum CopyKind'):source.index('#[derive(Default)]\npub(in crate::runtime) struct PaintKeep')]
        (work/'test.rs').write_text('''#![allow(dead_code)]
#[derive(Clone,Copy)] struct NodeId(u64);
'''+rec+helpers+'''
fn main() {
    let mut m=CopyMetrics::default();assert!(m.start().is_none());m.begin(true);assert!(m.start().is_some());
    let r=PaintRec { inst:[2,7], hits:[4,7], wheel:[5,9], overlay:[1,3], help:[0,1], drop:[4,4], pages:[1,2], glyphs:[7,19], ..Default::default() };
    m.record(CopyKind::Same,3,r,100);m.record(CopyKind::ShiftVisible,4,r,200);m.record(CopyKind::ShiftOffscreen,6,r,300);
    m.decide_calls=4;m.decide_ns=800;m.report(7,20,true,true,13);
    m.begin(false);assert!(m.start().is_none());assert_eq!(m.decide_calls,0);assert_eq!(m.copies[0].nodes,0);
}
''')
        exe=work/'test';subprocess.run([rustc,'--edition=2024',str(work/'test.rs'),'-o',str(exe)],check=True)
        run=subprocess.run([str(exe)],capture_output=True,text=True,check=True);print(run.stderr.strip());rows=parse(run.stderr.splitlines());r=rows[0];assert r['copied_nodes']==13 and r['copy_ns']==600 and r['decision_exclusive_ns']==200
        assert r['kinds']['same']['overlay']==2 and r['kinds']['visible']['instances']==5 and r['kinds']['same']['glyphs']==12
        try:parse([run.stderr.replace('decide_ns=800','decide_ns=400')]);raise RuntimeError('invalid timer accepted')
        except AssertionError:pass
        subprocess.run(cmd(FIX)+['--reverse'],check=True);assert all(sha(work/p)==v for p,v in before.items())
        p=work/KEEP;good=p.read_bytes();p.write_bytes(good+b'\n');changed={k:sha(work/k) for k in files};assert subprocess.run(cmd(FIX),capture_output=True).returncode!=0;assert all(sha(work/p)==v for p,v in changed.items());p.write_bytes(good)
        if not had_probe:subprocess.run(cmd(BASE)+['--reverse'],check=True)
        if had_top:subprocess.run(cmd(TOP),check=True)
        assert all(sha(work/p)==v for p,v in orig.items());assert all(sha(ROOT/p)==v for p,v in orig.items())
    print('Exact copy metrics extraction, parser, patch apply/reverse, tamper rejection PASS')


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('log',type=Path,nargs='?');p.add_argument('--rustc',default='rustc');args=p.parse_args()
    if args.log:print(json.dumps(summarize(parse(args.log.read_text().splitlines())),indent=2))
    else:test(args.rustc)


if __name__=='__main__':main()
