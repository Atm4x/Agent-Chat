"""Exact fade ABI oracle and standalone benchmarks using the actual pinned half dependency from a release build."""
import argparse, hashlib, json, shutil, subprocess, tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
BASE=ROOT/'tests/fixtures/v102_fade'
INSTANCE='vendor-rune/rune/src/render/instance.rs'

def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()

def extract(tmp):
    hashes=json.loads((BASE/'fade.json').read_text())[INSTANCE];src=ROOT/INSTANCE
    p=tmp/INSTANCE;p.parent.mkdir(parents=True);shutil.copyfile(src,p)
    cmd=['git','apply',f'--include={INSTANCE}',str(BASE/'fade.patch')]
    if sha(p)==hashes['before']:
        old=p.read_text();subprocess.run(cmd,cwd=tmp,check=True);new=p.read_text();assert sha(p)==hashes['after']
    else:
        assert sha(p)==hashes['after'];new=p.read_text();subprocess.run(cmd[:2]+['-R']+cmd[2:],cwd=tmp,check=True);old=p.read_text();assert sha(p)==hashes['before']
    a=old.index('#[repr(C)]',old.index('/// One instance, in device pixels.'));b=old.index('\n}\n',old.index('pub struct Instance',a))+3
    struct=old[a:b].replace(', Pod, Zeroable','')
    a=old.index('pub(crate) const STOP_FADE_BIAS:');b=old.index('\n/// Decode widths',a)
    reference=old[a:b].replace('pub fn pack_fade(', 'fn old_pack_fade(')
    a=new.index('/// Width-dependent part of the fade ABI.');b=new.index('\n/// Decode widths',a)
    candidate=new[a:b]
    (tmp/'oracle.rs').write_text('#![allow(dead_code)]\n'+struct+'\n'+reference+'\n'+candidate+'\n'+(BASE/'oracle.rs').read_text())

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--target',type=Path,default=ROOT/'target/release');p.add_argument('--half',type=Path);p.add_argument('--bench',action='store_true');args=p.parse_args()
    rlibs=list(args.target.rglob('libhalf-*.rlib'));half=args.half or (rlibs[0] if len(rlibs)==1 else None)
    assert half is not None, f'provide exact half rlib; found {rlibs}'
    deps=sorted({str(p.parent.resolve()) for ext in ('*.rlib','*.so','*.dylib','*.dll') for p in args.target.rglob(ext)})
    # The new artifact layout puts each dependency in its own directory. Support classic deps too.
    links=['--extern',f'half={half.resolve()}']+[arg for d in deps for arg in ('-L',f'dependency={d}')]
    with tempfile.TemporaryDirectory(prefix='ac102-fade-') as name:
        tmp=Path(name);extract(tmp)
        for mode in (['release'] if args.bench else ['debug','release']):
            exe=tmp/'oracle';subprocess.run([args.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(tmp/'oracle.rs'),*links,'-o',str(exe)],check=True)
            print(mode,flush=True);subprocess.run([str(exe),*(['bench'] if args.bench else [])],check=True)
if __name__=='__main__':main()
