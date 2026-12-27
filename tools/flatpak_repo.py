#!/usr/bin/env python3
"""The signed Flatpak repository of MyGS, made from a release's .flatpak file.

  flatpak_repo.py <MyGS-<version>-x86_64.flatpak> <kept repository> <output folder> --keys <GnuPG folder> --large <address>

The kept repository stays on the release computer: the next update is made small against it. The output has two folders.
`site/flatpak/` is for the website: the signed summary, small files, `mygs.flatpakrepo`, `MyGS.flatpakref`, and `large`, the
address of the other folder. `large/` holds what is too large for it, to attach to a GitHub release. The names of those
files are the SHA-256 of their path in the repository: a release has no folders and changes characters such as `+`. Flatpak
checks every file against the signed summary, so where a file comes from does not matter."""
import argparse
import base64
import hashlib
from pathlib import Path
import re
import shutil
import subprocess
import tempfile

ID = 'app.mygamestation.MyGS'
REF = f'app/{ID}/x86_64/stable'
SITE = 'https://repo.mygamestation.app/flatpak/'
FLATHUB = 'https://dl.flathub.org/repo/flathub.flatpakrepo'
HOME = 'https://github.com/my-game-station/mygs'
SMALL = 1_000_000
# What a client asks for: the repository's other files are only for the computer that makes it.
SERVED = re.compile(r'config|summary|summary\.sig|(summaries|objects|deltas|delta-indexes|appstream)/.+')


def run(*command, **options):
    return subprocess.run([str(part) for part in command], check=True, capture_output=True, text=True, **options).stdout


def key_of(keys):
    listed = run('gpg', '--homedir', keys, '--list-secret-keys', '--with-colons')
    found = [line.split(':')[9] for line in listed.splitlines() if line.startswith('fpr:')]
    if not found:
        raise SystemExit(f'{keys} has no private key')
    return found[0]


def add(bundle, kept, keys, key):
    """Puts the bundle's build into the kept repository, on top of the one before, and signs it."""
    sign = (f'--gpg-sign={key}', f'--gpg-homedir={keys}')
    if not (kept / 'config').exists():
        kept.mkdir(parents=True, exist_ok=True)
        run('ostree', f'--repo={kept}', 'init', '--mode=archive-z2')
    with tempfile.TemporaryDirectory(dir=kept.parent) as work:
        run('ostree', f'--repo={work}', 'init', '--mode=archive-z2')
        run('flatpak', 'build-import-bundle', work, bundle)
        run('flatpak', 'build-commit-from', *sign, '--no-update-summary', f'--src-repo={work}', kept, REF)
    run('flatpak', 'build-update-repo', *sign, '--title=MyGS', '--default-branch=stable', f'--homepage={HOME}',
        '--generate-static-deltas', kept)
    # Only the newest version stays, with the small update from the one before.
    run('flatpak', 'build-update-repo', *sign, '--prune', '--prune-depth=0', kept)


def large_name(path):
    return hashlib.sha256(path.encode()).hexdigest()


def split(kept, output, address):
    site, large = output / 'site/flatpak', output / 'large'
    large.mkdir(parents=True)
    for source in sorted(p for p in kept.rglob('*') if p.is_file()):
        path = source.relative_to(kept).as_posix()
        if not SERVED.fullmatch(path):
            continue
        target = site / path if source.stat().st_size <= SMALL else large / large_name(path)
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(source, target)
    (site / 'large').write_text(address.rstrip('/') + '/\n')


def references(site, public):
    """The two files a person opens or adds. Each has the public key in it."""
    key = base64.b64encode(public).decode()
    (site / 'mygs.flatpakrepo').write_text(f'[Flatpak Repo]\nTitle=MyGS\nUrl={SITE}\nHomepage={HOME}\nGPGKey={key}\n')
    (site / 'MyGS.flatpakref').write_text(
        f'[Flatpak Ref]\nTitle=MyGS\nName={ID}\nBranch=stable\nUrl={SITE}\nSuggestRemoteName=mygs\nHomepage={HOME}\n'
        f'IsRuntime=false\nRuntimeRepo={FLATHUB}\nGPGKey={key}\n')


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('bundle', type=Path)
    parser.add_argument('kept', type=Path)
    parser.add_argument('output', type=Path)
    parser.add_argument('--keys', type=Path, required=True)
    parser.add_argument('--large', required=True, help='Where the files of large/ will be, https://github.com/.../download/<tag>/')
    args = parser.parse_args()
    if args.output.exists():
        parser.error(f'{args.output} already exists')
    if not args.large.startswith('https://github.com/my-game-station/'):
        parser.error('--large must be a release of ours')
    key = key_of(args.keys)
    add(args.bundle.resolve(), args.kept.resolve(), args.keys, key)
    split(args.kept, args.output, args.large)
    public = subprocess.run(['gpg', '--homedir', str(args.keys), '--export', key], check=True, capture_output=True).stdout
    references(args.output / 'site/flatpak', public)
    for folder in ('site', 'large'):
        files = [p for p in (args.output / folder).rglob('*') if p.is_file()]
        print(f'{folder}: {len(files)} files, {sum(p.stat().st_size for p in files)} bytes')


if __name__ == '__main__':
    main()
