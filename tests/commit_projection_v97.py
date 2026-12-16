"""Extract exact v95 and production functions into a standalone modeled-node oracle."""
import argparse,hashlib,json,os,shutil,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
FIX=ROOT/'tests/fixtures/v96_commit'

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');args=p.parse_args()
    manifest=json.loads((ROOT/'vendor_patches/rune-commit-projection.json').read_text())
    manifest={"vendor-rune/"+k:v for k,v in manifest.items()}
    with tempfile.TemporaryDirectory(prefix='ac97-projection-') as name:
        tmp=Path(name);old=tmp/'old';new=tmp/'new'
        states=set()
        for rel,h in manifest.items():
            data=(ROOT/rel).read_bytes();sha=hashlib.sha256(data).hexdigest();states.add(next(k for k,v in h.items() if v==sha))
            for t in (old,new):
                f=t/rel;f.parent.mkdir(parents=True,exist_ok=True);f.write_bytes(data)
        assert len(states)==1,states
        if states=={'after'}: subprocess.run(['git','apply','-R',str(ROOT/'vendor_patches/rune-commit-projection.patch')],cwd=old,check=True)
        else: subprocess.run(['git','apply',str(ROOT/'vendor_patches/rune-commit-projection.patch')],cwd=new,check=True)
        for rel,h in manifest.items():
            assert hashlib.sha256((old/rel).read_bytes()).hexdigest()==h['before']
            assert hashlib.sha256((new/rel).read_bytes()).hexdigest()==h['after']
        def runtime(t,f):return (t/'vendor-rune/rune/src/runtime'/f).read_text()
        for t,tag in [(old,'old'),(new,'new')]:
            s=runtime(t,'node_lists.rs');start=s.index('/// Indices into');end=s.index('/// The nodes a list was made from') if tag=='old' else s.index('    /// The first node at `path`')
            out=s[start:end];out=out.replace('    fn lists(', '    pub fn lists(').replace('    fn fill(', '    pub fn fill(')
            if tag=='new':out+='}\n'
            (tmp/(tag+'_lists.rs')).write_text(out)
            s=runtime(t,'commit/prune.rs');start=s.index('    pub(in crate::runtime) fn refresh_node_flags');end=s.index('    pub(in crate::runtime) fn prune_detached_tables',start)
            (tmp/(tag+'_flags.rs')).write_text('impl RuntimeCore {\n'+s[start:end].replace('fn refresh_node_flags(',f'fn refresh_{tag}(')+'}\n')
            s=runtime(t,'input/focus/mod.rs');a=s.index('/// One active modal layer');b=s.index('/// Whether node `i`');c=s.index('/// Window caption buttons');d=s.index('/// `descendant` is `ancestor`')
            text=s[a:b]+s[c:d];text=text.replace('pub(in crate::runtime) struct ActiveModal','#[derive(Debug,PartialEq)]\npub(in crate::runtime) struct ActiveModal').replace('pub(in crate::runtime) struct ModalScope','#[derive(Debug,PartialEq)]\npub(in crate::runtime) struct ModalScope').replace('    fn build(nodes:', '    pub fn build(nodes:')
            (tmp/(tag+'_modal.rs')).write_text(text)
        s=runtime(ROOT,'commit/path.rs');s=s[s.index('use std::borrow::Cow;'):s.index('/// The decoded keyed segments')];(tmp/'paths.rs').write_text(s)
        s=(ROOT/'vendor-rune/rune/src/flight.rs').read_text();(tmp/'selects.rs').write_text(s[s.index('pub(crate) fn selects('):s.index('/// Whether `selector` names a highlight')])
        s=runtime(ROOT,'types.rs');(tmp/'named.rs').write_text('impl Node {\n'+s[s.index('    pub(crate) fn named('):s.index('/// What kept a frame')])
        (tmp/'main.rs').write_text((FIX/'projection_oracle.rs').read_text().replace('new_modal::ModalScope::build(nodes,Some(indices),','new_modal::ModalScope::build(nodes,indices.iter().copied(),'))
        exe=tmp/'oracle';subprocess.run([args.rustc,'--edition=2024','--cfg','test','-O',str(tmp/'main.rs'),'-o',str(exe)],check=True)
        subprocess.run([str(exe)],check=True)
if __name__=='__main__':main()
