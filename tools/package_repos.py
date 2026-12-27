#!/usr/bin/env python3
"""The signed package repositories for dnf, apt and pacman, made from the files of one release.

  package_repos.py sign <release folder> --keys <GnuPG folder>          signs the RPM in place and
                                                                        the Arch package, the deb and the Flatpak beside them, before the release is published
  package_repos.py index <release folder> <output folder> --keys <...>  writes the indexes and the public key

Only the indexes are ours to host: the packages stay on the GitHub release, where links/worker.js in the website repository
sends the package managers. The index covers the package's checksum, so a changed download is refused. The private key stays in
the GnuPG folder; the containers get it read-only and have no network."""
import argparse
import gzip
import hashlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import time

IMAGES = {
    'mygs-repo-tools:fedora45': 'FROM fedora:45\nRUN dnf -y install createrepo_c rpm-sign gnupg2 && dnf clean all\n',
    'mygs-repo-tools:arch': 'FROM archlinux:base\n',
}
SITE = 'https://repo.mygamestation.app'
REPO = f'''[mygs]
name=MyGS
baseurl={SITE}/fedora/x86_64
enabled=1
gpgcheck=1
repo_gpgcheck=1
gpgkey={SITE}/mygs.asc
metadata_expire=6h
'''
SOURCES = f'''Types: deb
URIs: {SITE}/ubuntu
Suites: ./
Architectures: amd64
Signed-By: /etc/apt/keyrings/mygs.asc
'''


def one(folder, pattern):
    found = sorted(folder.glob(pattern))
    if len(found) != 1:
        raise SystemExit(f'{folder} has {len(found)} files like {pattern}, not one')
    return found[0]


def container(image, keys, mounts, script):
    """Runs a script offline as this user, with a copy of the keys that goes away with the container."""
    if subprocess.run(['docker', 'image', 'inspect', image], capture_output=True).returncode:
        subprocess.run(['docker', 'build', '-q', '-t', image, '-'], input=IMAGES[image].encode(), check=True, stdout=subprocess.DEVNULL)
    command = ['docker', 'run', '--rm', '--network=none', '--user', f'{os.getuid()}:{os.getgid()}', '-e', 'HOME=/work',
               '-e', 'GNUPGHOME=/work/gnupg', '--tmpfs', f'/work:uid={os.getuid()},gid={os.getgid()},mode=700,exec', '-v', f'{keys}:/keys:ro']
    for source, target, mode in mounts:
        command += ['-v', f'{source}:{target}:{mode}']
    start = 'cp -r /keys /work/gnupg; chmod 700 /work/gnupg; rm -f /work/gnupg/S.*\n'
    subprocess.run(command + [image, 'sh', '-euc', start + script], check=True)


def gpg(keys, *arguments, data=None):
    return subprocess.run(['gpg', '--homedir', str(keys), '--batch', '--yes', *arguments], input=data, check=True, capture_output=True).stdout


def fingerprint(keys):
    lines = gpg(keys, '--list-secret-keys', '--with-colons').decode().splitlines()
    prints = [line.split(':')[9] for before, line in zip(lines, lines[1:]) if before.startswith('sec') and line.startswith('fpr')]
    if len(prints) != 1:
        raise SystemExit(f'{keys} holds {len(prints)} signing keys, not one')
    return prints[0]


def sign(dist, keys):
    rpm = one(dist, 'mygs-*.x86_64.rpm')
    container('mygs-repo-tools:fedora45', keys, [(dist, '/dist', 'rw')],
              f'rpmsign --define "_gpg_name {fingerprint(keys)}" --define "_openpgp_sign gpg" --addsign /dist/{rpm.name} >/dev/null\n')
    # pacman follows its package to the release and looks for the signature there. apt trusts the index alone, so the
    # deb's signature is for the step that writes it, and so is the Flatpak's (flatpak_repo.py).
    for pattern in ('mygs-*-x86_64.pkg.tar.zst', 'mygs_*_amd64.deb', 'MyGS-*-x86_64.flatpak'):
        package = one(dist, pattern)
        gpg(keys, '--detach-sign', '--output', f'{package}.sig', str(package))


def signed_bytes(path, keys):
    """The bytes of a file that carries a signature of the one signing key."""
    data = path.read_bytes()
    signature = Path(f'{path}.sig')
    checked = signature.is_file() and subprocess.run(
        ['gpg', '--homedir', str(keys), '--batch', '--status-fd', '1', '--verify', str(signature), '-'], input=data, capture_output=True)
    if not checked or checked.returncode or f' {fingerprint(keys)}' not in checked.stdout.decode().partition('VALIDSIG')[2]:
        raise SystemExit(f'{path.name} is not signed with this key')
    return data


