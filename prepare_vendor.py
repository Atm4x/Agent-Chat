"""Materialize only the pinned Agent Chat offline dependencies, without a worktree."""
import argparse
import hashlib
import pathlib
import shutil
import subprocess
import tarfile
import tempfile
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent
REV = '6c20454b51db43edb59aae9616c256f34fa5b84f'
SHA = '64f6ef73ebe4cce68f071c8df839fd0dc046501db04340e880affb7e1fffdadb'
RUNE_REV = '6efcb2210897bbeac44dcb50f72edeec2c490586'
VENDOR = ('vendor', 'vendor-rune')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('bundle', type=pathlib.Path, help='Pinned offline export ZIP or repository.bundle')
    src = parser.parse_args().bundle.resolve(strict=True)
    for name in VENDOR:
        if (ROOT / name).exists():
            raise SystemExit(f'{name} already exists. Refusing to overwrite.')
    scratch = ROOT / 'target'
    scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='vendor-input-', dir=scratch) as work:
        work = pathlib.Path(work).resolve()
        bundle = src
        if zipfile.is_zipfile(src):
            bundle = work / 'repository.bundle'
            with zipfile.ZipFile(src) as z, z.open('repository.bundle') as f, bundle.open('wb') as out:
                shutil.copyfileobj(f, out)
        with bundle.open('rb') as f:
            if hashlib.file_digest(f, 'sha256').hexdigest() != SHA:
                raise SystemExit('Bundle SHA-256 does not match the pinned dependency export.')
        objects = work / 'objects.git'
        subprocess.run(['git', 'init', '--bare', str(objects)], check=True)
        git = ['git', '-C', str(objects)]
        subprocess.run([*git, 'bundle', 'unbundle', str(bundle)], check=True)
        lock = subprocess.check_output([*git, 'show', REV + ':Cargo.lock'], text=True)
        if f'?rev={RUNE_REV}#{RUNE_REV}' not in lock:
            raise SystemExit('Dependency export does not identify the expected Rune revision.')
        archive = work / 'offline.tar'
        subprocess.run([*git, 'archive', '--format=tar', f'--output={archive}', REV, *VENDOR], check=True)
        extracted = work / 'dependencies'
        extracted.mkdir()
        with tarfile.open(archive, 'r:') as t:
            for entry in t.getmembers():
                name = pathlib.PurePosixPath(entry.name)
                if (name.is_absolute() or '..' in name.parts or not name.parts
                        or name.parts[0] not in VENDOR or not (entry.isfile() or entry.isdir())):
                    raise SystemExit('Archive contains an unexpected path or file type.')
            t.extractall(extracted, filter='data')
        for name in VENDOR:
            if not (extracted / name).is_dir():
                raise SystemExit(f'Missing dependency directory: {name}')
        for name in VENDOR:
            shutil.move(str(extracted / name), str(ROOT / name))
    print('Dependencies restored. See BUILD.md for the offline build command.')


if __name__ == '__main__':
    main()
