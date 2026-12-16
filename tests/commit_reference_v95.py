"""Construct an instrumentation-matched reference by restoring only the old Finder.

Emits a reference file and diff; does not modify the supplied Rune directory.
The old file is reconstructed from the inverse commit-index patch (not a download).
"""
import argparse, json, shutil, subprocess, tempfile
from pathlib import Path

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--root',type=Path,default=Path.cwd())
    p.add_argument('--reference-diff',type=Path,required=True)
    p.add_argument('--output',type=Path,required=True)
    a=p.parse_args(); root=a.root.resolve(); rune=root/'vendor-rune/rune'
    relative='src/runtime/paint/tracks.rs'; source=rune/relative
    before=source.read_text(); manifest=json.loads((root/'vendor_patches/rune-commit-index.json').read_text())
    # Reverse only this file, in a disposable tree. The patch also changes unrelated files;
    # copying all its affected files allows normal patch preflight to validate every hunk.
    with tempfile.TemporaryDirectory(prefix='v95-reference-') as tmp:
        t=Path(tmp)
        patch=root/'vendor_patches/rune-commit-index.patch'
        for rel in manifest:
            target=t/'vendor-rune'/rel; target.parent.mkdir(parents=True,exist_ok=True)
            shutil.copyfile(root/'vendor-rune'/rel,target)
        subprocess.run(['patch','--batch','-R','-p1','-i',str(patch)],cwd=t,check=True,stdout=subprocess.DEVNULL)
        old=(t/'vendor-rune/rune'/relative).read_text()
    start=before.index('/// Independent cursor'); end=before.index('/// Resolves `old`',start)
    old_start=old.index('/// Finds new nodes'); old_end=old.index('/// Resolves `old`',old_start)
    legacy=old[old_start:old_end].replace('id: NodeId) -> Option<usize>', 'id: NodeId, _previous: &mut PreviousIndex) -> Option<usize>',1)
    reference=before[:start]+legacy+before[end:]
    import difflib
    a.reference_diff.write_text(''.join(difflib.unified_diff(before.splitlines(True),reference.splitlines(True),fromfile='optimized/'+relative,tofile='reference/'+relative)))
    a.output.write_text(reference)
    print('Reference source changed only Finder; original signature adapted to ignore shared index.')
if __name__=='__main__':main()
