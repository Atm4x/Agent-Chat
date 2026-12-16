"""Restore minimal exact pinned source fixtures, exercise both independent patch states."""
import json, shutil, subprocess, sys, tempfile
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT))
from apply_vendor_patches import PATCHES, apply, digest


def make_pristine(root):
    shutil.copytree(ROOT/'vendor_patches',root/'vendor_patches')
    manifests = {}
    for name in PATCHES:
        manifest = json.loads((ROOT/'vendor_patches'/f'{name}.json').read_text())
        manifests.update(manifest)
        for file in manifest:
            src=ROOT/'vendor-rune'/file
            dst=root/'vendor-rune'/file
            dst.parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(src,dst)
        subprocess.run(['git','-c','core.autocrlf=false','apply','-R',str(root/'vendor_patches'/f'{name}.patch')],cwd=root,check=True)
    checksums={}
    for name, hashes in manifests.items():
        p=root/'vendor-rune'/name
        assert digest(p)==hashes['before'],name
        checksum=root/'vendor-rune'/Path(name).parts[0]/'.cargo-checksum.json'
        checksums.setdefault(checksum,{'files':{'unrelated.txt':'keep-this-value'},'package':None})['files'][p.relative_to(checksum.parent).as_posix()]=hashes['before']
    for p,data in checksums.items():p.write_text(json.dumps(data))
    return manifests


def verify(root, manifests, which):
    for name,hashes in manifests.items():
        p=root/'vendor-rune'/name
        assert digest(p)==hashes[which],name
        c=root/'vendor-rune'/Path(name).parts[0]/'.cargo-checksum.json'
        files=json.loads(c.read_text())['files']
        assert files[p.relative_to(c.parent).as_posix()]==hashes[which]
        assert files['unrelated.txt']=='keep-this-value'


def main():
    with tempfile.TemporaryDirectory(prefix='ac95-patches-') as tmp:
        root=Path(tmp)/'fresh';root.mkdir()
        manifests=make_pristine(root)
        apply(root);verify(root,manifests,'after');apply(root);verify(root,manifests,'after')
        root=Path(tmp)/'upgrade';root.mkdir();manifests=make_pristine(root)
        name=PATCHES[0];manifest=json.loads((root/'vendor_patches'/f'{name}.json').read_text())
        subprocess.run(['git','apply',str(root/'vendor_patches'/f'{name}.patch')],cwd=root,check=True)
        for file,h in manifest.items():
            p=root/'vendor-rune'/file;c=root/'vendor-rune'/Path(file).parts[0]/'.cargo-checksum.json';j=json.loads(c.read_text());j['files'][p.relative_to(c.parent).as_posix()]=h['after'];c.write_text(json.dumps(j))
        apply(root);verify(root,manifests,'after')
        root=Path(tmp)/'tampered';root.mkdir();manifests=make_pristine(root)
        later=json.loads((root/'vendor_patches'/f'{PATCHES[1]}.json').read_text());name=next(iter(later));p=root/'vendor-rune'/name;p.write_bytes(p.read_bytes()+b'\n// tamper\n')
        before={f:digest(root/'vendor-rune'/f) for f in manifests}
        try:apply(root)
        except SystemExit:pass
        else:raise AssertionError('tamper accepted')
        assert before=={f:digest(root/'vendor-rune'/f) for f in manifests}
    print('PASS fresh, upgrade, idempotent and tampered second patch preflight')
if __name__=='__main__':main()
