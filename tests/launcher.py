"""Exercise desktop attachment using a private fixture and a synthetic client."""

import fcntl
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

LAUNCHER = Path(__file__).resolve().parents[1] / "scripts/local_stack.py"


class Launcher(unittest.TestCase):
    def setUp(self):
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        (self.root / "board.sqlite3").touch(mode=0o600)
        self.ready = self.root / "local-api.ready"
        self.ready.write_text("3432")
        self.ready.chmod(0o600)
        owner = self.root / "local-owner.json"
        owner.write_text(json.dumps({"token": "cb_fixture"}))
        owner.chmod(0o600)
        client = self.root / "release" / "collaborative-board-desktop"
        client.parent.mkdir()
        client.write_text(
            "#!/bin/sh\n"
            'test "$BOARD_TOKEN" = cb_fixture && '
            'test "$BOARD_URL" = http://127.0.0.1:3432 && '
            'test -z "${BOARD_S3_ENDPOINT+x}"\n'
        )
        client.chmod(0o700)

    def launch(self, mode, port="3432"):
        return subprocess.run(
            [sys.executable, "-B", LAUNCHER, mode],
            check=False,
            env={
                "PATH": os.defpath,
                "CARGO_TARGET_DIR": str(self.root),
                "BOARD_DATA_DIR": str(self.root),
                "BOARD_PORT": port,
                "BOARD_S3_ENDPOINT": "https://invalid.example",
                "BOARD_TOKEN": "unrelated",
            },
            capture_output=True,
            text=True,
            timeout=5,
        )

    def test_combined_attaches_only_to_the_running_launcher_on_its_port(self):
        with self.ready.open() as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = self.launch("combined")
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertNotEqual(self.launch("combined", "3433").returncode, 0)
            self.assertEqual(self.ready.read_text(), "3432")

    def test_unlocked_marker_cannot_authorize_a_desktop(self):
        result = self.launch("desktop")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("start-local.sh server", result.stderr)


if __name__ == "__main__":
    unittest.main()
