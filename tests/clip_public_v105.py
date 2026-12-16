"""Compare public Runtime geometry, picks and selection in the exact diagnostic rlib, observer off/on."""
import argparse,hashlib,os,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--target',type=Path,default=ROOT/'target/release');p.add_argument('--evidence',type=Path,required=True);p.add_argument('--native-lib',type=Path);a=p.parse_args()
a.evidence.mkdir(parents=True,exist_ok=False)
libs=list(a.target.rglob('librune-*.rlib'));assert len(libs)==1,libs
print('Rune SHA256',hashlib.sha256(libs[0].read_bytes()).hexdigest(),flush=True)
deps=sorted({str(p.parent.resolve()) for ext in ('*.rlib','*.so','*.dylib','*.dll') for p in a.target.rglob(ext)})
links=['--extern',f'rune={libs[0].resolve()}']+[arg for d in deps for arg in ('-L',f'dependency={d}')]
if a.native_lib:links+=['-L',f'native={a.native_lib.resolve()}']
with tempfile.TemporaryDirectory(prefix='ac105-public-') as name:
 exe=Path(name)/'nested';src=ROOT/'tests/fixtures/v105_clip_shadow/nested_public.rs'
 subprocess.run([a.rustc,'--edition=2024','-C','opt-level=1',str(src),*links,'-o',str(exe)],check=True,cwd=ROOT)
 for mode in ('0','1'):
    env=dict(os.environ,RUNE_CLIP_SHADOW=mode)
    for key in ('RUNE_PAINT_KEEP','RUNE_PAINT_KEEP_STRICT','RUNE_PAINT_KEEP_LOG'):env.pop(key,None)
    with (a.evidence/f'{mode}.stdout').open('wb') as out,(a.evidence/f'{mode}.stderr').open('wb') as err:
        subprocess.run([str(exe)],env=env,stdout=out,stderr=err,check=True,cwd=ROOT)
 zero=(a.evidence/'0.stdout').read_bytes();one=(a.evidence/'1.stdout').read_bytes();assert zero==one,'public state diverged'
 assert b'rune: clip shadow:' not in (a.evidence/'0.stderr').read_bytes()
 assert b'rune: clip shadow:' in (a.evidence/'1.stderr').read_bytes()
 print('PASS: identical public state,',zero.count(b'sample '),'checkpoints,',len(zero),'bytes, three scales',flush=True)
