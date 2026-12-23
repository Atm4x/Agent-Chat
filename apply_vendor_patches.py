"""Apply exact pinned Rune patch groups with staged, verified prefix transitions."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import shutil
import os

ROOT = Path(__file__).resolve().parent
PATCH_GROUPS = (('rune-certified-fan',), ('rune-commit-index', 'rune-commit-projection'))
PATCHES = tuple(p for group in PATCH_GROUPS for p in group)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def manifest(root, name):
    data = json.loads((root / f'vendor_patches/{name}.json').read_text())
    if not data:
        raise SystemExit(f'Empty vendor patch: {name}')
    for key, hashes in data.items():
        path = Path(key)
        if path.is_absolute() or '..' in path.parts or len(path.parts) < 2 or set(hashes) != {'before', 'after'}:
            raise SystemExit(f'Invalid manifest path: {key}')
    return data


def group_states(root, names):
    patches = [manifest(root, name) for name in names]
    first, current = {}, {}
    for name, patch in zip(names, patches):
        for path, hashes in patch.items():
            if path in current and current[path] != hashes['before']:
                raise SystemExit(f'Invalid chained vendor manifest: {name}: {path}')
            first.setdefault(path, hashes['before'])
            current[path] = hashes['after']
    states = [first]
    for patch in patches:
        states.append({**states[-1], **{p: h['after'] for p,h in patch.items()}})
    return states


def replace_bytes(path, data):
    # Per-file atomic replace; this is not a multi-file transaction. No concurrent builds/edits.
    fd, name = tempfile.mkstemp(prefix='.rune-patch-', dir=path.parent)
    try:
        with os.fdopen(fd, 'wb') as out:
            out.write(data)
        shutil.copymode(path, name)
        os.replace(name, path)
    finally:
        if os.path.exists(name):
            os.unlink(name)


def apply(root=ROOT):
    root = Path(root).resolve()
    vendor = root / 'vendor-rune'
    plans, checksums, checksum_bytes, original, expected = [], {}, {}, {}, {}
    for names in PATCH_GROUPS:
        states = group_states(root, names)
        files = set(states[0])
        if expected.keys() & files:
            raise SystemExit('Overlapping independent patch groups.')
        actual = {name: digest(vendor/name) for name in files}
        matches = [i for i,state in enumerate(states) if state == actual]
        if len(matches) != 1:
            raise SystemExit(f'{names}: unexpected, mixed or partially patched Rune source. Restore the exact pinned vendor first.')
        prefix = matches[0]
        for name in files:
            path = vendor/name
            original[name] = path.read_bytes()
            c = vendor/Path(name).parts[0]/'.cargo-checksum.json'
            if c not in checksums:
                raw = c.read_bytes()
                checksum_bytes[c] = raw
                checksums[c] = json.loads(raw)
            key = path.relative_to(c.parent).as_posix()
            # Exact source hashes identify the stage. An interrupted prior checksum update can
            # be repaired only from an already-verified source; future/unknown hashes fail.
            allowed = {state[name] for state in states[:prefix+1]}
            if checksums[c]['files'].get(key) not in allowed:
                raise SystemExit(f'Unexpected checksum for {name}')
            checksums[c]['files'][key] = states[-1][name]
            expected[name] = states[-1][name]
        plans.append((names, states, prefix))

    git = ['git', '-c', 'core.autocrlf=false', 'apply', '--whitespace=nowarn']
    # Stage all touched source in an isolated tree. Overlapping sequential patches are checked
    # against the preceding stage, never against a partially changed live vendor directory.
    with tempfile.TemporaryDirectory(prefix='rune-patch-preflight-') as name:
        stage = Path(name)
        staged_vendor = stage/'vendor-rune'
        for rel, data in original.items():
            dest = staged_vendor/rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
        for names, states, prefix in plans:
            for i in range(prefix, len(names)):
                patch = root/f'vendor_patches/{names[i]}.patch'
                subprocess.run([*git, '--check', str(patch)], cwd=stage, check=True)
                subprocess.run([*git, str(patch)], cwd=stage, check=True)
                if any(digest(staged_vendor/p) != h for p,h in states[i+1].items()):
                    raise SystemExit(f'{names[i]} output differs from manifest.')
        if any(digest(staged_vendor/p) != h for p,h in expected.items()):
            raise SystemExit('Final staged sources differ from manifest.')
        if any((vendor/p).read_bytes() != data for p,data in original.items()) or any(p.read_bytes() != b for p,b in checksum_bytes.items()):
            raise SystemExit('Vendor source/checksum changed during preflight. No patch written.')
        # Only commit after ALL groups and every staged output have passed.
        changed = False
        for rel, data in original.items():
            final = (staged_vendor/rel).read_bytes()
            if final != data:
                replace_bytes(vendor/rel, final)
                changed = True
        for path,data in checksums.items():
            final = json.dumps(data, separators=(',', ':')).encode()
            if json.loads(checksum_bytes[path]) != data:
                replace_bytes(path, final)
                changed = True
    if any(digest(vendor/p) != h for p,h in expected.items()):
        raise SystemExit('Patched Rune sources differ from manifest.')
    for names, _, prefix in plans:
        for i, patch in enumerate(names):
            print(f'{patch}: {"verified" if i < prefix else "applied and verified"}.')
    if changed and (root/'target').exists():
        print('Existing target directory: run cargo clean -p rune-core -p rune before rebuilding.')


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.parse_args()
    apply()
