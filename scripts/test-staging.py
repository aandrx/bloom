#!/usr/bin/env python3
"""Tests for scripts/stage-prefix using temporary prefixes and fake payloads."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest

SOURCE_SCRIPT = Path(__file__).resolve().parent / 'stage-prefix'
# Opt-in: a prebuilt real launcher enables the staged-prefix `--doctor` smoke.
# The staging unit tests above need no build and no launcher. A directory with
# real bloom, bloom-tui, bloomd and bloom-gpui binaries additionally enables the
# synthetic real-binary staging + doctor smoke below.
LAUNCHER_ENV = 'BLOOM_STAGING_LAUNCHER'
LAUNCHER = os.environ.get(LAUNCHER_ENV, '').strip()
REAL_BIN_DIR_ENV = 'BLOOM_STAGING_BIN_DIR'
REAL_BIN_DIR = os.environ.get(REAL_BIN_DIR_ENV, '').strip()


class StagingTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-stage-')
        self.root = Path(self.temp.name)
        self.source = self.root / 'source'
        (self.source / 'scripts').mkdir(parents=True)
        shutil.copy2(SOURCE_SCRIPT, self.source / 'scripts' / 'stage-prefix')
        self.bin = self.root / 'build-bin'
        self.bin.mkdir()
        for name in ('bloom', 'bloom-tui', 'bloomd'):
            path = self.bin / name
            path.write_text(f'#!/bin/sh\n# fake {name}\necho {name}\n')
            path.chmod(0o755)
        self.prefix = self.root / 'prefix'
        (self.source / 'LICENSE').write_text('MIT License\n')
        notices = self.source / 'third-party-notices'
        (notices / 'licenses').mkdir(parents=True)
        (notices / 'README.md').write_text('# notices\n')
        (notices / 'licenses' / 'example-LICENSE').write_text('MIT\n')

    def tearDown(self):
        self.temp.cleanup()

    def make_sidecar(self):
        sidecar = self.source / 'ext' / 'bloom-engine-sidecar'
        dart = sidecar / 'dart'
        (dart / 'bin').mkdir(parents=True)
        (dart / 'lib' / 'upstream').mkdir(parents=True)
        (dart / 'bin' / 'bloom_engine.dart').write_text('void main() {}\n')
        (dart / 'lib' / 'protocol.dart').write_text('class Protocol {}\n')
        (dart / 'lib' / 'upstream' / 'api.dart').write_text('class Api {}\n')
        (dart / 'lib' / 'upstream' / 'LICENSE').write_text('Apache License\n')
        (dart / 'lib' / 'upstream' / 'NOTICE').write_text('OpenBubbles\n')
        (dart / 'pubspec.yaml').write_text('name: bloom_engine_sidecar\n')
        (dart / 'pubspec.lock').write_text('packages: {}\n')
        (dart / '.dart_tool').mkdir()
        (dart / '.dart_tool' / 'package_config.json').write_text('{}\n')
        (dart / 'build').mkdir()
        (dart / 'build' / 'generated.dart').write_text('// generated\n')
        (dart / '.packages').write_text('cache\n')
        (sidecar / 'ATTRIBUTION').write_text(
            'Generated Dart bindings from OpenBubbles, public release tag '
            'v1.15.0+205, commit 852c9910f456492f7f840ac4ff2a8bad7a1ee8c8.\n')
        return sidecar / 'dart'

    def run_script(self, *args, env=None):
        command = [sys.executable, str(self.source / 'scripts' / 'stage-prefix')]
        if env is None:
            env = {key: value for key, value in os.environ.items()
                   if key not in ('BLOOM_ENGINE_LIBRARY', 'BLOOM_ENGINE_SCRIPT')}
        return subprocess.run(command + list(args), capture_output=True,
                              text=True, env=env)

    def manifest(self):
        path = self.prefix / 'stage-manifest.json'
        return json.loads(path.read_text())

    def assert_mode(self, path):
        self.assertEqual(path.stat().st_mode & 0o777, 0o755, str(path))

    def test_missing_third_party_notices_are_refused(self):
        shutil.rmtree(self.source / 'third-party-notices')
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix))
        self.assertEqual(result.returncode, 1)
        self.assertIn('third-party notices bundle is missing', result.stderr)

    def test_missing_root_license_is_refused(self):
        (self.source / 'LICENSE').unlink()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix))
        self.assertEqual(result.returncode, 1)
        self.assertIn('root LICENSE is missing', result.stderr)

    def test_happy_path_layout_modes_and_manifest_digests(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix))
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ('bloom', 'bloom-tui', 'bloomd'):
            staged = self.prefix / 'bin' / name
            self.assertTrue(staged.is_file())
            self.assert_mode(staged)
            self.assertEqual(staged.read_bytes(), (self.bin / name).read_bytes())
        manifest = self.manifest()
        self.assertEqual(manifest['schema_version'], 1)
        self.assertIsNone(manifest['attribution'])
        entries = manifest['entries']
        self.assertEqual([entry['path'] for entry in entries],
                         ['LICENSE', 'bin/bloom', 'bin/bloom-tui', 'bin/bloomd',
                          'share/bloom/third-party-notices/README.md',
                          'share/bloom/third-party-notices/licenses/example-LICENSE'])
        for entry in entries:
            staged = self.prefix / entry['path']
            expected_mode = 0o644 if (entry['path'] in ('LICENSE', 'NOTICE', 'ATTRIBUTION')
                                       or 'third-party-notices/' in entry['path']) else 0o755
            self.assertEqual(entry['mode'], expected_mode)
            self.assertEqual(entry['sha256'],
                             hashlib.sha256(staged.read_bytes()).hexdigest())

    def test_sidecar_staging_excludes_artifacts_and_records_attribution(self):
        self.make_sidecar()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-sidecar')
        self.assertEqual(result.returncode, 0, result.stderr)
        engine = self.prefix / 'share' / 'bloom' / 'engine'
        self.assertTrue((engine / 'bin' / 'bloom_engine.dart').is_file())
        self.assertTrue((engine / 'lib' / 'upstream' / 'api.dart').is_file())
        self.assertTrue((engine / 'lib' / 'upstream' / 'LICENSE').is_file())
        self.assertTrue((engine / 'lib' / 'upstream' / 'NOTICE').is_file())
        self.assertTrue((engine / 'pubspec.yaml').is_file())
        self.assertTrue((engine / 'ATTRIBUTION').is_file())
        self.assert_mode(engine / 'bin' / 'bloom_engine.dart')
        for name in ('ATTRIBUTION', 'lib/upstream/LICENSE', 'lib/upstream/NOTICE'):
            self.assertEqual((engine / name).stat().st_mode & 0o777, 0o644, name)
        self.assertFalse((engine / '.dart_tool').exists())
        self.assertFalse((engine / 'build').exists())
        self.assertFalse((engine / '.packages').exists())
        manifest = self.manifest()
        self.assertEqual(manifest['attribution']['tag'], 'v1.15.0+205')
        self.assertEqual(manifest['attribution']['commit'],
                         '852c9910f456492f7f840ac4ff2a8bad7a1ee8c8')
        self.assertIn('share/bloom/engine/ATTRIBUTION',
                      [entry['path'] for entry in manifest['entries']])
        self.assertIn('BLOOM_ENGINE_SCRIPT=', result.stdout)
        self.assertIn('dart pub get', result.stdout)

    def test_dry_run_writes_nothing(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix), '--dry-run')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.prefix.exists())
        self.assertIn('would copy bin/bloom', result.stdout)
        self.assertIn('nothing written', result.stdout)

    def test_non_empty_prefix_refused_without_force_and_accepted_with_it(self):
        self.prefix.mkdir()
        (self.prefix / 'keep.txt').write_text('keep\n')
        refused = self.run_script('--bin-dir', str(self.bin),
                                  '--prefix', str(self.prefix))
        self.assertEqual(refused.returncode, 1)
        self.assertIn('not empty', refused.stderr)
        self.assertFalse((self.prefix / 'bin').exists())
        accepted = self.run_script('--bin-dir', str(self.bin),
                                   '--prefix', str(self.prefix), '--force')
        self.assertEqual(accepted.returncode, 0, accepted.stderr)
        self.assertTrue((self.prefix / 'keep.txt').is_file())
        self.assertTrue((self.prefix / 'bin' / 'bloom').is_file())

    def test_prefix_inside_source_tree_refused(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.source / 'install'))
        self.assertEqual(result.returncode, 1)
        self.assertIn('source tree', result.stderr)
        self.assertFalse((self.source / 'install').exists())

    def test_prefix_with_state_store_or_registration_refused(self):
        markers = {'state': True, 'store.db': False,
                   'share/bloom/registration.json': False}
        for marker, is_dir in markers.items():
            with self.subTest(marker=marker):
                shutil.rmtree(self.prefix, ignore_errors=True)
                target = self.prefix / marker
                if is_dir:
                    target.mkdir(parents=True)
                else:
                    target.parent.mkdir(parents=True)
                    target.write_text('synthetic\n')
                result = self.run_script('--bin-dir', str(self.bin),
                                         '--prefix', str(self.prefix))
                self.assertEqual(result.returncode, 1)
                self.assertIn('state or registration', result.stderr)
                self.assertFalse((self.prefix / 'bin').exists())

    def test_versioned_shared_library_refused(self):
        dart = self.make_sidecar()
        (dart / 'lib' / 'librust_lib_bluebubbles.so.1').write_text('binary\n')
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-sidecar')
        self.assertEqual(result.returncode, 1)
        self.assertIn('shared library', result.stderr)
        self.assertFalse((self.prefix / 'share' / 'bloom' / 'engine' / 'lib'
                          / 'librust_lib_bluebubbles.so.1').exists())

    def test_engine_library_inside_prefix_refused(self):
        library = self.prefix / 'lib' / 'librust_lib_bluebubbles.so'
        library.parent.mkdir(parents=True)
        library.write_text('binary\n')
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 env={**{k: v for k, v in os.environ.items()},
                                      'BLOOM_ENGINE_LIBRARY': str(library)})
        self.assertEqual(result.returncode, 1)
        self.assertIn('must stay external', result.stderr)

    def test_prefix_path_that_is_a_file_refused(self):
        self.prefix.write_text('not a directory\n')
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix))
        self.assertEqual(result.returncode, 1)
        self.assertIn('not a directory', result.stderr)
        self.assertEqual(self.prefix.read_text(), 'not a directory\n')

    def test_missing_binary_refused(self):
        (self.bin / 'bloomd').unlink()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix))
        self.assertEqual(result.returncode, 1)
        self.assertIn('missing binary', result.stderr)
        self.assertFalse(self.prefix.exists())

    def test_missing_sidecar_tree_refused(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-sidecar')
        self.assertEqual(result.returncode, 1)
        self.assertIn('sidecar source tree', result.stderr)
        self.assertFalse(self.prefix.exists())

    def add_fake_gui(self):
        path = self.bin / 'bloom-gpui'
        path.write_text('#!/bin/sh\n# fake bloom-gpui\necho bloom-gpui\n')
        path.chmod(0o755)

    def test_missing_gui_binary_refused_with_with_gui(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix), '--with-gui')
        self.assertEqual(result.returncode, 1)
        self.assertIn('missing binary', result.stderr)
        self.assertIn('bloom-gpui', result.stderr)
        self.assertFalse(self.prefix.exists())

    def test_with_gui_stages_fourth_binary_layout_mode_and_manifest(self):
        self.add_fake_gui()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix), '--with-gui')
        self.assertEqual(result.returncode, 0, result.stderr)
        for name in ('bloom', 'bloom-tui', 'bloomd', 'bloom-gpui'):
            staged = self.prefix / 'bin' / name
            self.assertTrue(staged.is_file())
            self.assert_mode(staged)
            self.assertEqual(staged.read_bytes(), (self.bin / name).read_bytes())
        manifest = self.manifest()
        entries = {entry['path']: entry for entry in manifest['entries']}
        self.assertEqual(
            sorted(entries),
            ['LICENSE', 'bin/bloom', 'bin/bloom-gpui', 'bin/bloom-tui',
             'bin/bloomd', 'share/bloom/third-party-notices/README.md',
             'share/bloom/third-party-notices/licenses/example-LICENSE'])
        gui_entry = entries['bin/bloom-gpui']
        self.assertEqual(gui_entry['mode'], 0o755)
        self.assertEqual(
            gui_entry['sha256'],
            hashlib.sha256((self.prefix / 'bin/bloom-gpui').read_bytes()).hexdigest())

    def test_dry_run_with_gui_lists_the_fourth_binary(self):
        self.add_fake_gui()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-gui', '--dry-run')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertFalse(self.prefix.exists())
        self.assertIn('would copy bin/bloom-gpui (mode 755)', result.stdout)
        self.assertIn('nothing written', result.stdout)

    def test_dry_run_with_gui_still_refuses_missing_gui(self):
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-gui', '--dry-run')
        self.assertEqual(result.returncode, 1)
        self.assertIn('bloom-gpui', result.stderr)
        self.assertFalse(self.prefix.exists())

    def test_manifest_contains_no_absolute_or_home_paths(self):
        self.make_sidecar()
        result = self.run_script('--bin-dir', str(self.bin),
                                 '--prefix', str(self.prefix),
                                 '--with-sidecar')
        self.assertEqual(result.returncode, 0, result.stderr)
        text = (self.prefix / 'stage-manifest.json').read_text()
        self.assertNotIn(str(self.root), text)
        self.assertNotIn(str(Path.home()), text)

        def walk(value):
            if isinstance(value, dict):
                for item in value.values():
                    walk(item)
            elif isinstance(value, list):
                for item in value:
                    walk(item)
            elif isinstance(value, str):
                self.assertFalse(value.startswith('/'), value)

        walk(json.loads(text))

    def make_doctor_root(self, root):
        """Private directories and fixtures for one staged-prefix doctor run."""
        for name in ('home', 'data', 'state', 'config', 'runtime', 'path', 'cwd'):
            directory = root / 'env' / name
            directory.mkdir(parents=True, exist_ok=True)
            directory.chmod(0o700)
        library = root / 'external' / 'librust_lib_bluebubbles.so'
        library.parent.mkdir(parents=True, exist_ok=True)
        library.write_bytes(b'synthetic engine library fixture\n')
        state = root / 'external' / 'engine-state'
        state.mkdir(parents=True, exist_ok=True)
        state.chmod(0o700)
        marker = root / 'executed-markers'
        dart = root / 'external' / 'dart'
        dart.write_text(f'#!/bin/sh\nprintf "%s\\n" "$0" >> "{marker}"\n')
        dart.chmod(0o755)
        env_root = root / 'env'
        store = root / 'store' / 'store.db'
        socket = env_root / 'runtime' / 'daemon.sock'
        env = {
            'HOME': str(env_root / 'home'),
            'XDG_DATA_HOME': str(env_root / 'data'),
            'XDG_STATE_HOME': str(env_root / 'state'),
            'XDG_CONFIG_HOME': str(env_root / 'config'),
            'XDG_RUNTIME_DIR': str(env_root / 'runtime'),
            # No system PATH: companions must resolve as staged siblings, and
            # the optional `flatpak info` probe must not reach the host.
            'PATH': str(env_root / 'path'),
            'LC_ALL': 'C',
            'TZ': 'UTC',
            'BLOOM_ENGINE_LIBRARY': str(library),
            'BLOOM_ENGINE_STATE': str(state),
            'BLOOM_DART_EXECUTABLE': str(dart),
            'BLOOM_STORE_PATH': str(store),
            'BLOOM_SOCKET_PATH': str(socket),
        }
        return env, marker, store, socket, env_root / 'cwd'

    def write_companion(self, path, marker):
        path.write_text(f'#!/bin/sh\nprintf "%s\\n" "$0" >> "{marker}"\nexit 0\n')
        path.chmod(0o755)

    def run_doctor(self, executable, env, cwd):
        return subprocess.run([str(executable), '--doctor'], capture_output=True,
                              text=True, env=env, cwd=str(cwd), timeout=120)

    @unittest.skipUnless(LAUNCHER, f'{LAUNCHER_ENV} is not set; skipping the '
                                   'staged-prefix doctor smoke')
    def test_staged_prefix_doctor_smoke(self):
        launcher = Path(LAUNCHER).expanduser().resolve()
        self.assertTrue(launcher.is_file(),
                        f'{LAUNCHER_ENV} is not a file: {launcher}')
        self.assertTrue(os.access(launcher, os.X_OK),
                        f'{LAUNCHER_ENV} is not executable: {launcher}')
        self.make_sidecar()
        smoke = self.root / 'smoke'
        bin_dir = smoke / 'build-bin'
        bin_dir.mkdir(parents=True)
        shutil.copy2(launcher, bin_dir / 'bloom')
        (bin_dir / 'bloom').chmod(0o755)
        env, marker, store, socket, cwd = self.make_doctor_root(smoke)
        # Companions are marker-writing fakes: `--doctor` must only stat them.
        for name in ('bloom-tui', 'bloomd', 'bloom-gpui'):
            self.write_companion(bin_dir / name, marker)
        prefix = smoke / 'prefix'
        staged = self.run_script('--bin-dir', str(bin_dir),
                                 '--prefix', str(prefix),
                                 '--with-sidecar', '--with-gui')
        self.assertEqual(staged.returncode, 0, staged.stderr)
        executable = prefix / 'bin' / 'bloom'
        self.assertEqual(executable.read_bytes(), launcher.read_bytes())
        sidecar = prefix / 'share' / 'bloom' / 'engine' / 'bin' / 'bloom_engine.dart'
        self.assertTrue(sidecar.is_file())
        self.assertTrue((prefix / 'bin' / 'bloom-gpui').is_file())
        # Two identical runs prove the smoke is repeatable and leaves no state.
        for _ in range(2):
            result = self.run_doctor(executable, env, cwd)
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertNotIn('FAIL', result.stdout)
            for name in ('bloom-tui', 'bloomd', 'bloom-gpui'):
                self.assertIn(f'ok   companion {name}: '
                              f'{prefix / "bin" / name} (next to the launcher)',
                              result.stdout)
            self.assertIn(f'ok   sidecar script: {sidecar} (installed prefix)',
                          result.stdout)
            self.assertIn('ok   engine library: ', result.stdout)
            self.assertIn('ok   engine state: ', result.stdout)
            self.assertIn('ok   dart executable: ', result.stdout)
            self.assertIn(f'ok   socket path: {socket} (BLOOM_SOCKET_PATH)',
                          result.stdout)
            self.assertIn('ok   store path: ', result.stdout)
            self.assertFalse(marker.exists(),
                             'a companion or the Dart fixture was executed')
            self.assertFalse(store.exists(), 'doctor created the store')
            self.assertFalse(store.parent.exists(), 'doctor created the store dir')
            self.assertFalse(socket.exists(), 'doctor created the socket')

        # The GUI companion is optional: absent is a warning, exit stays 0.
        (prefix / 'bin' / 'bloom-gpui').unlink()
        optional_missing = self.run_doctor(executable, env, cwd)
        self.assertEqual(optional_missing.returncode, 0,
                         optional_missing.stdout + optional_missing.stderr)
        self.assertNotIn('FAIL', optional_missing.stdout)
        self.assertIn('warn companion bloom-gpui: not found', optional_missing.stdout)
        self.assertIn(f'ok   companion bloom-tui: '
                      f'{prefix / "bin" / "bloom-tui"} (next to the launcher)',
                      optional_missing.stdout)
        self.assertIn(f'ok   companion bloomd: '
                      f'{prefix / "bin" / "bloomd"} (next to the launcher)',
                      optional_missing.stdout)
        self.assertFalse(marker.exists(),
                         'a companion or the Dart fixture was executed')
        self.assertFalse(store.exists(), 'doctor created the store')
        self.assertFalse(socket.exists(), 'doctor created the socket')

        (prefix / 'bin' / 'bloomd').unlink()
        failed = self.run_doctor(executable, env, cwd)
        self.assertEqual(failed.returncode, 1, failed.stdout + failed.stderr)
        self.assertIn('FAIL companion bloomd: not found', failed.stdout)
        self.assertFalse(marker.exists(),
                         'a companion or the Dart fixture was executed')
        self.assertFalse(store.exists(), 'doctor created the store')
        self.assertFalse(socket.exists(), 'doctor created the socket')

    def test_usage_errors_exit_two(self):
        cases = [
            (),
            ('--bin-dir', str(self.bin)),
            ('--bin-dir', str(self.bin), '--prefix', str(self.prefix),
             '--unknown'),
            ('--bin-dir', str(self.bin), '--prefix', str(self.prefix),
             '--dry-run', '--force'),
            ('--bin-dir', str(self.bin), '--prefix', str(self.prefix),
             '--with-gui', '--with-gui'),
            ('--bin-dir', str(self.bin), '--prefix', str(self.prefix),
             '--with-gui', 'extra'),
        ]
        for args in cases:
            with self.subTest(args=args):
                result = self.run_script(*args)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertTrue(result.stderr.strip())


def file_digest(path):
    hasher = hashlib.sha256()
    with path.open('rb') as handle:
        for block in iter(lambda: handle.read(65536), b''):
            hasher.update(block)
    return hasher.hexdigest()


class RealStagedPrefixSmokeTests(unittest.TestCase):
    """Opt-in synthetic smoke using real built binaries and no engine start."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-real-stage-')
        self.root = Path(self.temp.name)
        self.prefix = self.root / 'prefix'
        self.bin_dir = Path(REAL_BIN_DIR).expanduser().resolve()

    def tearDown(self):
        self.temp.cleanup()

    def test_real_staged_prefix_manifest_and_doctor_smoke(self):
        for name in ('bloom', 'bloom-tui', 'bloomd', 'bloom-gpui'):
            path = self.bin_dir / name
            self.assertTrue(path.is_file(), f'missing real binary: {path}')
            self.assertTrue(os.access(path, os.X_OK), f'not executable: {path}')
        clean_env = {key: value for key, value in os.environ.items()
                     if key not in ('BLOOM_ENGINE_LIBRARY', 'BLOOM_ENGINE_SCRIPT')}
        staged = subprocess.run(
            [sys.executable, str(SOURCE_SCRIPT), '--bin-dir', str(self.bin_dir),
             '--prefix', str(self.prefix), '--with-gui', '--with-sidecar'],
            capture_output=True, text=True, env=clean_env)
        self.assertEqual(staged.returncode, 0, staged.stderr)
        manifest = json.loads((self.prefix / 'stage-manifest.json').read_text())
        entries = {entry['path']: entry for entry in manifest['entries']}
        for name in ('bloom', 'bloom-tui', 'bloomd', 'bloom-gpui'):
            relative = f'bin/{name}'
            staged_path = self.prefix / relative
            self.assertTrue(staged_path.is_file(), relative)
            self.assertEqual(staged_path.stat().st_mode & 0o777, 0o755, relative)
            self.assertEqual(entries[relative]['mode'], 0o755)
            expected = file_digest(self.bin_dir / name)
            self.assertEqual(entries[relative]['sha256'], expected, relative)
            self.assertEqual(file_digest(staged_path), expected, relative)
        sidecar = self.prefix / 'share/bloom/engine/bin/bloom_engine.dart'
        self.assertTrue(sidecar.is_file())
        self.assertIn('share/bloom/engine/bin/bloom_engine.dart', entries)
        self.assertIsNotNone(manifest['attribution'])
        self.assertEqual(manifest['attribution']['tag'], 'v1.15.0+205')
        self.assertFalse((self.prefix / 'share/bloom/engine/.dart_tool').exists())
        self.assertFalse((self.prefix / 'share/bloom/engine/build').exists())
        self.assertTrue((self.prefix / 'share/bloom/third-party-notices/README.md').is_file())

        def walk(value):
            if isinstance(value, dict):
                for item in value.values():
                    walk(item)
            elif isinstance(value, list):
                for item in value:
                    walk(item)
            elif isinstance(value, str):
                self.assertFalse(value.startswith('/'), value)

        walk(manifest)

        env_root = self.root / 'env'
        for name in ('home', 'data', 'state', 'config', 'runtime', 'path', 'cwd'):
            directory = env_root / name
            directory.mkdir(parents=True, exist_ok=True)
            directory.chmod(0o700)
        library = self.root / 'external/librust_lib_bluebubbles.so'
        library.parent.mkdir(parents=True, exist_ok=True)
        library.write_bytes(b'synthetic engine library fixture\n')
        state = self.root / 'external/engine-state'
        state.mkdir(parents=True, exist_ok=True)
        state.chmod(0o700)
        marker = self.root / 'executed-markers'
        dart = self.root / 'external/dart'
        dart.write_text(f'#!/bin/sh\nprintf "%s\\n" "$0" >> "{marker}"\n')
        dart.chmod(0o755)
        store = self.root / 'store/store.db'
        socket = env_root / 'runtime/daemon.sock'
        env = {
            'HOME': str(env_root / 'home'),
            'XDG_DATA_HOME': str(env_root / 'data'),
            'XDG_STATE_HOME': str(env_root / 'state'),
            'XDG_CONFIG_HOME': str(env_root / 'config'),
            'XDG_RUNTIME_DIR': str(env_root / 'runtime'),
            'PATH': str(env_root / 'path'),
            'LC_ALL': 'C',
            'TZ': 'UTC',
            'BLOOM_ENGINE_LIBRARY': str(library),
            'BLOOM_ENGINE_STATE': str(state),
            'BLOOM_DART_EXECUTABLE': str(dart),
            'BLOOM_STORE_PATH': str(store),
            'BLOOM_SOCKET_PATH': str(socket),
        }
        executable = self.prefix / 'bin/bloom'
        cwd = env_root / 'cwd'

        def run_doctor():
            return subprocess.run([str(executable), '--doctor'], capture_output=True,
                                  text=True, env=env, cwd=str(cwd), timeout=120)

        for _ in range(2):
            result = run_doctor()
            self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
            self.assertNotIn('FAIL', result.stdout)
            for name in ('bloom-tui', 'bloomd', 'bloom-gpui'):
                self.assertIn(f'ok   companion {name}: '
                              f'{self.prefix / "bin" / name} (next to the launcher)',
                              result.stdout)
            self.assertIn(f'ok   sidecar script: {sidecar} (installed prefix)',
                          result.stdout)
            self.assertIn('ok   engine library: ', result.stdout)
            self.assertIn('ok   engine state: ', result.stdout)
            self.assertIn('ok   dart executable: ', result.stdout)
            self.assertIn(f'ok   socket path: {socket} (BLOOM_SOCKET_PATH)', result.stdout)
            self.assertIn('ok   store path: ', result.stdout)
            self.assertFalse(marker.exists(), 'doctor executed a companion or Dart fixture')
            self.assertFalse(store.exists(), 'doctor created the store')
            self.assertFalse(store.parent.exists(), 'doctor created the store dir')
            self.assertFalse(socket.exists(), 'doctor created the socket')

        (self.prefix / 'bin/bloom-gpui').unlink()
        optional_missing = run_doctor()
        self.assertEqual(optional_missing.returncode, 0,
                         optional_missing.stdout + optional_missing.stderr)
        self.assertNotIn('FAIL', optional_missing.stdout)
        self.assertIn('warn companion bloom-gpui: not found', optional_missing.stdout)
        self.assertFalse(marker.exists())
        self.assertFalse(store.exists())
        self.assertFalse(socket.exists())

        (self.prefix / 'bin/bloomd').unlink()
        failed = run_doctor()
        self.assertEqual(failed.returncode, 1, failed.stdout + failed.stderr)
        self.assertIn('FAIL companion bloomd: not found', failed.stdout)
        self.assertFalse(marker.exists())
        self.assertFalse(store.exists())
        self.assertFalse(socket.exists())

    test_real_staged_prefix_manifest_and_doctor_smoke = unittest.skipUnless(
        REAL_BIN_DIR,
        f'{REAL_BIN_DIR_ENV} is not set; skipping real-binary staged-prefix smoke',
    )(test_real_staged_prefix_manifest_and_doctor_smoke)


if __name__ == '__main__':
    unittest.main()
