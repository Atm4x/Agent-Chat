"""Run four sequential matched CPU-native append/scroll profiles; never overlap them with builds."""
import argparse,os,subprocess,sys,json,hashlib,time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]

def main():
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--bin',required=True,type=Path);p.add_argument('--evidence',required=True,type=Path);p.add_argument('--order',choices=['ABBA','BAAB'],default='ABBA');a=p.parse_args()
    binary=a.bin.resolve();dest=a.evidence.resolve();dest.mkdir(parents=True,exist_ok=True)
    digest=hashlib.sha256(binary.read_bytes()).hexdigest()
    paths=[]
    for i,arm in enumerate(a.order):
        run=dest/f'{i+1}-{arm}';run.mkdir(exist_ok=False);paths.append(run)
        env=dict(os.environ,AC96_BIN=str(binary),AC96_EVIDENCE=str(run),AC96_PROJECTION='1' if arm=='B' else '0')
        start=time.time()
        with (run/'native.log').open('w') as log:
            subprocess.run([sys.executable,str(ROOT/'tests/frame_stages_v96.py')],cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,check=True)
        (run/'provenance.json').write_text(json.dumps({'binary_sha256':digest,'arm':arm,'elapsed_s':time.time()-start},indent=2))
        print('PASS',run,flush=True)
    with (dest/'summary.json').open('w') as out:
        subprocess.run([sys.executable,str(ROOT/'tests/frame_report_v96.py'),*map(str,paths)],cwd=ROOT,stdout=out,check=True)
if __name__=='__main__':main()
