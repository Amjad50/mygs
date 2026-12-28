"""Keep folders of the build machine out of everything that is published."""
from pathlib import Path
import zipfile


def neutral_paths(root, home=None):
    """Compiler settings that keep this machine's folders out of the programs. The last match counts."""
    names = ((home or Path.home(), '/build'), (root, '/build/mygs'))
    prefix_map = ' '.join(f'-ffile-prefix-map={folder}={name}' for folder, name in names)
    return {'RUSTFLAGS': ' '.join(f'--remap-path-prefix={folder}={name}' for folder, name in names),
            'CFLAGS': prefix_map, 'CXXFLAGS': prefix_map}


def refuse_home_paths(files, home=None):
    """A published program names no folder of the person who built it."""
    home = f'{home or Path.home()}/'.encode()
    named = []
    for path in files:
        data = path.read_bytes()
        if path.suffix in ('.apk', '.aab'):
            with zipfile.ZipFile(path) as apk:
                data = b''.join(apk.read(name) for name in apk.namelist())
        if home in data:
            named.append(path.name)
    if named:
        raise SystemExit(f'These files name the home folder of this machine: {", ".join(sorted(named))}')
