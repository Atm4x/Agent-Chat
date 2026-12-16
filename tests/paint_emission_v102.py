"""Extract exact old/new own-instance loops and real Rune bounds, compile standalone with pinned rustc."""
import argparse, hashlib, json, shutil, subprocess, tempfile
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
BASE = ROOT / 'tests/fixtures/v102_emission'

def sha(p): return hashlib.sha256(p.read_bytes()).hexdigest()

def sources(tmp):
    manifest = json.loads((BASE/'fusion.json').read_text())
    state = {}
    for rel, hashes in manifest.items():
        src=ROOT/rel; p=tmp/rel;p.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(src,p)
        state[rel]=next(k for k,v in hashes.items() if v==sha(p))
    assert len(set(state.values()))==1, state
    cmd=['git','apply','--whitespace=nowarn',str(BASE/'fusion.patch')]
    def texts(side):
        assert all(sha(tmp/rel)==h[side] for rel,h in manifest.items())
        return [(tmp/rel).read_text() for rel in manifest]
    if next(iter(state.values()))=='before':
        old=texts('before');subprocess.run(cmd,cwd=tmp,check=True);new=texts('after')
    else:
        new=texts('after');subprocess.run(cmd[:2]+['--reverse']+cmd[2:],cwd=tmp,check=True);old=texts('before')
    return old,new

def shader_consts(rune,tmp,rustc):
    build=(rune/'build.rs').read_text();parser=(rune/'build/consts.rs').read_text()
    (tmp/'consts.rs').write_text(parser)
    files=['clip','shader','outline','layer_blur','backdrop_blur','backdrop_composite']
    for name in files: shutil.copyfile(rune/f'src/shaders/{name}.wgsl',tmp/f'{name}.wgsl')
    source='#![allow(dead_code)]\nmod consts;\n'+build[build.index('const FS_ENTRY:'):build.index('\nfn main()')]+build[build.index('struct WgslDecl'):build.index('fn x11_cfg()')]+ '\nfn main(){ let parsed=consts::parse_shader_consts(&consts::WgslSources{'+','.join(f'{name}:include_str!("{name}.wgsl")' for name in files)+'}); print!("{}",parsed.generated); }\n'
    (tmp/'generator.rs').write_text(source)
    subprocess.run([rustc,'--edition=2024',str(tmp/'generator.rs'),'-o',str(tmp/'generator')],check=True)
    with (tmp/'shader_consts.rs').open('w') as f:subprocess.run([str(tmp/'generator')],stdout=f,check=True)

def extract(tmp,rustc):
    (old_keep,old_shift),(new_keep,new_shift)=sources(tmp)
    rune=ROOT/'vendor-rune/rune';shader_consts(rune,tmp,rustc)
    instance=(rune/'src/render/instance.rs').read_text();kind=instance[instance.index('#[repr(u8)]'):instance.index('\n///',instance.index('pub const KIND_BACKDROP_BLUR:'))]
    a=kind.index('const _: () = {');b=kind.index('\nimpl Kind {',a);kind=kind[:a]+kind[b:]
    a=instance.index('#[repr(C)]',instance.index('/// One instance, in device pixels.'));b=instance.index('\n}\n',instance.index('pub struct Instance',a))+3
    struct=instance[a:b].replace(', Pod, Zeroable',''); a=instance.index('    pub const fn kind('); b=instance.index('\n    }',a)+6; struct+='\nimpl Instance {\n'+instance[a:b]+'\n}\n'
    (tmp/'render').mkdir();shutil.copyfile(rune/'src/render/instance/bounds.rs',tmp/'render/bounds.rs')
    # Exact source, except visibility adaptations to a standalone test crate.
    a=old_shift.index('pub(super) const ANY_SEEN');b=old_shift.index('/// Local paint-loop facts',a)
    rec=old_shift[a:b].replace('pub(super)','pub(crate)')
    a=old_shift.index('#[inline(always)]\npub(super) fn union_bounds');b=old_shift.index('\n#[inline(always)]',a+17)
    union=old_shift[a:b]
    a=old_shift.index('pub(super) fn reach(');b=old_shift.index('\n}\n',a)+3;reach=old_shift[a:b]
    a=old_shift.index('    for q in &rt.instances[start..]',old_shift.index('fn note_painted'));b=old_shift.index('    let inner_clip',a)
    scan=old_shift[a:b].replace('&rt.instances[start..]','instances')
    a=old_keep.index('        let mut ok = painted_ok;',old_keep.index('fn keep_painted'));b=old_keep.index('        k.recs[i].keep &= ok;',a)
    glyph=old_keep[a:b].replace('&self.instances[start..]','instances').replace('                let from = k.recs[i].pages[0] as usize;\n','').replace('k.pages','pages').replace('crate::render::','render::')
    old='''#[inline(never)]
fn old<const SHIFT: bool>(instances:&[Instance],pages:&mut Vec<(u16,u32)>,from:usize,shift_rec:&mut shift::ShiftRec,painted_ok:bool)->bool{
    if SHIFT {
        let mut bounds=shift_rec.bounds;
        let mut shift_vis=(shift_rec.flags&shift::SHIFT_VIS)!=0;
'''+scan+'''
        shift_rec.bounds=bounds;
        if !shift_vis {shift_rec.flags &= !shift::SHIFT_VIS;}
    }
'''+glyph+'\n    ok\n}\n'
    a=new_keep.index('#[inline]\nfn collect_own_instances');b=new_keep.index('\nimpl RuntimeCore',a)
    new=new_keep[a:b]
    # Optional atlas locality candidate, separate from the actual patch. No additional allocation.
    local=new.replace('fn collect_own_instances','fn collect_local').replace('    for q in instances {','    let mut last = None::<usize>;\n    for q in instances {',1)
    a=local.index('            match pages[from..]');b=local.index('\n        }',a)
    local=local[:a]+'''            let index = if let Some(i) = last && pages[i].0 == page {
                i
            } else if let Some(i) = pages[from..].iter().position(|p| p.0 == page) {
                from + i
            } else {
                pages.push((page, 0));
                pages.len() - 1
            };
            pages[index].1 += texels;
            last = Some(index);'''+local[b:]
    header='#![allow(dead_code)]\nmod test_alloc;\nmod render {mod shader_consts {include!("shader_consts.rs");}\n'+kind+'\n'+struct+'\nmod bounds;\n}\nuse render::*;\nmod shift {use super::*;\n'+rec+union+'\n'+reach+'\n}\nuse shift::{union_bounds,reach};\n'
    (tmp/'oracle.rs').write_text(header+old+new+local+(BASE/'oracle.rs').read_text())
    shutil.copyfile(ROOT/'src/test_alloc.rs',tmp/'test_alloc.rs')

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--bench',action='store_true');args=p.parse_args()
    with tempfile.TemporaryDirectory(prefix='ac102-emit-') as name:
        tmp=Path(name);extract(tmp,args.rustc)
        for mode in (['release'] if args.bench else ['debug','release']):
            exe=tmp/'oracle';subprocess.run([args.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(tmp/'oracle.rs'),'-o',str(exe)],check=True)
            print(mode,flush=True);subprocess.run([str(exe),*(['bench'] if args.bench else [])],check=True)
if __name__=='__main__':main()
