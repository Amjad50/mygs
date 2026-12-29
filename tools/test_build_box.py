#!/usr/bin/env python3
"""The build box's command line, without Docker."""
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import build_box


class BuildBox(unittest.TestCase):
    def test_only_build_settings_go_in_and_no_path_of_this_machine_is_seen_inside(self):
        root, folder = Path('/src/mygs'), Path('/cache')
        line = build_box.command(root, ['cargo', 'build'], {'CARGO_PROFILE_RELEASE_LTO': 'fat', 'GH_TOKEN': 'secret', 'CUDA_PATH': '/none'}, folder)
        self.assertEqual(line[-3:], [build_box.image(), 'cargo', 'build'])
        self.assertIn('/src/mygs:/build/mygs', line)
        self.assertIn('CARGO_PROFILE_RELEASE_LTO=fat', line)
        self.assertIn(f'CARGO_TARGET_DIR=/build/mygs/target/{build_box.target(root).name}', line)
        self.assertEqual([part for part in line if '/src' in part], ['/src/mygs:/build/mygs'])
        self.assertNotIn('secret', ' '.join(line))
        self.assertNotIn('/opt/cuda', ' '.join(line))

    def test_the_cuda_headers_go_in_where_the_build_looks_for_them(self):
        with tempfile.TemporaryDirectory() as directory:
            include = Path(directory).resolve() / 'include'
            include.mkdir()
            (include / 'cuda.h').touch()
            line = build_box.command(Path('/src'), ['true'], {'CUDA_PATH': directory}, Path('/cache'))
        self.assertIn(f'{include}:/opt/cuda/include:ro', line)

    def test_a_changed_recipe_reuses_no_image_and_no_build(self):
        with tempfile.TemporaryDirectory() as directory:
            changed = Path(directory) / 'Dockerfile'
            changed.write_text('FROM other')
            before = build_box.image(), build_box.target(Path('/src'))
            with patch.object(build_box, 'DOCKERFILE', changed):
                self.assertNotIn(build_box.image(), before)
                self.assertNotIn(build_box.target(Path('/src')), before)


if __name__ == '__main__':
    unittest.main()
