"""Run exact observational shadow on the two native event fixtures, with no competing build."""
import argparse,hashlib,json,os,subprocess,sys
from pathlib import Path
from paint_profile_v100 import verify
from clip_shadow_report_v105 import report
ROOT=Path(__file__).resolve().parents[1]
p=argparse.ArgumentParser(description=__doc__);p.add_argument('--binary',type=Path,required=True);p.add_argument('--evidence',type=Path,required=True);p.add_argument('--disabled',action='store_true');a=p.parse_args()
binary=a.binary.resolve();dest=a.evidence.resolve();dest.mkdir(parents=True,exist_ok=False)
sha=hashlib.sha256(binary.read_bytes()).hexdigest();env=dict(os.environ,RUNE_CLIP_SHADOW='0' if a.disabled else '1')
for key in ('RUNE_PAINT_KEEP','RUNE_PAINT_KEEP_LOG','RUNE_PAINT_KEEP_STRICT','RUNE_PAINT_COPY_PROFILE','RUNE_PAINT_COPY_HIST','RUNE_PAINT_FRESH_PROFILE'):
 env.pop(key,None)
results={}
for workload,script,options in (
 ('append','copy_append_v101.py',{'AC96_BIN':str(binary),'AC96_EVIDENCE':str(dest/'append'),'AC96_SEED':'24','AC96_ARRIVALS':'24'}),
 ('reorder','copy_reorder_v101.py',{'AC97_BIN':str(binary),'AC97_EVIDENCE':str(dest/'reorder'),'AC97_REORDERS':'16'}),
):
 with (dest/f'{workload}.log').open('w') as log:
    subprocess.run([sys.executable,str(ROOT/'tests'/script)],cwd=ROOT,env=dict(env,**options),stdout=log,stderr=subprocess.STDOUT,check=True)
 assert hashlib.sha256(binary.read_bytes()).hexdigest()==sha
 path=dest/workload;results[workload]={'verified_paint_records':verify(path)}
 if not a.disabled:results[workload]['shadow']=report(path)
 else:assert b'rune: clip shadow:' not in (path/'app.log').read_bytes()
 print(f'{workload}: PASS, {results[workload]["verified_paint_records"]} verified frame records',flush=True)
 (dest/'summary.json').write_text(json.dumps({'binary_sha256':sha,'enabled':not a.disabled,'runs':results},indent=2))
