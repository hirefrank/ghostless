"""Verify the frozen Python CLI oracle matches committed golden fixtures."""

from __future__ import annotations

import os
import subprocess
import sys
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CAPTURE = ROOT / "scripts" / "golden" / "capture.py"
GOLDEN_DIR = ROOT / "fixtures" / "golden"


class GoldenOracleTests(unittest.TestCase):
    @unittest.skipIf(
        os.name == "nt",
        "Goldens are recorded for macOS/Linux only; Windows is dropped per docs/TAURI_PLAN.md.",
    )
    def test_committed_goldens_match_python_oracle(self) -> None:
        self.assertTrue(CAPTURE.is_file(), f"Missing capture script: {CAPTURE}")
        golden_files = sorted(GOLDEN_DIR.glob("*.json"))
        self.assertGreater(len(golden_files), 0, "Expected committed golden fixtures")

        env = os.environ.copy()
        env["PYTHONUTF8"] = "1"
        env["GHOSTLESS_NO_UPDATE"] = "1"
        completed = subprocess.run(
            [sys.executable, str(CAPTURE), "--check"],
            cwd=ROOT,
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(
            completed.returncode,
            0,
            f"Golden oracle drift detected:\nstdout:\n{completed.stdout}\nstderr:\n{completed.stderr}",
        )


if __name__ == "__main__":
    unittest.main()
