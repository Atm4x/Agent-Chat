"""Extract exact clip and visibility operations for a restricted projection model.
No Runtime admission modification; no proof for general shift arithmetic or side effects.
"""
import argparse,subprocess,tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--rustc',default='rustc');a=p.parse_args()
rt=ROOT/'vendor-rune/rune/src/runtime'
turn=(rt/'turn.rs').read_text();i=turn.index('pub(crate) fn intersect(');j=turn.index('\n}',i)+2
build=(rt/'paint/build.rs').read_text();i0=build.index('vis_clip[2] > vis_clip[0]');j0=build.index('\n                }',i0)
shift=(rt/'paint/shift.rs').read_text();i1=shift.index('let still_off = ');j1=shift.index(';',i1)
fixture=(ROOT/'tests/fixtures/v104_observation/clip_projection.rs').read_text()
source=turn[i:j]+ '\nfn visible(screen_r:[f32;4],vis_clip:[f32;4],vp:[f32;4],m:f32)->bool {\n'+build[i0:j0]+'\n}\nfn disjoint(cull:[f32;4],vis_clip:[f32;4],vp:[f32;4],ddx_px:f32,ddy_px:f32)->bool {\n if !(vis_clip[2]>vis_clip[0] && vis_clip[3]>vis_clip[1]) { return true; }\n let v=intersect(vis_clip,vp); let pad=3.0;\n let [nx0,ny0,nx1,ny1]=[cull[0]+ddx_px,cull[1]+ddy_px,cull[2]+ddx_px,cull[3]+ddy_px];\n '+shift[i1+len('let still_off = '):j1]+'\n}\n'+fixture
with tempfile.TemporaryDirectory(prefix='ac104-clip-') as d:
 f=Path(d)/'oracle.rs';f.write_text(source)
 for mode in ('debug','release'):
    exe=Path(d)/mode;subprocess.run([a.rustc,'--edition=2024',*(['-O'] if mode=='release' else []),str(f),'-o',str(exe)],check=True)
    print(mode,flush=True);subprocess.run([str(exe)],check=True)
