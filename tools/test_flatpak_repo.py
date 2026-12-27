#!/usr/bin/env python3
"""The Flatpak repository's files, without Flatpak, keys or network."""
import base64
import configparser
from pathlib import Path
import tempfile
import unittest

import flatpak_repo
import release


class Split(unittest.TestCase):
    def test_large_files_get_plain_names_and_private_ones_stay_behind(self):
        with tempfile.TemporaryDirectory() as folder:
            kept, output = Path(folder) / 'kept', Path(folder) / 'out'
            big = 'deltas/Ab/c+d_e-F+g/0'
            for path, size in (('summary', 9), ('objects/00/11.filez', 9), (big, 1_000_001), ('config', 1),
                               ('refs/heads/app/x', 1), ('tmp/cache/y', 1), ('.lock', 0)):
                (kept / path).parent.mkdir(parents=True, exist_ok=True)
                (kept / path).write_bytes(b'x' * size)
            flatpak_repo.split(kept, output, 'https://github.com/my-game-station/mygs/releases/download/v1')
            site = output / 'site/flatpak'
            found = sorted(p.relative_to(site).as_posix() for p in site.rglob('*') if p.is_file())
            self.assertEqual(found, ['config', 'large', 'objects/00/11.filez', 'summary'])
            self.assertEqual((site / 'large').read_text(), 'https://github.com/my-game-station/mygs/releases/download/v1/\n')
            (large,) = (output / 'large').iterdir()
            self.assertEqual(large.name, flatpak_repo.large_name(big))
            self.assertRegex(large.name, r'^[0-9a-f]{64}$')

    def test_paths_that_a_release_would_give_one_name_stay_apart(self):
        names = {flatpak_repo.large_name(path) for path in ('deltas/a/b+c', 'deltas/a/b_c', 'deltas/a/b.c', 'deltas.a/b_c')}
        self.assertEqual(len(names), 4)


class Signature(unittest.TestCase):
    def test_a_bundle_without_our_signature_never_reaches_the_repository(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle, kept = Path(folder) / 'MyGS-1-x86_64.flatpak', Path(folder) / 'kept'
            bundle.write_bytes(b'x')
            with self.assertRaisesRegex(SystemExit, 'not signed with this key'):
                flatpak_repo.add(bundle, kept, Path(folder), 'key')
            self.assertFalse(kept.exists())


class References(unittest.TestCase):
    def test_both_files_lead_to_the_signed_repository(self):
        with tempfile.TemporaryDirectory() as folder:
            flatpak_repo.references(Path(folder), b'key')
            read = {}
            for name in ('mygs.flatpakrepo', 'MyGS.flatpakref'):
                read[name] = configparser.ConfigParser()
                read[name].read(Path(folder) / name)
            ref, repo = read['MyGS.flatpakref']['Flatpak Ref'], read['mygs.flatpakrepo']['Flatpak Repo']
            self.assertEqual((ref['Name'], ref['Url']), (release.FLATPAK_ID, repo['Url']))
            for section in (ref, repo):
                self.assertEqual(base64.b64decode(section['GPGKey']), b'key')
            self.assertEqual(ref['RuntimeRepo'], release.FLATHUB)


if __name__ == '__main__':
    unittest.main()
