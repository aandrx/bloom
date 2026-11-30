#!/usr/bin/env python3
"""Synthetic ownership checks; never start a daemon or an engine."""

from pathlib import Path
import runpy
import unittest
from unittest.mock import patch


scan_open_owner = runpy.run_path(str(Path(__file__).with_name("live-recovery-probe")))["open_owner"]


class OpenBubblesOwnership(unittest.TestCase):
    def scan(self, argv):
        pid = 42
        with (
            patch.object(Path, "iterdir", return_value=[Path(f"/proc/{pid}")]),
            patch.dict(scan_open_owner.__globals__, {"process_argv": lambda _: argv}),
            patch("os.getpid", return_value=1),
        ):
            return scan_open_owner()

    def test_host_installation_path_is_not_a_sandbox_path(self):
        self.assertIsNone(self.scan(["/opt/example/app/bin/copilot-runtime"]))

    def test_explicit_openbubbles_owners_are_rejected(self):
        for argv in (
            ["/opt/OpenBubbles"],
            ["/usr/bin/flatpak", "run", "app.openbubbles.OpenBubbles"],
            ["/usr/bin/bwrap", "--", "app.openbubbles.OpenBubbles"],
        ):
            with self.subTest(argv=argv):
                self.assertIsNotNone(self.scan(argv))

    def test_unknown_sandbox_process_is_still_rejected(self):
        self.assertIsNotNone(self.scan(["/app/bin/unknown-process"]))


if __name__ == "__main__":
    unittest.main()
