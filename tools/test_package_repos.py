import gzip
import hashlib
import io
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest

import package_repos


def deb(path, text):
    part = io.BytesIO()
    with tarfile.open(fileobj=part, mode='w:gz') as tar:
        info = tarfile.TarInfo('./control')
        info.size = len(text)
        tar.addfile(info, io.BytesIO(text.encode()))
    out = b'!<arch>\n'
    for name, data in (('debian-binary', b'2.0\n'), ('control.tar.gz', part.getvalue()), ('data.tar.xz', b'odd')):
        out += f'{name:<16}{0:<12}{0:<6}{0:<6}{100644:<8}{len(data):<10}`\n'.encode() + data + b'\n' * (len(data) % 2)
    path.write_bytes(out)


class PackageReposTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.keys, self.dist, self.out = (self.root / name for name in ('keys', 'dist', 'out'))
        for path in (self.keys, self.dist, self.out):
            path.mkdir(mode=0o700)
        self.key('one')

    def key(self, name):
        subprocess.run(['gpg', '--homedir', self.keys, '--batch', '--passphrase', '', '--quick-generate-key', name, 'ed25519', 'sign', 'never'],
                       check=True, capture_output=True)

    def sign(self, file):
        package_repos.gpg(self.keys, '--detach-sign', '--output', f'{file}.sig', str(file))

    def test_a_deb_changed_after_signing_or_never_signed_gets_no_index(self):
        file = self.dist / 'mygs_1.2.3-1_amd64.deb'
        deb(file, 'Package: mygs\n')
        with self.assertRaisesRegex(SystemExit, 'not signed'):
            package_repos.ubuntu(self.dist, self.out, self.keys)
        self.sign(file)
        file.write_bytes(file.read_bytes() + b'more')
        (self.out / 'ubuntu').rmdir()
        with self.assertRaisesRegex(SystemExit, 'not signed'):
            package_repos.ubuntu(self.dist, self.out, self.keys)
        self.assertEqual(list((self.out / 'ubuntu').iterdir()), [])

    def test_the_apt_index_names_the_package_with_its_checksum_and_is_signed(self):
        file = self.dist / 'mygs_1.2.3-1_amd64.deb'
        deb(file, 'Package: mygs\nVersion: 1.2.3-1\nArchitecture: amd64\n')
        self.sign(file)
        package_repos.ubuntu(self.dist, self.out, self.keys)
        packages = (self.out / 'ubuntu/Packages').read_bytes()
        self.assertEqual(packages.decode(), 'Package: mygs\nVersion: 1.2.3-1\nArchitecture: amd64\nFilename: ./mygs_1.2.3-1_amd64.deb\n'
                         f'Size: {file.stat().st_size}\nSHA256: {hashlib.sha256(file.read_bytes()).hexdigest()}\n\n')
        self.assertEqual(gzip.decompress((self.out / 'ubuntu/Packages.gz').read_bytes()), packages)
        release = package_repos.gpg(self.keys, '--decrypt', str(self.out / 'ubuntu/InRelease')).decode()
        self.assertIn(f' {hashlib.sha256(packages).hexdigest()} {len(packages)} Packages\n', release)

    def test_two_packages_or_two_keys_stop_it(self):
        for name in ('mygs_1.2.3-1_amd64.deb', 'mygs_1.2.4-1_amd64.deb'):
            deb(self.dist / name, 'Package: mygs\n')
        with self.assertRaises(SystemExit):
            package_repos.ubuntu(self.dist, self.out, self.keys)
        self.key('two')
        with self.assertRaises(SystemExit):
            package_repos.fingerprint(self.keys)

    def test_a_file_that_is_no_deb_stops_it(self):
        path = self.dist / 'mygs_1.2.3-1_amd64.deb'
        path.write_bytes(b'not a package')
        with self.assertRaises(SystemExit):
            package_repos.control(path.read_bytes(), path.name)


if __name__ == '__main__':
    unittest.main()
