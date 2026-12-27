#!/usr/bin/env python3
"""Build the store parts MyGS downloads when a store needs them, and check that stores/components.json names exactly
those. Each part is a release of its own in the components repository and is never replaced: a changed part gets a new
version. --publish uploads the parts that are not there yet."""
import argparse
import hashlib
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import time
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'apps/desktop/tools'))
from build_paths import neutral_paths, refuse_home_paths  # noqa: E402
import package_steam  # noqa: E402
import package_steam_core  # noqa: E402
import package_tool  # noqa: E402

REPOSITORY = 'my-game-station/components'
LIST = ROOT / 'stores/components.json'
RESOURCES = ROOT / 'local/desktop-resources'
ARCH = 'x86_64'
TOOLS = {'legendary': 'epic', 'gogdl': 'gog', 'nile': 'amazon'}


def digest(path):
    with Path(path).open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def helper_source():
    return package_steam.build_identity(check_bun=False)['inputs']


def core_source():
    identity = package_steam_core.source_identity(package_steam_core.SOURCE)
    setup = digest(package_steam_core.TOOLS / 'package_steam_runtime.py')
    return hashlib.sha256((identity + setup).encode()).hexdigest()


# name: (store, folder under local/desktop-resources, folder inside the archive, identity of the source it is built from)
ARCHIVES = {'steam-helper': ('steam', 'steam', '', helper_source),
            'steam-core': ('steam', 'steam-runtime', 'steam-runtime', core_source)}


def file_name(name, version):
    return f'{name}-{version}-{ARCH}' + ('.tar.zst' if name in ARCHIVES else '')


def address(name, version):
    return f'https://github.com/{REPOSITORY}/releases/download/{name}-{version}/{file_name(name, version)}'


def pack(folder, inside, output, only=None):
    """A tar.zst with the same bytes for the same files. Returns the size it unpacks to, tar headers included."""
    plain = output.with_suffix('')
    with tarfile.open(plain, 'w', format=tarfile.GNU_FORMAT) as archive:
        for path in sorted(p for p in folder.rglob('*') if p.is_file()):
            relative = path.relative_to(folder)
            if path.is_symlink():
                raise ValueError(f'A store part has no links: {relative}')
            if only and str(relative) not in only:
                continue
            info = tarfile.TarInfo(str(Path(inside) / relative))
            info.size = path.stat().st_size
            info.mode = 0o755 if path.stat().st_mode & 0o111 else 0o644
            with path.open('rb') as stream:
                archive.addfile(info, stream)
    unpacked = plain.stat().st_size
    # A window of 128 MB is the most a decoder accepts without being told.
    subprocess.run(['zstd', '-q', '-f', '-19', '--long=27', '-T0', '--rm', str(plain), '-o', str(output)], check=True)
    return unpacked


def entries(path=None):
    return json.loads((path or LIST).read_text())['components']


def problems(components, resources=None):
    """What keeps this list from describing the parts this source builds."""
    resources = resources or RESOURCES
    found = []
    for entry in components:
        name, version = entry['name'], entry['version']
        if entry['url'] != address(name, version):
            found.append(f'{name}: the address does not belong to version {version}')
        if name in ARCHIVES:
            if entry.get('source') != ARCHIVES[name][3]():
                found.append(f'{name}: its source changed. Raise its version in stores/components.json and run tools/components.py --build')
        else:
            pin = package_tool.release(name)
            if (version, entry['sha256']) != (pin['version'], pin['assets'][ARCH]['sha256']):
                found.append(f'{name}: differs from {name}-package.json')
    missing = {*ARCHIVES, *TOOLS} - {entry['name'] for entry in components}
    return found + [f'{name}: not in the list' for name in sorted(missing)]


def build(output, components):
    """Write every part of `components` into output/<name>-<version>/ and return the entries as built."""
    os.environ.update(neutral_paths(ROOT))
    built = []
    for entry in components:
        name, version = entry['name'], entry['version']
        if entry.get('sha256') and published(entry):
            # Built again its bytes would differ, and nobody could download them under this version.
            built.append(entry)
            continue
        folder = output / f'{name}-{version}'
        shutil.rmtree(folder, ignore_errors=True)
        folder.mkdir(parents=True)
        target = folder / file_name(name, version)
        entry = {key: entry[key] for key in ('store', 'name', 'version', 'arch')} | {'url': address(name, version)}
        if name in ARCHIVES:
            _, resources, inside, source = ARCHIVES[name]
            (package_steam if name == 'steam-helper' else package_steam_core).prepare(RESOURCES / resources)
            only = package_steam.PACKAGE_FILES if name == 'steam-helper' else None
            # Before packing: a check of the packed file would find nothing.
            refuse_home_paths(p for p in (RESOURCES / resources).rglob('*') if p.is_file() and (not only or p.name in only))
            unpacked = pack(RESOURCES / resources, inside, target, only)
            entry |= {'sha256': digest(target), 'size': target.stat().st_size, 'unpacked': unpacked, 'source': source()}
        else:
            package_tool.prepare(name, RESOURCES / TOOLS[name])
            shutil.copy2(RESOURCES / TOOLS[name] / name, target)
            refuse_home_paths([target])
            for extra in ('LICENSE', 'provenance.json'):
                shutil.copy2(RESOURCES / TOOLS[name] / extra, folder / extra)
            entry |= {'sha256': digest(target), 'size': target.stat().st_size}
        built.append(entry)
    return built


