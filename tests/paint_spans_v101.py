"""Standalone research prototype, not a Rune runtime patch. Extract the exact PaintRec and layer-fold loop from restored pinned vendor."""
import argparse
import pathlib
import subprocess
import shutil
import tempfile

ROOT=pathlib.Path(__file__).resolve().parents[1]

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--rustc',default='rustc');p.add_argument('--bench',action='store_true');p.add_argument('--packed',action='store_true');p.add_argument('--alloc',action='store_true');p.add_argument('--arena',action='store_true');args=p.parse_args()
    if args.arena:args.packed=True
    if args.alloc and not args.packed:p.error('--alloc requires --packed')
    keep=(ROOT/'vendor-rune/rune/src/runtime/paint/keep.rs').read_text()
    a=keep.index('#[derive(Clone, Copy)]\npub(in crate::runtime) struct PaintRec');b=keep.index('\n}\n',keep.index('impl Default for PaintRec',a))+3
    rec=keep[a:b].replace('pub(in crate::runtime) ','')
    scan=(ROOT/'vendor-rune/rune/src/runtime/paint/keep_scan.rs').read_text()
    a=scan.index('for rec in &mut k.recs[owner + 1..hi] {');a=scan.index('{',a)+1;b=scan.index('\n    }',a)
    unmark='fn unmark(rec: &mut PaintRec, start: usize) {'+scan[a:b]+'\n}\n'
    a=keep.index('        let shift = |a: [u32; 2], from: u32, to: usize|',keep.index('fn keep_copy('))
    b=keep.index('\n        let glyphs',a)
    shift=keep[a:b]
    a=keep.index('k.recs[i + d] = PaintRec {',b)+len('k.recs[i + d] = ')
    b=keep.index('\n            };',a)+len('\n            }')
    old='fn flat_rebase(p:PaintRec,r:PaintRec,o:usize,i:usize,bases:[u32;8])->PaintRec {\n'+shift+"""
        let at=[bases[0] as usize,bases[1] as usize,bases[3] as usize,bases[6] as usize];
        let at_wheel=bases[2] as usize;let at_help=bases[4] as usize;let at_drop=bases[5] as usize;let glyphs=bases[7];
"""+keep[a:b]+'\n}\n'
    model=(ROOT/'tests/fixtures/v101_spans/model.rs').read_text()
    if args.packed:
        model=model.replace('fn main() {','fn wide_main() {')+(ROOT/'tests/fixtures/v101_spans/packed.rs').read_text()+('\n'+(ROOT/'tests/fixtures/v101_spans/arena.rs').read_text()+'\nfn main(){arena_main()}\n' if args.arena else '\nfn main(){packed_main()}\n')
    with tempfile.TemporaryDirectory(prefix='ac101-spans-') as name:
        src=pathlib.Path(name)/'model.rs';shutil.copyfile(ROOT/'src/test_alloc.rs',src.parent/'test_alloc.rs');src.write_text('#![allow(dead_code)]\nmod test_alloc;\n#[derive(Clone,Copy)] struct NodeId(u64);\n'+rec+'\n'+unmark+old+model)
        for mode in (['release'] if args.bench or args.alloc else ['debug','release']):
            exe=src.with_suffix('.'+mode);subprocess.run([args.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(src),'-o',str(exe)],check=True)
            print(mode,flush=True);subprocess.run([str(exe),*(['arena-alloc' if args.arena else 'packed-alloc'] if args.alloc else (['arena-bench' if args.arena else ('packed-bench' if args.packed else 'bench')] if args.bench else []))],check=True)

if __name__=='__main__':main()
