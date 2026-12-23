"""Apply the pinned Rune history preview overlay to a fresh Cargo vendor export."""
import argparse, hashlib, json, os, re, subprocess, tempfile
from pathlib import Path

p=argparse.ArgumentParser()
p.add_argument('vendor',type=Path)
mode=p.add_mutually_exclusive_group()
mode.add_argument('--revert',action='store_true',help='restore the exact pinned upstream bytes')
mode.add_argument('--ensure',action='store_true',help='verify already-applied bytes or apply the overlay to a clean vendor')
a=p.parse_args()
root=Path(__file__).resolve().parents[1]
if Path.cwd().resolve() != root:
    p.error('run from the Agent Chat checkout root')
vendor=a.vendor.resolve(strict=True)
if not vendor.is_relative_to(root/'target') or vendor==root/'target':
    p.error('vendor must be a dedicated cargo vendor directory under target')
assets = root / 'tools' / 'rune_preview'
patch = assets / 'e6d03e3.patch.txt'
content=patch.read_bytes()
letters=r'(?:rune|rune-el|rune-runtime)-0\.0\.1/src/[A-Za-z0-9_./-]+\.rs'
paths_a=re.findall(rb'^--- a/([^\r\n]+)$',content,re.M)
paths_b=re.findall(rb'^\+\+\+ b/([^\r\n]+)$',content,re.M)
paths=[x.decode('ascii') for x in paths_a]
if not paths or paths_a!=paths_b or len(set(paths))!=len(paths) or any(
    not re.fullmatch(letters,x) or '..' in Path(x).parts for x in paths):
    p.error('patch must target only existing, unique Rune source paths')
sha=lambda b:hashlib.sha256(b).hexdigest()
revision='e6d03e395f578aa3ee6542eb86e49da08e25012e'
expected=json.loads((assets / 'e6d03e3.json').read_bytes())
if expected['revision'] != revision or expected['patch_sha256'] != sha(content) or set(expected['files']) != set(paths):
    p.error('overlay patch does not match the pinned manifest')
def verified_path(rel):
    expected_path=vendor/rel
    f=expected_path.resolve(strict=True)
    if f!=expected_path or not f.is_relative_to(vendor):
        p.error(f"unexpected vendor file alias: {rel}")
    return f
if a.ensure and all(sha(verified_path(rel).read_bytes()) == expected["files"][rel]["after"] for rel in paths):
    for rel in paths:
        crate, key = rel.split("/", 1)
        checksum = json.loads(verified_path(f"{crate}/.cargo-checksum.json").read_bytes())["files"][key]
        if checksum != expected["files"][rel]["after"]:
            p.error(f"already-patched vendor checksum mismatch: {rel}")
    print(f"Verified the applied {len(paths)}-file Rune overlay at {revision}")
    raise SystemExit(0)
before, after = ('after', 'before') if a.revert else ('before', 'after')
original={}; manifests={}; entries={}
for rel in paths:
    f=verified_path(rel)
    crate,key=rel.split('/',1)
    mf=verified_path(f"{crate}/.cargo-checksum.json")
    if mf not in manifests:
        payload=mf.read_bytes(); manifests[mf]=(payload,json.loads(payload))
    data=f.read_bytes(); original[rel]=data
    table=manifests[mf][1]['files']
    if table.get(key)!=sha(data): p.error(f'vendor checksum mismatch: {rel}')
    digest=sha(data)
    if expected['files'][rel][before] != digest:
        p.error(f'{rel}: expected exact {before} bytes for this overlay operation')
    entries[rel]={before:digest}
with tempfile.TemporaryDirectory(prefix='rune-preview-',dir=root/'target') as d:
    stage=Path(d)
    for rel,data in original.items():
        f=stage/rel;f.parent.mkdir(parents=True,exist_ok=True);f.write_bytes(data)
    run=['git','-c','core.autocrlf=false','apply','--whitespace=nowarn']
    if a.revert:
        run.append('--reverse')
    env={**os.environ,'GIT_CEILING_DIRECTORIES':str(root/'target')}
    subprocess.run([*run,'--check',str(patch)],cwd=stage,env=env,check=True)
    subprocess.run([*run,str(patch)],cwd=stage,env=env,check=True)
    edited={rel:(stage/rel).read_bytes() for rel in paths}
for rel,data in edited.items(): entries[rel][after]=sha(data)
verified={'revision':revision,'patch_sha256':sha(content),'files':entries}
if expected != verified:
    p.error('patch or source does not match pinned manifest')
if any((vendor/rel).read_bytes()!=data for rel,data in original.items()) or any(
    mf.read_bytes()!=expected for mf,(expected,_) in manifests.items()):
    p.error('vendor changed during preparation')
for rel,data in edited.items():
    f=vendor/rel
    package,key=rel.split('/',1)
    manifests[vendor/package/'.cargo-checksum.json'][1]['files'][key]=sha(data)
    tmp=f.with_suffix(f.suffix+'.tmp')
    tmp.write_bytes(data);tmp.replace(f)
for mf,(_,data) in manifests.items():
    tmp=mf.with_suffix('.tmp')
    tmp.write_text(json.dumps(data,sort_keys=True,separators=(',',':')),encoding='utf-8')
    tmp.replace(mf)
print(f'{before} → {after}: {len(paths)} verified source files on Rune {revision}')