def fedora(dist, out, keys):
    folder = out / 'fedora/x86_64'
    folder.mkdir(parents=True)
    rpm = one(dist, 'mygs-*.x86_64.rpm')
    container('mygs-repo-tools:fedora45', keys, [(dist, '/dist', 'ro'), (folder, '/out', 'rw')], f'''
gpg --batch --armor --export > /work/key; mkdir /work/db; rpmkeys --dbpath /work/db --import /work/key
rpmkeys --dbpath /work/db --define "_pkgverify_level signature" -K /dist/{rpm.name} >/dev/null || {{ echo "The RPM is not signed with this key" >&2; exit 1; }}
mkdir /work/repo; ln -s /dist/{rpm.name} /work/repo/
createrepo_c -q --no-database --general-compress-type=gz /work/repo
gpg --batch --armor --detach-sign /work/repo/repodata/repomd.xml
cp -r /work/repo/repodata /out/
''')
    (out / 'fedora/mygs.repo').write_text(REPO)


def control(data, name_of_deb):
    """The control file of a deb, whose parts are an ar archive."""
    if not data.startswith(b'!<arch>\n'):
        raise SystemExit(f'{name_of_deb} is not a deb')
    at = 8
    while at < len(data):
        name, size = data[at:at + 16].decode().strip().rstrip('/'), int(data[at + 48:at + 58])
        if name.startswith('control.tar'):
            with tempfile.TemporaryFile() as part:
                part.write(data[at + 60:at + 60 + size])
                part.seek(0)
                with tarfile.open(fileobj=part) as tar:
                    return next(tar.extractfile(m).read().decode() for m in tar if m.name.lstrip('./') == 'control')
        at += 60 + size + size % 2
    raise SystemExit(f'{name_of_deb} has no control file')


def ubuntu(dist, out, keys):
    folder = out / 'ubuntu'
    folder.mkdir()
    deb = one(dist, 'mygs_*_amd64.deb')
    data = signed_bytes(deb, keys)
    packages = (f'{control(data, deb.name).strip()}\nFilename: ./{deb.name}\nSize: {len(data)}\n'
                f'SHA256: {hashlib.sha256(data).hexdigest()}\n\n').encode()
    files = {'Packages': packages, 'Packages.gz': gzip.compress(packages, mtime=0)}
    release = ('Origin: MyGS\nLabel: MyGS\nSuite: ./\nArchitectures: amd64\n'
               f'Date: {time.strftime("%a, %d %b %Y %H:%M:%S +0000", time.gmtime())}\nSHA256:\n')
    for name, data in files.items():
        (folder / name).write_bytes(data)
        release += f' {hashlib.sha256(data).hexdigest()} {len(data)} {name}\n'
    (folder / 'InRelease').write_bytes(gpg(keys, '--clearsign', data=release.encode()))
    (folder / 'mygs.sources').write_text(SOURCES)


def arch(dist, out, keys):
    folder = out / 'arch/x86_64'
    folder.mkdir(parents=True)
    package = one(dist, 'mygs-*-x86_64.pkg.tar.zst')
    container('mygs-repo-tools:arch', keys, [(dist, '/dist', 'ro'), (folder, '/out', 'rw')], f'''
mkdir /work/repo; cd /work/repo; ln -s /dist/{package.name} .
gpg --batch --verify /dist/{package.name}.sig /dist/{package.name} 2>/dev/null || {{ echo "The Arch package is not signed with this key" >&2; exit 1; }}
repo-add -q --sign mygs.db.tar.gz {package.name} >/dev/null
for kind in db files; do cp mygs.$kind.tar.gz /out/mygs.$kind; cp mygs.$kind.tar.gz.sig /out/mygs.$kind.sig; done
''')


def index(dist, out, keys):
    """All three, or nothing: an output folder that is there is replaced only once everything worked."""
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='.repos-', dir=out.parent) as work:
        new = Path(work) / 'new'
        new.mkdir()
        (new / 'mygs.asc').write_bytes(gpg(keys, '--armor', '--export', fingerprint(keys)))
        fedora(dist, new, keys)
        ubuntu(dist, new, keys)
        arch(dist, new, keys)
        if out.exists():
            shutil.rmtree(out)
        new.rename(out)


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument('step', choices=('sign', 'index'))
    parser.add_argument('release', type=Path)
    parser.add_argument('output', type=Path, nargs='?')
    parser.add_argument('--keys', type=Path, required=True)
    args = parser.parse_args()
    if (args.step == 'index') != (args.output is not None):
        parser.error('index needs an output folder, sign takes none')
    if args.step == 'sign':
        sign(args.release.resolve(), args.keys.resolve())
    else:
        index(args.release.resolve(), args.output.resolve(), args.keys.resolve())


if __name__ == '__main__':
    sys.exit(main())
