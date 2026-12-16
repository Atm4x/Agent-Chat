"""Apply/reverse the optional observational clip witness patch after v105 clip shadow."""
import argparse,hashlib,json,subprocess
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__);p.add_argument('root',type=Path);p.add_argument('--reverse',action='store_true');a=p.parse_args()
root=a.root.resolve();base=Path(__file__).resolve().parent
manifest=json.loads((base/'witness.json').read_text());src,dst=('after','before') if a.reverse else ('before','after');checks={}
def digest(p):return hashlib.sha256(p.read_bytes()).hexdigest() if p.is_file() else None
for rel, hashes in manifest.items():
    path=root/rel;assert digest(path)==hashes[src],rel
    pkg=root.joinpath(*Path(rel).parts[:2]);checksum=pkg/'.cargo-checksum.json'
    data=checks.setdefault(checksum,json.loads(checksum.read_text()));key=path.relative_to(pkg).as_posix()
    assert data['files'].get(key)==hashes[src],rel
    if hashes[dst] is None: data['files'].pop(key)
    else:data['files'][key]=hashes[dst]
cmd=['git','-c','core.autocrlf=false','apply',*(['--reverse'] if a.reverse else []),'--whitespace=nowarn'];patch=str(base/'witness.patch')
subprocess.run(cmd+['--check',patch],cwd=root,check=True);subprocess.run(cmd+[patch],cwd=root,check=True)
for rel, hashes in manifest.items():assert digest(root/rel)==hashes[dst],rel
for path,data in checks.items():path.write_text(json.dumps(data,separators=(',',':')),encoding='utf-8')
print('Compact witness',src,'->',dst,'verified. Clean affected release packages.')