def fetched(url, sha256, cache):
    """A published file, kept in `cache` by its checksum."""
    path = cache / sha256
    if not path.is_file() or digest(path) != sha256:
        cache.mkdir(parents=True, exist_ok=True)
        staged = path.with_suffix('.part')
        with urllib.request.urlopen(url, timeout=300) as reply, staged.open('wb') as out:
            shutil.copyfileobj(reply, out)
        if digest(staged) != sha256:
            raise SystemExit(f'{url} does not match its checksum in stores/components.json')
        staged.replace(path)
    return path


def lay_out(components, target, cache):
    """The published parts in target/<store>/<name>-<version>/, as MyGS has them after its own download."""
    for entry in components:
        name, version = entry['name'], entry['version']
        folder = target / entry['store'] / f'{name}-{version}'
        folder.mkdir(parents=True)
        part = fetched(entry['url'], entry['sha256'], cache)
        if 'unpacked' in entry:
            subprocess.run(['tar', '--zstd', '-xf', str(part), '-C', str(folder)], check=True)
            continue
        shutil.copyfile(part, folder / name)
        (folder / name).chmod(0o755)
        # The archives have their licences and sources inside; these programs have them beside them.
        for extra in ('LICENSE', 'provenance.json'):
            with urllib.request.urlopen(entry['url'].rpartition('/')[0] + f'/{extra}', timeout=60) as reply:
                (folder / extra).write_bytes(reply.read())


def source_archive(name):
    """The source of a GPL tool at the commit its program was built from."""
    pin = package_tool.release(name)
    repository = pin['source_url'].split('/tree/')[0]
    return f"{repository}/archive/{pin['source_commit']}.tar.gz"


def published(entry):
    """Whether the part can be downloaded and is the one in the list."""
    try:
        with urllib.request.urlopen(entry['url'], timeout=60) as reply:
            return hashlib.file_digest(io.BufferedReader(reply), 'sha256').hexdigest() == entry['sha256']
    except OSError:
        return False


def refuse_unpublished(components):
    missing = [f"{e['name']} {e['version']}" for e in components if not published(e)]
    if missing:
        raise SystemExit(f"Publish these store parts first (tools/components.py --publish): {', '.join(missing)}")


def publish(output, components):
    for entry in components:
        tag = f"{entry['name']}-{entry['version']}"
        if published(entry):
            print(f'{tag}: already there')
            continue
        folder = output / tag
        if digest(folder / file_name(entry['name'], entry['version'])) != entry['sha256']:
            raise SystemExit(f'{tag}: the built file is not the one in the list')
        if entry['name'] in TOOLS:
            with urllib.request.urlopen(source_archive(entry['name']), timeout=120) as reply:
                (folder / f'{tag}-source.tar.gz').write_bytes(reply.read())
        # gh refuses a tag that exists, so a published part is never replaced.
        subprocess.run(['gh', 'release', 'create', tag, '--repo', REPOSITORY, '--title', f"{entry['name']} {entry['version']}",
                        '--notes', 'Downloaded by MyGS when a store needs it.', *sorted(map(str, folder.iterdir()))], check=True)
    # GitHub serves a new file from everywhere only after some seconds.
    for _ in range(12):
        if all(map(published, components)):
            return
        time.sleep(10)
    refuse_unpublished(components)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--build', action='store_true', help='Build the parts and write their checksums into the list')
    parser.add_argument('--publish', action='store_true', help='Upload the built parts that are not published yet')
    parser.add_argument('--output', type=Path, default=ROOT / 'local/dist/components')
    args = parser.parse_args()
    if args.build:
        LIST.write_text(json.dumps({'format': 1, 'components': build(args.output, entries())}, indent=2) + '\n')
    found = problems(entries())
    if found:
        raise SystemExit('\n'.join(found))
    if args.publish:
        publish(args.output, entries())
    for entry in entries():
        print(f"{entry['name']} {entry['version']}: {entry['size'] / 1e6:.1f} MB")


if __name__ == '__main__':
    main()
