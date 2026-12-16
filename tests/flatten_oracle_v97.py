"""Compile exact original and candidate release/validation bodies from the pinned Rune source."""
import argparse, hashlib, json, shutil, subprocess, tempfile
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
FIX = ROOT / 'tests/fixtures/v97_flatten'
BASE = 'vendor-rune/rune/src/runtime/commit/'


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--rustc', default='rustc')
    p.add_argument('--timing', action='store_true')
    a = p.parse_args()
    manifest = json.loads((FIX / 'flatten-rnd.json').read_text())
    with tempfile.TemporaryDirectory(prefix='ac97-flatten-') as name:
        d = Path(name)
        for tree in ('before', 'after'):
            for rel, hashes in manifest.items():
                source = (ROOT / rel).read_bytes()
                assert hashlib.sha256(source).hexdigest() == hashes['before'], rel
                f = d / tree / rel
                f.parent.mkdir(parents=True, exist_ok=True)
                f.write_bytes(source)
        subprocess.run(['git', 'apply', str(FIX / 'flatten-rnd.patch')], cwd=d / 'after', check=True)
        for rel, hashes in manifest.items():
            assert hashlib.sha256((d / 'after' / rel).read_bytes()).hexdigest() == hashes['after'], rel
        for tag in ('before', 'after'):
            source = (d / tag / (BASE + 'text_layout.rs')).read_text()
            start = source.index('pub(in crate::runtime) fn release_kept_layouts(')
            end = source.index('/// Whether `now` reads as an edit', start)
            function = source[start:end].replace('fn release_kept_layouts(', f'fn release_{tag}(')
            (d / f'{tag}_release.rs').write_text(function.replace('super::flatten::', 'flatten::').replace('pub(in crate::runtime) fn', 'fn'))
            source = (d / tag / (BASE + 'memo_reuse.rs')).read_text()
            if tag == 'before':
                # Extract the original predicates verbatim, omitting only the unrelated path gate.
                start = source.index('    if !old_slice.iter().all(|old| !old.is_moved_stub()')
                end = source.index('    let old_root_path', start)
                body = source[start:end]
                start = source.index('    let has_input = old_slice.iter().any', end)
                end = source.index('\n', start)
                body += source[start:end] + '\n    Some(has_input)\n'
                function = 'fn validate_before(old_slice: &[Node], taffy: &LayoutEngine) -> Option<bool> {\n' + body + '}\n'
            else:
                start = source.index('fn validate_reused_slice(')
                end = source.index('#[allow(clippy::too_many_arguments)]', start)
                function = source[start:end].replace('fn validate_reused_slice(', 'fn validate_after(')
            (d / f'{tag}_validate.rs').write_text(function.replace('super::flatten::', 'flatten::').replace('pub(in crate::runtime) fn', 'fn'))
        s = (ROOT / (BASE + 'text_layout.rs')).read_text()
        (d / 'edited.rs').write_text(s[s.index('pub(in crate::runtime) fn edited('):s.index('/// Lays out the flattened tree')])
        s = (ROOT / (BASE + 'memo_reuse.rs')).read_text()
        (d / 'restore.rs').write_text(s[s.index('pub(in crate::runtime) fn restore_moved_nodes('):s.index('impl crate::memo::MemoCache')].replace('pub(in crate::runtime) fn','fn'))
        s = (ROOT / 'vendor-rune/rune/src/runtime/commit/flatten/source.rs').read_text()
        (d / 'ratio.rs').write_text(s[s.index('pub(in crate::runtime) fn pixel_ratio('):s.index('/// How a picture')].replace('&crate::Pixels', '&super::Pixels'))
        shutil.copyfile(FIX / 'oracle.rs', d / 'main.rs')
        for mode, flags in [('debug', ['-C', 'opt-level=0']), ('release', ['-O'])]:
            exe = d / mode
            subprocess.run([a.rustc, '--edition=2024', *flags, str(d / 'main.rs'), '-o', str(exe)], check=True)
            print('mode', mode, flush=True)
            subprocess.run([str(exe), *(['--timing'] if a.timing and mode == 'release' else [])], check=True)


if __name__ == '__main__':
    main()
