"""Apply/reverse the optional per-copy paint attribution patch (requires v99 probes; independent of topology) to a disposable restored tree."""
import argparse,hashlib,json,subprocess
from pathlib import Path
parser=argparse.ArgumentParser(description=__doc__)
parser.add_argument('root',type=Path);parser.add_argument('--reverse',action='store_true');args=parser.parse_args()
root=args.root.resolve();base=Path(__file__).resolve().parent
manifest=json.loads((base/'copy-profile.json').read_text())
source,dest=('after','before') if args.reverse else ('before','after')
checks={}
for rel, hashes in manifest.items():
    p=root/rel
    assert hashlib.sha256(p.read_bytes()).hexdigest()==hashes[source], rel
    if rel.startswith('vendor-rune/'):
        pkg=root.joinpath(*Path(rel).parts[:2]); checksum=pkg/'.cargo-checksum.json'
        data=checks.setdefault(checksum,json.loads(checksum.read_text()))
        key=p.relative_to(pkg).as_posix(); assert data['files'][key]==hashes[source],rel
        data['files'][key]=hashes[dest]
cmd=['git','-c','core.autocrlf=false','apply',*(['--reverse'] if args.reverse else []),'--whitespace=nowarn']
patch=str(base/'copy-profile.patch')
subprocess.run(cmd+['--check',patch],cwd=root,check=True)
subprocess.run(cmd+[patch],cwd=root,check=True)
for rel, hashes in manifest.items():assert hashlib.sha256((root/rel).read_bytes()).hexdigest()==hashes[dest],rel
for p,data in checks.items():p.write_text(json.dumps(data,separators=(',',':')),encoding='utf-8')
print('Research patch',source,'->',dest,'verified. Clean Rune before rebuilding.')
