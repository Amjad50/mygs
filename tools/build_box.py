#!/usr/bin/env python3
"""Run a build command in the release's build box: an older system (dependencies/build-box/Dockerfile), so that the
programs start on every system that is at least as new. Needs Docker. For example:
    tools/build_box.py python3 dependencies/gamescope-pts/build.py --output local/runtime/streamscope"""
import hashlib
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
DOCKERFILE = ROOT / 'dependencies/build-box/Dockerfile'
PASSED = ('CARGO_BUILD_JOBS', 'CARGO_PROFILE_RELEASE_LTO', 'CARGO_PROFILE_RELEASE_CODEGEN_UNITS')


def cache():
    return Path(os.environ.get('XDG_CACHE_HOME') or Path.home() / '.cache') / 'mygs-release/build-box'


def recipe():
    """Names the image and its build folders, so a changed recipe reuses nothing that an older one built."""
    return hashlib.sha256(DOCKERFILE.read_bytes()).hexdigest()[:12]


def image():
    return f'mygs-build-box:{recipe()}'


def target(root):
    """Cargo's folder: a program built outside the box is never taken for one of the box."""
    return root / 'target' / f'build-box-{recipe()}'


def command(root, args, env, folder):
    """Inside, the checkout and the downloads have neutral paths, so no program names a folder of this machine.
    Give paths relative to the checkout. `folder` keeps downloads and build folders between runs."""
    home = f'/build/cache/{recipe()}'
    line = ['docker', 'run', '--rm', '--init', '--user', f'{os.getuid()}:{os.getgid()}', '-v', f'{root}:/build/mygs',
            '-v', f'{folder}:/build/cache', '-w', '/build/mygs', '-e', f'HOME={home}', '-e', 'CARGO_HOME=/build/cache/cargo',
            '-e', f'CARGO_TARGET_DIR=/build/mygs/{target(root).relative_to(root)}']
    # The headers of NVIDIA's encoder are not in Ubuntu.
    cuda = Path(env.get('CUDA_PATH') or '/opt/cuda') / 'include'
    if (cuda / 'cuda.h').is_file():
        line += ['-v', f'{cuda.resolve()}:/opt/cuda/include:ro']
    for name in PASSED:
        if name in env:
            line += ['-e', f'{name}={env[name]}']
    return [*line, image(), *map(str, args)]


def run(root, args, env=None):
    name, folder = image(), cache()
    (folder / recipe()).mkdir(parents=True, exist_ok=True)
    if subprocess.run(['docker', 'image', 'inspect', name], capture_output=True).returncode:
        subprocess.run(['docker', 'build', '-t', name, '-'], input=DOCKERFILE.read_bytes(), check=True)
    subprocess.run(command(root, args, os.environ if env is None else env, folder), check=True)


if __name__ == '__main__':
    if len(sys.argv) < 2:
        raise SystemExit(__doc__)
    try:
        run(ROOT, sys.argv[1:])
    except subprocess.CalledProcessError as error:
        raise SystemExit(error.returncode)
