from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import components  # noqa: E402


class ComponentsTests(unittest.TestCase):
    def good(self):
        listed = []
        for name, (store, _, _, source) in components.ARCHIVES.items():
            listed.append({'store': store, 'name': name, 'version': '1', 'url': components.address(name, '1'),
                           'sha256': 'a' * 64, 'source': source()})
        for name, store in components.TOOLS.items():
            pin = components.package_tool.release(name)
            listed.append({'store': store, 'name': name, 'version': pin['version'],
                           'url': components.address(name, pin['version']), 'sha256': pin['assets']['x86_64']['sha256']})
        return listed

    def test_a_changed_source_an_old_tool_and_a_foreign_address_are_refused(self):
        self.assertEqual(components.problems(self.good()), [])
        for change, words in (({'source': 'old'}, 'its source changed'), ({'version': '2'}, 'the address does not belong')):
            listed = self.good()
            listed[0] |= change
            self.assertIn(words, components.problems(listed)[0])
        listed = self.good()
        listed[-1]['sha256'] = 'b' * 64
        self.assertIn('nile: differs', components.problems(listed)[0])
        self.assertEqual(components.problems(self.good()[1:]), ['steam-helper: not in the list'])

    def test_an_archive_repeats_byte_for_byte_and_keeps_what_runs(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            folder = root / 'core'
            (folder / 'native').mkdir(parents=True)
            (folder / 'native/run').write_text('program')
            (folder / 'native/run').chmod(0o755)
            (folder / 'left-over').write_text('never shipped')
            digests = set()
            for index in range(2):
                target = root / f'{index}.tar.zst'
                unpacked = components.pack(folder, 'steam-runtime', target, {'native/run'})
                plain = subprocess.run(['zstd', '-dc', str(target)], check=True, capture_output=True).stdout
                self.assertEqual(unpacked, len(plain))
                digests.add(components.digest(target))
                (folder / 'native/run').touch()
            self.assertEqual(len(digests), 1)
            listing = subprocess.run(['tar', '--zstd', '-tvf', str(target)], check=True, capture_output=True, text=True).stdout
            self.assertIn('-rwxr-xr-x', listing)
            self.assertIn('steam-runtime/native/run', listing)
            self.assertNotIn('left-over', listing)

    def test_a_part_naming_a_folder_of_the_build_machine_is_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'steam').mkdir()
            (root / 'steam/mygs-steam-helper').write_bytes(b'\0' + str(Path.home()).encode() + b'/src\0')
            entry = {'store': 'steam', 'name': 'steam-helper', 'version': '1', 'arch': 'x86_64'}
            with patch.object(components, 'RESOURCES', root), patch.object(components.package_steam, 'prepare'), \
                    patch.object(components.package_steam_core, 'prepare'), patch.dict(components.os.environ):
                with self.assertRaises(SystemExit):
                    components.build(root / 'out', [entry])

    def test_a_release_with_a_part_nobody_can_download_is_refused(self):
        with tempfile.TemporaryDirectory() as directory:
            part = Path(directory) / 'part'
            part.write_text('part')
            entry = {'name': 'nile', 'version': '1', 'url': part.as_uri(), 'sha256': components.digest(part)}
            components.refuse_unpublished([entry])
            for broken in ({'sha256': 'b' * 64}, {'url': part.with_name('gone').as_uri()}):
                with self.assertRaisesRegex(SystemExit, 'nile 1'):
                    components.refuse_unpublished([entry | broken])

    def test_the_appimage_gets_each_checked_part_as_mygs_would_unpack_it(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / 'core').mkdir()
            (root / 'core/run').write_text('program')
            components.pack(root / 'core', 'inside', root / 'core.tar.zst')
            for name in ('tool', 'LICENSE', 'provenance.json'):
                (root / name).write_text(name)
            listed = [{'store': store, 'name': name, 'version': '1', 'url': (root / file).as_uri(), 'sha256': components.digest(root / file)}
                      for store, name, file in (('steam', 'core', 'core.tar.zst'), ('gog', 'tool', 'tool'))]
            listed[0]['unpacked'] = 1
            components.lay_out(listed, root / 'out', root / 'cache')
            self.assertEqual({str(p.relative_to(root / 'out')) for p in (root / 'out').rglob('*') if p.is_file()},
                             {'steam/core-1/inside/run', 'gog/tool-1/tool', 'gog/tool-1/LICENSE', 'gog/tool-1/provenance.json'})
            self.assertTrue((root / 'out/gog/tool-1/tool').stat().st_mode & 0o100)
            (root / 'tool').write_text('changed')
            shutil.rmtree(root / 'cache')
            with self.assertRaisesRegex(SystemExit, 'does not match'):
                components.lay_out(listed[1:], root / 'again', root / 'cache')

    def test_a_published_part_is_never_built_again(self):
        entry = {'name': 'steam-core', 'version': '1', 'sha256': 'a' * 64}
        with tempfile.TemporaryDirectory() as directory, patch.dict(components.os.environ), \
                patch.object(components, 'published', return_value=True), \
                patch.object(components.package_steam_core, 'prepare') as prepare:
            self.assertEqual(components.build(Path(directory), [entry]), [entry])
        prepare.assert_not_called()

    def test_a_published_part_is_never_uploaded_again(self):
        with patch.object(components, 'published', return_value=True), \
                patch.object(components.subprocess, 'run') as run:
            components.publish(Path('/nowhere'), [entry | {'size': 1} for entry in self.good()])
        run.assert_not_called()


if __name__ == '__main__':
    unittest.main()
