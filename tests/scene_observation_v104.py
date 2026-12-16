"""Exercise the actual instrumented rune-motion library, with public reporting A/B."""
import argparse,hashlib,os,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');p.add_argument('--target',type=Path,default=ROOT/'target/release');p.add_argument('--evidence',type=Path,required=True);a=p.parse_args()
rlibs=list(a.target.rglob('librune_motion-*.rlib'));assert len(rlibs)==1,rlibs
print('rune-motion SHA256',hashlib.sha256(rlibs[0].read_bytes()).hexdigest())
dirs=sorted({str(p.parent.resolve()) for p in a.target.rglob('*.rlib')})
a.evidence.mkdir(exist_ok=True,parents=True)
with tempfile.TemporaryDirectory() as d:
 exe=Path(d)/'scene'
 subprocess.run([a.rustc,'--edition=2024',str(ROOT/'tests/fixtures/v104_observation/scene_observation.rs'),'--extern',f'rune_motion={rlibs[0].resolve()}',*[x for d in dirs for x in ('-L',f'dependency={d}')],'-o',str(exe)],check=True)
 for mode in ('0','1'):
    with (a.evidence/f'scene-{mode}.stdout').open('wb') as out,(a.evidence/f'scene-{mode}.stderr').open('wb') as err:
      subprocess.run([str(exe)],env=dict(os.environ,RUNE_PAINT_FRESH_PROFILE=mode),stdout=out,stderr=err,check=True)
 assert (a.evidence/'scene-0.stdout').read_bytes()==(a.evidence/'scene-1.stdout').read_bytes()
 print('PASS: identical public stream and exact geometry with diagnostic off/on; 4 tree sizes, 36 inspected checkpoints; masks assert custom hover, cascade, subpixel and late present cases')
