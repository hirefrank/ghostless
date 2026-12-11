#!/usr/bin/env python3
"""Check scripts/build_release_manifest.py assembles and validates latest.json."""

from __future__ import annotations

import base64
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from typing import Any, cast

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "build_release_manifest.py"


def _fake_sig(version: str, asset: str) -> str:
    box = (
        "untrusted comment: signature from TEST-ONLY key\n"
        "RUSfakeSignatureBox==\n"
        f"trusted comment: timestamp:1765300000\tfile:{asset}\tversion:{version}\n"
        "Zmxha2U=\n"
    )
    return base64.b64encode(box.encode("utf-8")).decode("ascii")


class ReleaseManifestTest(unittest.TestCase):
    def setUp(self) -> None:
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)

    def _artifact(self, name: str, version: str | None) -> None:
        (self.dir / name).write_text("artifact\n", encoding="utf-8")
        if version is not None:
            (self.dir / f"{name}.sig").write_text(_fake_sig(version, name), encoding="utf-8")

    def _run(self, *args: str) -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT), *args],
            capture_output=True,
            text=True,
            encoding="utf-8",
            env={**os.environ, "PYTHONUTF8": "1"},
            check=False,
        )

    def _base_args(self, version: str) -> list[str]:
        return [
            "--version",
            version,
            "--tag",
            f"v{version}",
            "--repo",
            "hirefrank/ghostless",
            "--artifacts-dir",
            str(self.dir),
        ]

    def test_writes_shared_manifest_for_signed_artifacts(self) -> None:
        mac_asset = "Ghostless_0.1.0_aarch64.app.tar.gz"
        linux_asset = "ghostless-0.1.0-linux-x86_64.tar.gz"
        self._artifact(mac_asset, "0.1.0")
        self._artifact(linux_asset, "0.1.0")
        out = self.dir / "latest.json"

        result = self._run(
            *self._base_args("0.1.0"),
            "--platform",
            f"darwin-aarch64:{mac_asset}",
            "--platform",
            f"linux-x86_64-tarball:{linux_asset}",
            "--pub-date",
            "2026-12-10T00:00:00Z",
            "--out",
            str(out),
        )

        self.assertEqual(result.returncode, 0, result.stderr)
        manifest = cast(dict[str, Any], json.loads(out.read_text(encoding="utf-8")))
        platforms = cast(dict[str, dict[str, str]], manifest["platforms"])
        self.assertEqual(manifest["version"], "0.1.0")
        self.assertEqual(manifest["pub_date"], "2026-12-10T00:00:00Z")
        self.assertEqual(sorted(platforms), ["darwin-aarch64", "linux-x86_64-tarball"])
        self.assertTrue(platforms["darwin-aarch64"]["signature"].startswith("dW50cnVzdGVk"))
        self.assertEqual(
            platforms["linux-x86_64-tarball"]["url"],
            "https://github.com/hirefrank/ghostless/releases/download/v0.1.0/ghostless-0.1.0-linux-x86_64.tar.gz",
        )
        self.assertTrue(out.read_text(encoding="utf-8").endswith("\n"))

    def test_rejects_signature_for_a_different_version(self) -> None:
        asset = "ghostless-0.1.0-linux-x86_64.tar.gz"
        self._artifact(asset, "0.1.0")

        result = self._run(
            *self._base_args("0.2.0"),
            "--platform",
            f"linux-x86_64-tarball:{asset}",
            "--out",
            str(self.dir / "latest.json"),
        )

        self.assertEqual(result.returncode, 1)
        self.assertIn("certifies version 0.1.0", result.stderr)
        self.assertFalse((self.dir / "latest.json").exists())

    def test_requires_a_signature_unless_allow_unsigned(self) -> None:
        asset = "ghostless-0.1.0-linux-x86_64.tar.gz"
        self._artifact(asset, None)
        out = self.dir / "latest.json"

        strict = self._run(
            *self._base_args("0.1.0"),
            "--platform",
            f"linux-x86_64-tarball:{asset}",
            "--out",
            str(out),
        )
        self.assertEqual(strict.returncode, 1)
        self.assertIn("missing signature", strict.stderr)

        unsigned = self._run(
            *self._base_args("0.1.0"),
            "--allow-unsigned",
            "--platform",
            f"linux-x86_64-tarball:{asset}",
            "--out",
            str(out),
        )
        self.assertEqual(unsigned.returncode, 0, unsigned.stderr)
        manifest = cast(dict[str, Any], json.loads(out.read_text(encoding="utf-8")))
        platforms = cast(dict[str, dict[str, str]], manifest["platforms"])
        self.assertEqual(platforms["linux-x86_64-tarball"]["signature"], "PLACEHOLDER_UNSIGNED")

    def test_rejects_missing_artifact_and_malformed_spec(self) -> None:
        missing = self._run(
            *self._base_args("0.1.0"),
            "--platform",
            "linux-x86_64-tarball:absent.tar.gz",
            "--out",
            str(self.dir / "latest.json"),
        )
        self.assertEqual(missing.returncode, 1)
        self.assertIn("missing release artifact", missing.stderr)

        malformed = self._run(
            *self._base_args("0.1.0"),
            "--platform",
            "linux-x86_64-tarball",
            "--out",
            str(self.dir / "latest.json"),
        )
        self.assertEqual(malformed.returncode, 1)
        self.assertIn("expected KEY:ASSET", malformed.stderr)


if __name__ == "__main__":
    unittest.main()
