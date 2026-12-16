"""Check extracted inherited group classifier against the *exact hash input transcript*.

Uses actual Inh, InhCold, Parent definitions and base hash source, only replaces Fx
with a recording Hasher. The minimal Color and NO_CLIP environment is modeled.
No reliance on hash collisions, no native Runtime claim.
"""
import argparse,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');a=p.parse_args()
paint=ROOT/'vendor-rune/rune/src/runtime/paint'
inh=(paint/'inh.rs').read_text();snap=(paint/'pixel_snap.rs').read_text()
assert 'fn base_difference' in inh and 'fn same_bits' in snap,'apply v104 observation patch before running oracle'
# Do not test hash equality; record the exact word stream fed into the base hasher.
start=inh.index('pub(in crate::runtime) const DEFAULT_GROUP_RECT');end=inh.index('/// The bits of what a node inherits, resolving')
source=inh[start:end];source=source.replace('rune_motion::Fx','Words').replace('-> (u64, u64) {','-> Vec<(u8,u64)> {');source=source[:source.index('    let base = h.finish();')]+'    h.0\n}\n'+inh[inh.index('pub(super) fn base_difference'):]
parent=snap[snap.index('/// A box\'s edges (device px, less its rigid translation)'):snap.index('/// Rigid pixel-snap context')]
# In a stand-alone module, expose actual fields to mutation tests (no behavioral edit).
source=source.replace('pub(in crate::runtime)','pub(crate)').replace('pub(super)','pub(crate)');parent=parent.replace('pub(in crate::runtime)','pub(crate)')
header='''#![allow(dead_code)]
#[derive(Clone, Copy, PartialEq)] struct Color {r:f32,g:f32,b:f32,a:f32}
const NO_CLIP:[f32;4]=[f32::NEG_INFINITY,f32::NEG_INFINITY,f32::INFINITY,f32::INFINITY];
#[derive(Default)] struct Words(Vec<(u8,u64)>);
impl std::hash::Hasher for Words {
    fn finish(&self)->u64{unreachable!()}
    fn write(&mut self,_:&[u8]){unreachable!()}
    fn write_u8(&mut self,v:u8){self.0.push((8,v.into()))}
    fn write_u32(&mut self,v:u32){self.0.push((32,v.into()))}
    fn write_u64(&mut self,v:u64){self.0.push((64,v))}
}
mod pixel_snap { fn round(x:f32)->f32{x.round()}\n'''+parent+'''\n    pub(crate) fn fixture(v:[f32;20])->Parent {Parent{rest:Rest{exact:v[0..4].try_into().unwrap(),at:v[4..8].try_into().unwrap()},now:Rest{exact:v[8..12].try_into().unwrap(),at:v[12..16].try_into().unwrap()},left:v[16..20].try_into().unwrap()}}\n}\n'''
fixture=(ROOT/'tests/fixtures/v104_observation/groups_oracle.rs').read_text()
with tempfile.TemporaryDirectory(prefix='ac104-groups-') as d:
 path=Path(d)/'oracle.rs';path.write_text(header+source+fixture)
 for mode in ('debug','release'):
    exe=Path(d)/mode;subprocess.run([a.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(path),'-o',str(exe)],check=True)
    print(mode,flush=True);subprocess.run([str(exe)],check=True)
