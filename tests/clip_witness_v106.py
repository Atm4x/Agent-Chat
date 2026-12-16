"""Compile the actual new comparison functions and actual field definitions into a model oracle.
No Runtime or hash-based equivalence claim. Run with the v106 compact witness patch applied.
"""
import argparse,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');a=p.parse_args()
paint=ROOT/'vendor-rune/rune/src/runtime/paint';inh=(paint/'inh.rs').read_text();snap=(paint/'pixel_snap.rs').read_text();shadow=(paint/'clip_shadow.rs').read_text()
source=inh[inh.index('pub(in crate::runtime) const DEFAULT_GROUP_RECT'):inh.index('fn hash_f32s')].rsplit('#[inline(always)]',1)[0].replace('pub(in crate::runtime)','pub(crate)').replace('pub(super)','pub(crate)')
parent=snap[snap.index('/// A box\'s edges (device px, less its rigid translation)'):snap.index('/// Rigid pixel-snap context')].replace('pub(in crate::runtime)','pub(crate)')
# Use the actual 20-word parent writer. Only fixture construction exposes its fields.
header='''#![allow(dead_code)]
use std::hash::Hasher;
#[derive(Clone,Copy,PartialEq)] struct Color{r:f32,g:f32,b:f32,a:f32}
const NO_CLIP:[f32;4]=[-1e6,-1e6,1e6,1e6];
mod pixel_snap { fn round(x:f32)->f32{x.round()}\n'''+parent+'''\n    pub(crate) fn fixture(v:[f32;20])->Parent {Parent{rest:Rest{exact:v[0..4].try_into().unwrap(),at:v[4..8].try_into().unwrap()},now:Rest{exact:v[8..12].try_into().unwrap(),at:v[12..16].try_into().unwrap()},left:v[16..20].try_into().unwrap()}}\n}\n'''
# Actual ScaleMotion is defined alongside Inh.
assert 'enum ScaleMotion' in source
funcs=shadow[shadow.index('#[inline]\nfn eq'):shadow.index('fn clips(')]
witness=shadow[shadow.index('#[derive(Clone, Copy)]'):shadow.index('#[derive(Clone, Copy)]\nstruct Proposal')]
mutators=(ROOT/'tests/fixtures/v104_observation/groups_oracle.rs').read_text().split('fn main(){',1)[0]
bank=shadow[shadow.index("// References belong to the cold table"):shadow.index("#[derive(Default)]\npub(super) struct Shadow")]
fixture=(ROOT/'tests/fixtures/v106_witness'/'bank_oracle.rs').read_text()
with tempfile.TemporaryDirectory(prefix='ac106-witness-') as d:
 path=Path(d)/'oracle.rs';path.write_text(header+source+witness+bank+funcs+mutators+fixture)
 for mode in ('debug','release'):
    exe=Path(d)/mode;subprocess.run([a.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(path),'-o',str(exe)],check=True)
    print(mode,flush=True);subprocess.run([str(exe)],check=True)
