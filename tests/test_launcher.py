"""Tests for native-binary resolution in bin/ghostless (Bash)."""

from __future__ import annotations

import json
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def _checkout_rust_bin() -> Path | None:
    for rel in ("target/release/ghostless", "target/debug/ghostless"):
        cand = ROOT / rel
        if cand.is_file() and os.access(cand, os.X_OK):
            return cand
    return None


def _write_stub(path: Path, tag: str, *, exit_code: int = 0) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    script = (
        "#!/bin/sh\n"
        f'exec "{sys.executable}" -c '
        "'import json, os, sys; "
        'print(json.dumps({"engine": sys.argv[1], "suite": os.environ.get("GHOSTLESS_SUITE"), '
        '"launcher": os.environ.get("GHOSTLESS_LAUNCHER"), "args": sys.argv[3:]})); '
        "sys.exit(int(sys.argv[2]))' "
        f'"{tag}" "{exit_code}" "$@"\n'
    )
    path.write_text(script, encoding="utf-8")
    path.chmod(0o755)


def _make_fake_suite(base: Path) -> Path:
    suite = base / "suite"
    (suite / "bin").mkdir(parents=True)
    dst = suite / "bin" / "ghostless"
    shutil.copy2(ROOT / "bin" / "ghostless", dst)
    dst.chmod(0o755)
    return suite


def _clean_env(**extra: str) -> dict[str, str]:
    env = os.environ.copy()
    for key in ("GHOSTLESS_BIN", "GHOSTLESS_SUITE", "GHOSTLESS_LAUNCHER"):
        env.pop(key, None)
    env["GHOSTLESS_NO_UPDATE"] = "1"
    env.update(extra)
    return env


def _run_launcher(
    suite: Path,
    args: list[str],
    *,
    env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [str(suite / "bin" / "ghostless"), *args],
        cwd=suite,
        env=env,
        check=False,
        capture_output=True,
        text=True,
    )


@unittest.skipIf(os.name == "nt", "Bash launcher runs on POSIX only")
class LauncherResolutionTests(unittest.TestCase):
    def test_resolution_precedence_and_missing_binary_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            override_bin = base / "override" / "ghostless"
            release_bin = suite / "target" / "release" / "ghostless"
            debug_bin = suite / "target" / "debug" / "ghostless"

            _write_stub(override_bin, "override")
            _write_stub(release_bin, "release")
            _write_stub(debug_bin, "debug")

            # 1. GHOSTLESS_BIN wins over everything.
            res = _run_launcher(
                suite,
                ["--arg", "hello world"],
                env=_clean_env(GHOSTLESS_BIN=str(override_bin)),
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            payload = json.loads(res.stdout)
            self.assertEqual(payload["engine"], "override")
            self.assertEqual(payload["suite"], str(suite.resolve()))
            self.assertIsNone(payload["launcher"])
            self.assertEqual(payload["args"], ["--arg", "hello world"])

            # 2. target/release/ghostless wins over target/debug/ghostless.
            res = _run_launcher(suite, ["probe"], env=_clean_env())
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertEqual(json.loads(res.stdout)["engine"], "release")

            # 3. target/debug/ghostless is the last candidate.
            release_bin.unlink()
            res = _run_launcher(suite, ["probe"], env=_clean_env())
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertEqual(json.loads(res.stdout)["engine"], "debug")

            # 4. With no native binary, fail with one clear line instead of falling back.
            debug_bin.unlink()
            res = _run_launcher(suite, ["probe"], env=_clean_env())
            self.assertEqual(res.returncode, 1)
            self.assertEqual(res.stdout, "")
            self.assertIn("ghostless: no native binary found", res.stderr)
            self.assertEqual(len(res.stderr.strip().splitlines()), 1)

    def test_non_executable_build_candidates_are_skipped(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            release_bin = suite / "target" / "release" / "ghostless"
            debug_bin = suite / "target" / "debug" / "ghostless"
            _write_stub(release_bin, "release")
            _write_stub(debug_bin, "debug")
            release_bin.chmod(0o644)

            res = _run_launcher(suite, ["probe"], env=_clean_env())
            self.assertEqual(res.returncode, 0, res.stderr)
            self.assertEqual(json.loads(res.stdout)["engine"], "debug")

            debug_bin.chmod(0o644)
            res = _run_launcher(suite, ["probe"], env=_clean_env())
            self.assertEqual(res.returncode, 1)
            self.assertIn("ghostless: no native binary found", res.stderr)

    def test_invalid_ghostless_bin_fails_without_fallback(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            non_exec = base / "not-exec"
            non_exec.write_text("#!/bin/sh\necho nope\n", encoding="utf-8")
            non_exec.chmod(0o644)
            missing = base / "does-not-exist"
            directory = base / "a-dir"
            directory.mkdir()

            for bad_target in (missing, non_exec, directory):
                res = _run_launcher(
                    suite,
                    ["probe"],
                    env=_clean_env(GHOSTLESS_BIN=str(bad_target)),
                )
                self.assertEqual(res.returncode, 1, f"should reject {bad_target}")
                self.assertIn("ghostless:", res.stderr)

    def test_exit_code_forwarding_from_native_binary(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            exit2_bin = base / "exit2"
            _write_stub(exit2_bin, "override", exit_code=2)

            res = _run_launcher(
                suite,
                ["bad-flag"],
                env=_clean_env(GHOSTLESS_BIN=str(exit2_bin)),
            )
            self.assertEqual(res.returncode, 2)
            self.assertEqual(json.loads(res.stdout)["engine"], "override")

    def test_symlinked_bash_launcher_finds_checkout_build(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            _write_stub(suite / "target" / "release" / "ghostless", "release")
            link_dir = base / "elsewhere"
            link_dir.mkdir()
            link = link_dir / "ghostless"
            link.symlink_to(suite / "bin" / "ghostless")

            res = subprocess.run(
                [str(link), "probe"],
                cwd=link_dir,
                env=_clean_env(),
                check=False,
                capture_output=True,
                text=True,
            )
            self.assertEqual(res.returncode, 0, res.stderr)
            payload = json.loads(res.stdout)
            self.assertEqual(payload["engine"], "release")
            self.assertEqual(payload["suite"], str(suite.resolve()))

    def test_checkout_launcher_runs_a_built_binary_when_available(self) -> None:
        rust_bin = _checkout_rust_bin()
        if rust_bin is None:
            self.skipTest("No target/{release,debug}/ghostless build in this checkout")
        ver = subprocess.run(
            [str(ROOT / "bin" / "ghostless"), "--version"],
            cwd=ROOT,
            env=_clean_env(),
            check=False,
            capture_output=True,
            text=True,
        )
        self.assertEqual(ver.returncode, 0, ver.stderr)
        self.assertIn("ghostless 0.1.0", ver.stdout)
        which = subprocess.run(
            [str(ROOT / "bin" / "ghostless"), "which"],
            cwd=ROOT,
            env=_clean_env(),
            check=False,
            capture_output=True,
            text=True,
        )
        self.assertEqual(which.returncode, 0, which.stderr)
        self.assertIn(f"suite={ROOT.resolve()}", which.stdout)


if __name__ == "__main__":
    unittest.main()
