"""Extract exact baseline and candidate paint topology/correspondence helpers and compare them."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

ROOT=Path(__file__).resolve().parents[1]
FIX=ROOT/'tests/fixtures/v100_paint'
PROBE=ROOT/'tests/fixtures/v99_paint'
KEEP='vendor-rune/rune/src/runtime/paint/keep.rs'
CHECKSUM='vendor-rune/rune/.cargo-checksum.json'


def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()


def extract_old(s):
    start=s.index('        k.old.clear();',s.index('pub(in crate::runtime) fn keep_begin'))
    end=s.index('        scan::fill_fits(self);',start)
    mapping=s[start:end].replace('self.tree.nodes[i].id','nodes[i].id')
    a=s.index('            while let Some(&r) = k.open.last()',end)
    b=s.index('            let o = k.old[i];',a)
    step=s[a:b]
    a=s.index('        // Subtree ends, from the tree:')
    b=s.index('        #[cfg(test)]',a)
    finish=s[a:b].replace('self.tree.nodes','nodes')
    return '''#[derive(Default)]
struct OldScratch {
    old: Vec<u32>, by_id: HashMap<NodeId,u32>, end: Vec<u32>, open: Vec<usize>, prev: Vec<PaintRec>, recs: Vec<PaintRec>,
}
impl OldScratch {
    fn prepare(&mut self, nodes: &[ModelNode]) {
        let n=nodes.len(); let k=self;
'''+mapping+'''        k.end.clear(); k.end.resize(n,n as u32); k.open.clear();
        for i in 0..n { let parent=nodes[i].parent;
'''+step+'''        }
        k.open.clear();
    }
    fn finish(&mut self,nodes:&[ModelNode]) { let k=self;
'''+finish+'''    }
}
'''


def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--bench',action='store_true');args=p.parse_args()
    m=json.loads((FIX/'topology.json').read_text()); probe=json.loads((PROBE/'paint-probes.json').read_text())
    files=set(m)|set(probe)|{CHECKSUM};orig={p:sha(ROOT/p) for p in files}
    with tempfile.TemporaryDirectory(prefix='ac100-topology-') as name:
        t=Path(name)
        for p in files:
            (t/p).parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(ROOT/p,t/p)
        probe_cmd=[sys.executable,str(PROBE/'apply.py'),str(t)]
        probe_active=sha(t/KEEP)==probe[KEEP]['after']
        if not probe_active:subprocess.run(probe_cmd,check=True)
        before={p:sha(t/p) for p in files}
        old=(t/KEEP).read_text()
        cmd=[sys.executable,str(FIX/'apply.py'),str(t)]
        subprocess.run(cmd,check=True)
        new=(t/KEEP).read_text()
        assert all(sha(t/p)==v['after'] for p,v in m.items())
        rec=old[old.index('#[derive(Clone, Copy)]\npub(in crate::runtime) struct PaintRec'):old.index('#[derive(Default)]\npub(in crate::runtime) struct PaintKeep')].replace('pub(in crate::runtime) ','')
        helper=new[new.index('/// Compact paint-tree projection.'):new.index('#[derive(Default)]\npub(in crate::runtime) struct PaintKeep')]
        (t/'helpers.rs').write_text(rec+helper+extract_old(old))
        shutil.copyfile(ROOT/'src/test_alloc.rs',t/'test_alloc.rs');shutil.copyfile(FIX/'oracle.rs',t/'main.rs')
        subprocess.run(cmd+['--reverse'],check=True)
        assert all(sha(t/p)==v for p,v in before.items())
        bad=t/KEEP;good=bad.read_bytes();bad.write_bytes(good+b'\n');changed={p:sha(t/p) for p in files}
        assert subprocess.run(cmd,capture_output=True).returncode!=0
        assert all(sha(t/p)==v for p,v in changed.items())
        bad.write_bytes(good)
        if not probe_active:subprocess.run(probe_cmd+['--reverse'],check=True)
        assert all(sha(t/p)==v for p,v in orig.items());assert all(sha(ROOT/p)==v for p,v in orig.items())
        lib=t/'librustc_hash.rlib'
        subprocess.run([args.rustc,'--edition=2021','--crate-name','rustc_hash','--crate-type','rlib','--cfg','feature="std"','-O',str(ROOT/'vendor/rustc-hash/src/lib.rs'),'-o',str(lib)],check=True)
        for mode,flags in [('debug',[]),('release',['-O'])]:
            exe=t/mode
            subprocess.run([args.rustc,'--edition=2024',*flags,str(t/'main.rs'),'--extern',f'rustc_hash={lib}','-o',str(exe)],check=True)
            subprocess.run([str(exe),*(['--bench'] if args.bench and mode=='release' else [])],check=True)
    print('Exact topology/correspondence patch apply/reverse/tamper rejection and source preservation PASS')


if __name__=='__main__':main()
