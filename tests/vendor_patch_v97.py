"""Verify all supported exact patch-group prefixes, staged overlap and tamper rejection."""
import itertools, json, shutil, subprocess, sys, tempfile
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from apply_vendor_patches import PATCH_GROUPS, group_states, apply, digest


def patch(root,name,reverse=False):
    p=root/'vendor_patches'/f'{name}.patch'
    subprocess.run(['git','-c','core.autocrlf=false','apply',*(['-R'] if reverse else []),str(p)],cwd=root,check=True)


def make_pristine(root):
    shutil.copytree(ROOT/'vendor_patches',root/'vendor_patches')
    groups=[group_states(ROOT,names) for names in PATCH_GROUPS]
    for states in groups:
        for file in states[-1]:
            src=ROOT/'vendor-rune'/file;dst=root/'vendor-rune'/file
            dst.parent.mkdir(parents=True,exist_ok=True);shutil.copyfile(src,dst)
            assert digest(dst)==states[-1][file],file
    for names in PATCH_GROUPS:
        for name in reversed(names):patch(root,name,True)
    checksum={}
    for states in groups:
        for file,sha in states[0].items():
            p=root/'vendor-rune'/file;assert digest(p)==sha,file
            c=root/'vendor-rune'/Path(file).parts[0]/'.cargo-checksum.json'
            checksum.setdefault(c,{'files':{'unrelated.txt':'keep-this-value'},'package':None})['files'][p.relative_to(c.parent).as_posix()]=sha
    for p,data in checksum.items():p.write_text(json.dumps(data))
    return groups


def prefix(root,groups,indices):
    for names,states,i in zip(PATCH_GROUPS,groups,indices):
        for name in names[:i]:patch(root,name)
        for file,sha in states[i].items():
            p=root/'vendor-rune'/file;c=root/'vendor-rune'/Path(file).parts[0]/'.cargo-checksum.json'
            j=json.loads(c.read_text());j['files'][p.relative_to(c.parent).as_posix()]=sha;c.write_text(json.dumps(j))


def verify(root,groups):
    for states in groups:
        for file,sha in states[-1].items():
            p=root/'vendor-rune'/file;c=root/'vendor-rune'/Path(file).parts[0]/'.cargo-checksum.json';j=json.loads(c.read_text());assert digest(p)==sha,file
            assert j['files'][p.relative_to(c.parent).as_posix()]==sha;assert j['files']['unrelated.txt']=='keep-this-value'


def snapshot(root):return {p.relative_to(root).as_posix():digest(p) for p in (root/'vendor-rune').rglob('*') if p.is_file()}


def expect_reject(root):
    before=snapshot(root)
    try:apply(root)
    except (SystemExit, subprocess.CalledProcessError):pass
    else:raise AssertionError('tampered source accepted')
    assert snapshot(root)==before,'live vendor mutated before complete preflight'


def main():
    with tempfile.TemporaryDirectory(prefix='ac97-patch-') as name:
        tmp=Path(name)
        for idx in itertools.product(*(range(len(g)+1) for g in PATCH_GROUPS)):
            root=tmp/('prefix-'+'-'.join(map(str,idx)));root.mkdir();groups=make_pristine(root);prefix(root,groups,idx)
            apply(root);verify(root,groups);before=snapshot(root);apply(root);assert snapshot(root)==before
        root=tmp/'tampered-source';root.mkdir();groups=make_pristine(root);p=root/'vendor-rune'/next(iter(groups[-1][-1]));p.write_bytes(p.read_bytes()+b'\n// tamper\n');expect_reject(root)
        root=tmp/'tampered-patch';root.mkdir();groups=make_pristine(root);p=root/'vendor_patches'/f'{PATCH_GROUPS[-1][-1]}.patch';p.write_bytes(p.read_bytes().replace(b'Native commit phase attribution',b'Tampered commit phase attribution',1));expect_reject(root)
        root=tmp/'tampered-checksum';root.mkdir();groups=make_pristine(root);f=next(iter(groups[-1][-1]));p=root/'vendor-rune'/f;c=root/'vendor-rune'/Path(f).parts[0]/'.cargo-checksum.json';j=json.loads(c.read_text());j['files'][p.relative_to(c.parent).as_posix()]='invalid';c.write_text(json.dumps(j));expect_reject(root)
        root=tmp/'old-checksum';root.mkdir();groups=make_pristine(root);prefix(root,groups,(1,1));name=PATCH_GROUPS[-1][-1];patch(root,name);apply(root);verify(root,groups)
    print('PASS all six exact prefixes, idempotency, three tamper refusals before mutation, interrupted checksum repair')


if __name__=='__main__':main()
