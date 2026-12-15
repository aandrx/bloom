#!/usr/bin/env python3
"""Exercise the actual installed-entry binary, with isolated synthetic children."""
import json
import os
from pathlib import Path
import shutil
import pty
import termios
import signal
import socket
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[1]
# Match the documented build and CI by default. Never silently pick a stale
# binary from a different profile.
BINARY = Path(os.environ.get('BLOOM_TEST_LAUNCHER', ROOT / 'target/debug/bloom')).resolve()
# Allow scheduling margin over the 20s startup and 30s shutdown budgets in
# apps/bloom-tui/src/launcher.rs. Start the drain wait only after SIGTERM.
STARTUP_WAIT = 25
DRAIN_WAIT = 35


class LauncherFlows(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-launcher-')
        self.root = Path(self.temp.name)
        self.root.chmod(0o700)
        shutil.copy2(BINARY, self.root / 'bloom')
        self.env = dict(os.environ, HOME=str(self.root),
                        XDG_STATE_HOME=str(self.root / 'state'),
                        BLOOM_SOCKET_PATH=str(self.root / 'daemon.sock'))
        self.children = []
        self.stub('bloom-tui', "import time\nfrom pathlib import Path\nPath('tui.pid').write_text(str(os.getpid()))\ntime.sleep(60)")

    def tearDown(self):
        # Always reap the launcher, even if an assertion fails. Fixture PID files
        # cover descendants in the deliberately broken pre-fix case.
        for child in self.children:
            if child.poll() is None:
                child.kill()
            child.wait()
            if child.stdout:
                child.stdout.close()
            if child.stderr:
                child.stderr.close()
        for name in ['daemon.pid', 'tui.pid']:
            path = self.root / name
            if path.exists():
                try:
                    pid = int(path.read_text())
                    command = Path(f'/proc/{pid}/cmdline').read_bytes()
                    if str(self.root).encode() in command:
                        os.kill(pid, signal.SIGKILL)
                except (ProcessLookupError, FileNotFoundError):
                    pass
        self.temp.cleanup()

    def stub(self, name, code):
        path = self.root / name
        path.write_text('#!/usr/bin/env python3\nimport os\n' + code + '\n')
        path.chmod(0o700)

    def daemon(self, startup_delay=0, drain=0):
        self.stub('bloomd', f'''import signal, socket, time
from pathlib import Path
def stop(signum, frame):
    Path('draining').write_text('yes')
    time.sleep({drain})
    Path('drained').write_text('yes')
    raise SystemExit(0)
signal.signal(signal.SIGTERM, stop)
# Publish the PID only after the graceful termination handler is ready.
Path('daemon.pid').write_text(str(os.getpid()))
time.sleep({startup_delay})
server = socket.socket(socket.AF_UNIX)
server.bind(os.environ['BLOOM_SOCKET_PATH'])
server.listen(8)
while True:
    client, _ = server.accept()
    client.close()
''')

    def launch(self):
        child = subprocess.Popen([str(self.root / 'bloom')], cwd=self.root,
                                 env=self.env, stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        self.children.append(child)
        return child

    def wait_file(self, name, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            path = self.root / name
            if path.exists() and path.stat().st_size:
                return path
            time.sleep(.02)
        self.fail(f'{name} was not created')

    def assert_gone(self, name):
        pid = int((self.root / name).read_text())
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)

    def test_termination_during_startup_reaps_owned_daemon(self):
        self.daemon(startup_delay=60)
        child = self.launch()
        self.wait_file('daemon.pid')
        child.send_signal(signal.SIGTERM)
        self.assertEqual(child.wait(timeout=5), 143)
        self.assertEqual((self.root / 'drained').read_text(), 'yes')
        self.assert_gone('daemon.pid')
        self.assertFalse((self.root / 'tui.pid').exists())

    def test_termination_with_active_tui_reaps_both_children(self):
        self.daemon()
        child = self.launch()
        self.wait_file('tui.pid')
        child.send_signal(signal.SIGTERM)
        self.assertEqual(child.wait(timeout=5), 143)
        self.assert_gone('daemon.pid')
        self.assert_gone('tui.pid')

    def test_reused_listener_is_not_terminated(self):
        listener = socket.socket(socket.AF_UNIX)
        self.addCleanup(listener.close)
        listener.bind(self.env['BLOOM_SOCKET_PATH'])
        listener.listen(8)
        child = self.launch()
        self.wait_file('tui.pid')
        child.send_signal(signal.SIGTERM)
        self.assertEqual(child.wait(timeout=5), 143)
        self.assert_gone('tui.pid')
        self.assertFalse((self.root / 'daemon.pid').exists())
        connection = socket.socket(socket.AF_UNIX)
        self.addCleanup(connection.close)
        connection.connect(self.env['BLOOM_SOCKET_PATH'])

    def test_terminated_raw_tui_restores_original_terminal_modes(self):
        self.daemon()
        self.stub('bloom-tui', "import tty, time\nfrom pathlib import Path\ntty.setraw(0)\nPath('tui.pid').write_text(str(os.getpid()))\ntime.sleep(60)")
        master, slave = pty.openpty()
        try:
            original = termios.tcgetattr(slave)
            child = subprocess.Popen([str(self.root / 'bloom')], cwd=self.root,
                                     env=self.env, stdin=slave, stdout=slave,
                                     stderr=subprocess.PIPE)
            self.children.append(child)
            self.wait_file('tui.pid')
            self.assertNotEqual(termios.tcgetattr(slave), original)
            child.send_signal(signal.SIGTERM)
            self.assertEqual(child.wait(timeout=5), 143)
            self.assertEqual(termios.tcgetattr(slave), original)
            self.assert_gone('tui.pid')
            self.assert_gone('daemon.pid')
        finally:
            os.close(master)
            os.close(slave)

    def test_daemon_gets_more_than_ten_seconds_to_drain(self):
        # Both phases are within the launcher budgets, but together they
        # exceed the old 18-second whole-launch test deadline.
        self.daemon(startup_delay=8, drain=11)
        self.stub('bloom-tui', 'raise SystemExit(0)')
        child = self.launch()
        self.wait_file('draining', timeout=STARTUP_WAIT)
        self.assertEqual(child.wait(timeout=DRAIN_WAIT), 0)
        self.assertEqual((self.root / 'drained').read_text(), 'yes')
        self.assert_gone('daemon.pid')

    def test_log_is_private_and_tui_exec_failure_reaps_daemon(self):
        self.daemon()
        (self.root / 'bloom-tui').write_text('#!/does/not/exist\n')
        child = self.launch()
        self.assertEqual(child.wait(timeout=5), 1)
        self.assert_gone('daemon.pid')
        log = self.root / 'state/bloom/bloomd.log'
        self.assertEqual(log.stat().st_mode & 0o777, 0o600)
        self.assertEqual(log.parent.stat().st_mode & 0o777, 0o700)

    def test_symlink_log_directory_refused_without_chmod_target(self):
        self.daemon()
        target = self.root / 'target'
        target.mkdir(mode=0o755)
        original = target.stat().st_mode
        (self.root / 'state').mkdir()
        (self.root / 'state/bloom').symlink_to(target, target_is_directory=True)
        child = self.launch()
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(target.stat().st_mode, original)
        self.assertFalse((self.root / 'daemon.pid').exists())

    def test_symlink_log_file_refused(self):
        self.daemon()
        parent = self.root / 'state/bloom'
        parent.mkdir(parents=True, mode=0o700)
        target = self.root / 'target.log'
        target.write_text('unchanged')
        (parent / 'bloomd.log').symlink_to(target)
        child = self.launch()
        self.assertEqual(child.wait(timeout=5), 1)
        self.assertEqual(target.read_text(), 'unchanged')
        self.assertFalse((self.root / 'daemon.pid').exists())


class GuiLauncherFlow(unittest.TestCase):
    """The installed launcher's --gui path, with stub daemon and GPUI children."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-gui-launcher-')
        self.root = Path(self.temp.name)
        self.root.chmod(0o700)
        shutil.copy2(BINARY, self.root / 'bloom')
        self.env = dict(os.environ, HOME=str(self.root),
                        XDG_STATE_HOME=str(self.root / 'state'),
                        BLOOM_SOCKET_PATH=str(self.root / 'daemon.sock'))
        self.children = []
        self.stub('bloom-tui', "from pathlib import Path\nPath('tui.started').write_text('yes')")

    def tearDown(self):
        for child in self.children:
            if child.poll() is None:
                child.kill()
            child.wait()
            if child.stdout:
                child.stdout.close()
            if child.stderr:
                child.stderr.close()
        for name in ['daemon.pid', 'gui.pid']:
            path = self.root / name
            if path.exists():
                try:
                    pid = int(path.read_text())
                    command = Path(f'/proc/{pid}/cmdline').read_bytes()
                    if str(self.root).encode() in command:
                        os.kill(pid, signal.SIGKILL)
                except (ProcessLookupError, FileNotFoundError):
                    pass
        self.temp.cleanup()

    def stub(self, name, code):
        path = self.root / name
        path.write_text('#!/usr/bin/env python3\nimport os\n' + code + '\n')
        path.chmod(0o700)

    def daemon(self):
        self.stub('bloomd', '''import signal, socket
from pathlib import Path
def stop(signum, frame):
    raise SystemExit(0)
signal.signal(signal.SIGTERM, stop)
Path('daemon.pid').write_text(str(os.getpid()))
server = socket.socket(socket.AF_UNIX)
server.bind(os.environ['BLOOM_SOCKET_PATH'])
server.listen(8)
while True:
    client, _ = server.accept()
    client.close()
''')

    def gui(self, code=0):
        self.stub('bloom-gpui', f'''import json, sys
from pathlib import Path
args = sys.argv[1:]
socket_path = args[args.index('--socket') + 1] if '--socket' in args else None
Path('gui.json').write_text(json.dumps({{
    'argv': args,
    'socket_exists': bool(socket_path and Path(socket_path).exists()),
    'socket_env': os.environ.get('BLOOM_SOCKET_PATH'),
}}))
raise SystemExit({code})
''')

    def launch(self, *arguments):
        child = subprocess.Popen([str(self.root / 'bloom'), *arguments],
                                 cwd=self.root, env=self.env,
                                 stdin=subprocess.DEVNULL,
                                 stdout=subprocess.PIPE,
                                 stderr=subprocess.PIPE)
        self.children.append(child)
        return child

    def run_launcher(self, *arguments):
        return subprocess.run(
            [str(self.root / 'bloom'), *arguments],
            cwd=self.root,
            env=self.env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=15,
        )

    def wait_file(self, name, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            path = self.root / name
            if path.exists() and path.stat().st_size:
                return path
            time.sleep(.02)
        self.fail(f'{name} was not created')

    def assert_gone(self, name):
        pid = int((self.root / name).read_text())
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)

    def test_usage_documents_gui_and_rejects_extra_arguments(self):
        result = self.run_launcher('--help')
        self.assertEqual(result.returncode, 0)
        self.assertIn('--gui', result.stdout)
        result = self.run_launcher('--gui', 'extra')
        self.assertEqual(result.returncode, 2)
        self.assertIn('takes no other arguments', result.stderr)

    def test_gui_starts_owned_daemon_and_passes_explicit_socket(self):
        self.daemon()
        self.gui()
        result = self.run_launcher('--gui')
        self.assertEqual(result.returncode, 0, result.stderr)
        gui = json.loads((self.root / 'gui.json').read_text())
        self.assertEqual(gui['argv'], ['--socket', self.env['BLOOM_SOCKET_PATH']])
        self.assertTrue(gui['socket_exists'], 'the daemon listens before the GUI starts')
        self.assertFalse((self.root / 'tui.started').exists(),
                         '--gui must not fall back to the TUI')
        self.assert_gone('daemon.pid')

    def test_gui_reuses_existing_listener_without_starting_a_daemon(self):
        self.daemon()
        self.gui()
        listener = socket.socket(socket.AF_UNIX)
        self.addCleanup(listener.close)
        listener.bind(self.env['BLOOM_SOCKET_PATH'])
        listener.listen(8)
        result = self.run_launcher('--gui')
        self.assertEqual(result.returncode, 0, result.stderr)
        gui = json.loads((self.root / 'gui.json').read_text())
        self.assertEqual(gui['argv'], ['--socket', self.env['BLOOM_SOCKET_PATH']])
        self.assertFalse((self.root / 'daemon.pid').exists(),
                         'reusing a daemon must not start another')
        self.assertFalse((self.root / 'tui.started').exists())
        connection = socket.socket(socket.AF_UNIX)
        self.addCleanup(connection.close)
        connection.connect(self.env['BLOOM_SOCKET_PATH'])

    def test_gui_missing_binary_fails_without_starting_daemon_or_tui(self):
        self.daemon()
        # Keep python3 for a daemon that must not start, but no bloom-gpui.
        python_bin = shutil.which('python3')
        self.assertIsNotNone(python_bin)
        self.env['PATH'] = str(Path(python_bin).parent)
        result = self.run_launcher('--gui')
        self.assertEqual(result.returncode, 1)
        self.assertIn('could not find bloom-gpui', result.stderr)
        self.assertFalse((self.root / 'daemon.pid').exists(),
                         'a missing GUI must not start a daemon')
        self.assertFalse((self.root / 'tui.started').exists(),
                         'a missing GUI must not run the TUI')

    def test_gui_exit_status_is_returned_and_owned_daemon_stops(self):
        self.daemon()
        self.gui(code=7)
        result = self.run_launcher('--gui')
        self.assertEqual(result.returncode, 7)
        self.assert_gone('daemon.pid')
        self.assertFalse((self.root / 'tui.started').exists())

    def test_termination_with_active_gui_forwards_signal_and_reaps_children(self):
        self.daemon()
        self.stub('bloom-gpui', '''import time
from pathlib import Path
Path('gui.pid').write_text(str(os.getpid()))
time.sleep(60)
''')
        child = self.launch('--gui')
        self.wait_file('gui.pid')
        child.send_signal(signal.SIGTERM)
        self.assertEqual(child.wait(timeout=5), 143)
        self.assert_gone('daemon.pid')
        self.assert_gone('gui.pid')
        self.assertFalse((self.root / 'tui.started').exists())


class DemoLauncherFlow(unittest.TestCase):
    """The installed launcher's --demo path, with stub daemon and TUI children."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-demo-e2e-')
        self.root = Path(self.temp.name)
        self.root.chmod(0o700)
        self.addCleanup(self.temp.cleanup)
        shutil.copy2(BINARY, self.root / 'bloom')
        self.out = self.root / 'out'
        self.out.mkdir()
        self.normal_socket = self.root / 'normal.sock'
        self.normal_store = self.root / 'normal.db'
        self.env = dict(
            os.environ,
            HOME=str(self.root / 'home'),
            XDG_STATE_HOME=str(self.root / 'state'),
            XDG_CONFIG_HOME=str(self.root / 'config'),
            XDG_DATA_HOME=str(self.root / 'data'),
            BLOOM_SOCKET_PATH=str(self.normal_socket),
            BLOOM_STORE_PATH=str(self.normal_store),
            E2E_OUT=str(self.out),
        )
        self.stub('bloomd', (
            'import json, os, signal, socket, sys\n'
            'from pathlib import Path\n'
            "out = Path(os.environ['E2E_OUT'])\n"
            "root = Path(os.environ['BLOOM_DEMO_ROOT'])\n"
            "marker = json.loads((root / 'demo-session.json').read_text())\n"
            "(out / 'daemon.json').write_text(json.dumps({\n"
            "    'argv': sys.argv[1:],\n"
            "    'root': str(root),\n"
            "    'root_mode': oct(root.stat().st_mode & 0o777),\n"
            "    'socket_env': os.environ.get('BLOOM_SOCKET_PATH'),\n"
            "    'store_env': os.environ.get('BLOOM_STORE_PATH'),\n"
            "    'marker': marker,\n"
            "}))\n"
            "marker['read_positions'] = {\n"
            "    'openbubbles|chat-1': {'created_at': 10, 'transport': 'openbubbles', 'value': 'm1'}\n"
            "}\n"
            "(root / 'demo-session.json').write_text(json.dumps(marker))\n"
            'def stop(signum, frame):\n'
            '    raise SystemExit(0)\n'
            'signal.signal(signal.SIGTERM, stop)\n'
            "server = socket.socket(socket.AF_UNIX)\n"
            "server.bind(str(root / 'runtime/bloomd.sock'))\n"
            'server.listen(8)\n'
            'while True:\n'
            '    client, _ = server.accept()\n'
            '    client.close()\n'
        ))
        self.stub('bloom-tui', (
            'import json, os, sys\n'
            'from pathlib import Path\n'
            "out = Path(os.environ['E2E_OUT'])\n"
            "root = Path(os.environ['BLOOM_DEMO_ROOT'])\n"
            "config = root / 'config/bloom/tui.json'\n"
            "(out / 'tui.json').write_text(json.dumps({\n"
            "    'argv': sys.argv[1:],\n"
            "    'root': str(root),\n"
            "    'socket_env': os.environ.get('BLOOM_SOCKET_PATH'),\n"
            "    'config': json.loads(config.read_text()) if config.exists() else None,\n"
            "}))\n"
            'raise SystemExit(0)\n'
        ))

    def stub(self, name, code):
        path = self.root / name
        path.write_text('#!/usr/bin/env python3\nimport os\n' + code)
        path.chmod(0o700)

    def launch(self):
        return subprocess.run(
            [str(self.root / 'bloom'), '--demo'],
            cwd=self.root,
            env=self.env,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            text=True,
            timeout=30,
        )

    def test_demo_runs_an_isolated_session_and_cleans_up(self):
        # A listener on the normal socket must never be contacted.
        sentinel = socket.socket(socket.AF_UNIX)
        sentinel.bind(str(self.normal_socket))
        sentinel.listen(8)
        sentinel.setblocking(False)
        self.addCleanup(sentinel.close)

        result = self.launch()
        self.assertEqual(result.returncode, 0, result.stderr)

        daemon = json.loads((self.out / 'daemon.json').read_text())
        tui = json.loads((self.out / 'tui.json').read_text())
        self.assertEqual(daemon['argv'], ['--demo'])
        self.assertEqual(tui['argv'], ['--demo'], 'both children receive --demo')

        root = Path(daemon['root'])
        self.assertTrue(str(root).startswith('/tmp/bloom-demo-'))
        self.assertEqual(daemon['root'], tui['root'], 'both children share one root')
        self.assertEqual(daemon['root_mode'], '0o700')

        marker = daemon['marker']
        self.assertTrue(marker['synthetic'])
        self.assertEqual(marker['kind'], 'bloom-demo-session')
        self.assertEqual(marker['socket'], 'runtime/bloomd.sock')

        # Seeded read positions reach the demo TUI preferences before it starts.
        self.assertEqual(
            tui['config']['read_positions']['openbubbles|chat-1']['value'], 'm1')

        # Inherited variables are ignored, never removed, and never used.
        self.assertEqual(daemon['socket_env'], self.env['BLOOM_SOCKET_PATH'])
        self.assertEqual(daemon['store_env'], self.env['BLOOM_STORE_PATH'])
        self.assertEqual(tui['socket_env'], self.env['BLOOM_SOCKET_PATH'])
        self.assertFalse(self.normal_store.exists())
        with self.assertRaises(BlockingIOError):
            sentinel.accept()

        # Cleanup removes only the session root after the children exit.
        self.assertFalse(root.exists())

    def test_each_launch_uses_a_fresh_root(self):
        first = self.launch()
        self.assertEqual(first.returncode, 0, first.stderr)
        first_root = json.loads((self.out / 'daemon.json').read_text())['root']
        (self.out / 'daemon.json').unlink()
        second = self.launch()
        self.assertEqual(second.returncode, 0, second.stderr)
        second_root = json.loads((self.out / 'daemon.json').read_text())['root']
        self.assertNotEqual(first_root, second_root)


class CheckoutLauncherProfile(unittest.TestCase):
    """Run the checkout launcher against fake profile-specific binaries."""

    repo = Path(__file__).resolve().parents[1]

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='bloom-checkout-')
        self.root = Path(self.temp.name)
        self.addCleanup(self.temp.cleanup)
        scripts = self.root / 'scripts'
        scripts.mkdir()
        target = scripts / 'bloom'
        shutil.copy2(self.repo / 'scripts/bloom', target)
        target.chmod(0o755)
        (self.root / 'bin').mkdir()
        cargo = self.root / 'bin/cargo'
        cargo.write_text(
            '#!/usr/bin/env python3\n'
            'import sys\n'
            'from pathlib import Path\n'
            "with Path('cargo.args').open('a') as handle:\n"
            "    handle.write(' '.join(sys.argv[1:]) + '\\n')\n"
        )
        cargo.chmod(0o755)
        self.env = dict(
            os.environ,
            HOME=str(self.root),
            PATH=f"{self.root / 'bin'}:{os.environ['PATH']}",
            XDG_STATE_HOME=str(self.root / 'state'),
            XDG_DATA_HOME=str(self.root / 'data'),
            BLOOM_SOCKET_PATH=str(self.root / 'daemon.sock'),
            CARGO_BUILD_JOBS='1',
        )
        self.addCleanup(self.kill_daemon)

    def stub(self, profile, name, body):
        path = self.root / 'target' / profile / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text('#!/usr/bin/env python3\n' + body)
        path.chmod(0o755)

    def install_launcher(self, profile):
        # The checkout wrapper must exec the already-built installed-entry binary.
        path = self.root / 'target' / profile / 'bloom'
        path.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(BINARY, path)
        path.chmod(0o755)

    def install_profile(self, profile):
        self.install_launcher(profile)
        self.stub(profile, 'bloomd', (
            'import os, signal, socket\n'
            'from pathlib import Path\n'
            "Path('daemon.pid').write_text(str(os.getpid()))\n"
            'def stop(signum, frame):\n'
            '    raise SystemExit(0)\n'
            'signal.signal(signal.SIGTERM, stop)\n'
            "server = socket.socket(socket.AF_UNIX)\n"
            "server.bind(os.environ['BLOOM_SOCKET_PATH'])\n"
            'server.listen(8)\n'
            'while True:\n'
            '    client, _ = server.accept()\n'
            '    client.close()\n'
        ))
        self.stub(profile, 'bloom-tui', (
            'from pathlib import Path\n'
            f"Path('tui.marker').write_text('{profile}')\n"
        ))

    def install_wrong_profile(self, profile):
        self.install_launcher(profile)
        for name in ('bloomd', 'bloom-tui'):
            self.stub(profile, name, (
                'from pathlib import Path\n'
                "Path('wrong-profile.marker').write_text('used')\n"
                'raise SystemExit(1)\n'
            ))

    def install_gui_wrapper_fixture(self, profile):
        # Never exec the real launcher here: a stub target binary records the
        # wrapper handoff, and the prebuilt GPUI binary is a plain file.
        self.stub(profile, 'bloom', (
            'import json, sys\n'
            'from pathlib import Path\n'
            f"gui = Path('target/{profile}/bloom-gpui')\n"
            "Path('launcher.json').write_text(json.dumps({\n"
            "    'argv': sys.argv[1:],\n"
            "    'gui_exists': gui.is_file(),\n"
            "    'gui_mode': oct(gui.stat().st_mode & 0o777) if gui.is_file() else None,\n"
            "    'gui_text': gui.read_text() if gui.is_file() else None,\n"
            '}))\n'
        ))
        gpui = (self.root / 'apps' / 'bloom-gpui' / 'target' / profile /
                'bloom-gpui')
        gpui.parent.mkdir(parents=True, exist_ok=True)
        gpui.write_text(f'#!/bin/sh\n# fake {profile} bloom-gpui\n')
        gpui.chmod(0o755)

    def run_launcher(self, *arguments):
        return subprocess.run(
            [str(self.root / 'scripts/bloom'), *arguments],
            cwd=self.root,
            env=self.env,
            capture_output=True,
            text=True,
            timeout=15,
        )

    def kill_daemon(self):
        path = self.root / 'daemon.pid'
        if not path.exists():
            return
        try:
            pid = int(path.read_text())
            os.kill(pid, signal.SIGKILL)
        except (ValueError, ProcessLookupError):
            pass

    def wait_file(self, path, timeout=5):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            if path.exists() and path.stat().st_size:
                return path
            time.sleep(.02)
        self.fail(f'{path.name} was not created')

    def assert_pid_gone(self, pid):
        with self.assertRaises(ProcessLookupError):
            os.kill(pid, 0)

    def test_release_flag_builds_and_runs_the_release_binaries(self):
        self.install_profile('release')
        self.install_wrong_profile('debug')
        result = self.run_launcher('--release')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('release profile', result.stderr)
        self.assertIn('--release', (self.root / 'cargo.args').read_text())
        self.assertEqual((self.root / 'tui.marker').read_text(), 'release')
        self.assertFalse((self.root / 'wrong-profile.marker').exists())

    def test_default_builds_and_runs_the_release_binaries(self):
        self.install_profile('release')
        self.install_wrong_profile('debug')
        result = self.run_launcher()
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('release profile', result.stderr)
        self.assertIn('--release', (self.root / 'cargo.args').read_text())
        self.assertEqual((self.root / 'tui.marker').read_text(), 'release')
        self.assertFalse((self.root / 'wrong-profile.marker').exists())

    def test_debug_flag_builds_and_runs_the_debug_binaries(self):
        self.install_profile('debug')
        self.install_wrong_profile('release')
        result = self.run_launcher('--debug')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('debug profile', result.stderr)
        self.assertNotIn('--release', (self.root / 'cargo.args').read_text())
        self.assertEqual((self.root / 'tui.marker').read_text(), 'debug')
        self.assertFalse((self.root / 'wrong-profile.marker').exists())

    def test_existing_daemon_is_reused_without_starting_another(self):
        self.install_profile('release')
        listener = socket.socket(socket.AF_UNIX)
        listener.bind(self.env['BLOOM_SOCKET_PATH'])
        listener.listen(8)
        self.addCleanup(listener.close)
        result = self.run_launcher('--release')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual((self.root / 'tui.marker').read_text(), 'release')
        self.assertFalse((self.root / 'daemon.pid').exists())
        self.assertFalse((self.root / 'state/bloom/bloomd.log').exists(),
                         'reusing a daemon must not start or log another')
        connection = socket.socket(socket.AF_UNIX)
        self.addCleanup(connection.close)
        connection.connect(self.env['BLOOM_SOCKET_PATH'])

    def test_sources_env_and_adds_the_checkout_dart_sdk_to_path(self):
        self.install_profile('release')
        self.stub('release', 'bloom-tui', (
            'import json, os\n'
            'from pathlib import Path\n'
            "Path('handoff.json').write_text(json.dumps({\n"
            "    'marker': os.environ.get('BLOOM_TEST_MARKER'),\n"
            "    'path': os.environ.get('PATH'),\n"
            "    'socket': os.environ.get('BLOOM_SOCKET_PATH'),\n"
            '}))\n'
        ))
        (self.root / '.env').write_text('BLOOM_TEST_MARKER=from-dotenv\n')
        dart = self.root / '.dart-sdk/bin/dart'
        dart.parent.mkdir(parents=True)
        dart.write_text('#!/bin/sh\nexit 0\n')
        dart.chmod(0o755)
        # Supply only the commands the wrapper and fixture need, never a system Dart.
        for name in ('dirname', 'python3'):
            command = shutil.which(name)
            self.assertIsNotNone(command)
            (self.root / 'bin' / name).symlink_to(command)
        self.env['PATH'] = str(self.root / 'bin')
        self.env.pop('BLOOM_TEST_MARKER', None)

        result = self.run_launcher('--release')
        self.assertEqual(result.returncode, 0, result.stderr)
        handoff = json.loads((self.root / 'handoff.json').read_text())
        self.assertEqual(handoff['marker'], 'from-dotenv')
        self.assertEqual(handoff['socket'], self.env['BLOOM_SOCKET_PATH'])
        self.assertEqual(handoff['path'].split(':')[0],
                         str(self.root / '.dart-sdk/bin'))

    def test_termination_during_startup_reaps_owned_daemon_and_never_starts_tui(self):
        self.install_launcher('release')
        self.stub('release', 'bloomd', (
            'import os, signal, time\n'
            'from pathlib import Path\n'
            'def stop(signum, frame):\n'
            "    Path('daemon.drained').write_text('yes')\n"
            '    raise SystemExit(0)\n'
            'signal.signal(signal.SIGTERM, stop)\n'
            "Path('daemon.pid').write_text(str(os.getpid()))\n"
            'time.sleep(60)\n'
            'raise SystemExit(1)\n'
        ))
        self.stub('release', 'bloom-tui', (
            'from pathlib import Path\n'
            "Path('tui.marker').write_text('started')\n"
        ))
        child = subprocess.Popen(
            [str(self.root / 'scripts/bloom'), '--release'],
            cwd=self.root,
            env=self.env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        try:
            self.wait_file(self.root / 'daemon.pid')
            pid = int((self.root / 'daemon.pid').read_text())
            # The fake daemon has not bound its socket yet.
            self.assertFalse((self.root / 'daemon.sock').exists())
            child.send_signal(signal.SIGTERM)
            self.assertEqual(child.wait(timeout=10), 143)
            self.assert_pid_gone(pid)
            self.assertTrue((self.root / 'daemon.drained').exists())
            self.assertFalse((self.root / 'tui.marker').exists(),
                             'the TUI must not start after termination')
        finally:
            if child.poll() is None:
                child.kill()
                child.wait()
            if child.stdout:
                child.stdout.close()
            if child.stderr:
                child.stderr.close()

    def test_gui_flag_builds_both_workspaces_and_places_the_release_sibling(self):
        self.install_gui_wrapper_fixture('release')
        result = self.run_launcher('--gui')
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = (self.root / 'cargo.args').read_text().splitlines()
        self.assertEqual(lines, [
            'build --release -p bloomd -p bloom-tui',
            'build --manifest-path apps/bloom-gpui/Cargo.toml --release',
        ])
        launcher = json.loads((self.root / 'launcher.json').read_text())
        self.assertEqual(launcher['argv'], ['--gui'])
        self.assertTrue(launcher['gui_exists'])
        self.assertEqual(launcher['gui_mode'], '0o755')
        self.assertEqual(launcher['gui_text'],
                         '#!/bin/sh\n# fake release bloom-gpui\n')
        self.assertFalse((self.root / 'tui.marker').exists())

    def test_gui_flag_with_debug_builds_both_workspaces_in_debug(self):
        self.install_gui_wrapper_fixture('debug')
        result = self.run_launcher('--gui', '--debug')
        self.assertEqual(result.returncode, 0, result.stderr)
        lines = (self.root / 'cargo.args').read_text().splitlines()
        self.assertEqual(lines, [
            'build -p bloomd -p bloom-tui',
            'build --manifest-path apps/bloom-gpui/Cargo.toml',
        ])
        self.assertNotIn('--release', '\n'.join(lines))
        launcher = json.loads((self.root / 'launcher.json').read_text())
        self.assertEqual(launcher['argv'], ['--gui'])
        self.assertTrue(launcher['gui_exists'])
        self.assertEqual(launcher['gui_mode'], '0o755')
        self.assertEqual(launcher['gui_text'],
                         '#!/bin/sh\n# fake debug bloom-gpui\n')
        self.assertFalse((self.root / 'tui.marker').exists())

    def test_demo_flag_builds_the_demo_profile_and_hands_to_the_launcher(self):
        # The demo profile builds target/demo and execs the installed-style
        # launcher, so the script never implements a second lifecycle.
        self.stub('demo', 'bloom', (
            'import sys\n'
            'from pathlib import Path\n'
            "Path('demo-args').write_text(' '.join(sys.argv[1:]))\n"
        ))
        # A .env that would leave a trace if it were sourced.
        (self.root / '.env').write_text('touch sourced.marker\n')
        result = self.run_launcher('--demo')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn('--profile demo', (self.root / 'cargo.args').read_text())
        self.assertEqual((self.root / 'demo-args').read_text(), '--demo')
        self.assertFalse((self.root / 'sourced.marker').exists(),
                         'demo must never source .env')
        self.assertFalse((self.root / 'tui.marker').exists())


class CheckoutLauncherOptions(unittest.TestCase):
    """The checkout launcher must expose the profile opt-in without starting."""

    launcher = Path(__file__).resolve().parents[1] / 'scripts/bloom'

    def run_launcher(self, *arguments):
        return subprocess.run(
            [str(self.launcher), *arguments],
            cwd=self.launcher.parents[1],
            capture_output=True,
            text=True,
            timeout=10,
        )

    def test_help_documents_the_release_default_debug_demo_and_gui_opt_ins(self):
        result = self.run_launcher('--help')
        self.assertEqual(result.returncode, 0)
        self.assertIn('--release', result.stdout)
        self.assertIn('--debug', result.stdout)
        self.assertIn('--demo', result.stdout)
        self.assertIn('--gui', result.stdout)
        self.assertIn('(default)', result.stdout)

    def test_unknown_option_is_refused_before_building(self):
        result = self.run_launcher('--bogus')
        self.assertEqual(result.returncode, 2)
        self.assertIn('usage:', result.stderr)

    def test_extra_arguments_are_refused(self):
        result = self.run_launcher('--release', 'extra')
        self.assertEqual(result.returncode, 2)
        self.assertIn('usage:', result.stderr)

    def test_duplicate_and_incompatible_options_are_refused(self):
        cases = [
            ('--gui', '--gui'),
            ('--release', '--release'),
            ('--debug', '--debug'),
            ('--demo', '--demo'),
            ('--release', '--debug'),
            ('--demo', '--gui'),
            ('--demo', '--release'),
            ('--gui', 'extra'),
            ('--help', '--gui'),
            ('--help', '--help'),
        ]
        for arguments in cases:
            with self.subTest(arguments=arguments):
                result = self.run_launcher(*arguments)
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn('usage:', result.stderr)


if __name__ == '__main__':
    unittest.main(verbosity=2)
