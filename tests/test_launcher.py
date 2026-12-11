"""Tests for bin/ghostless (Bash) and bin/ghostless.cjs (Node) engine resolution."""

from __future__ import annotations

import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def _platform_tag() -> str | None:
    if sys.platform == "darwin":
        os_name = "darwin"
    elif sys.platform.startswith("linux"):
        os_name = "linux"
    else:
        return None
    machine = platform.machine().lower()
    if machine in ("x86_64", "amd64"):
        arch_name = "x64"
    elif machine in ("arm64", "aarch64"):
        arch_name = "arm64"
    else:
        return None
    return f"{os_name}-{arch_name}"


def _checkout_rust_bin() -> Path | None:
    if _platform_tag() is None:
        return None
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
    for name in ("ghostless", "ghostless.cjs"):
        dst = suite / "bin" / name
        shutil.copy2(ROOT / "bin" / name, dst)
        dst.chmod(0o755)
    pkg = suite / "lib" / "ghostless"
    pkg.mkdir(parents=True)
    (pkg / "__init__.py").write_text("", encoding="utf-8")
    (pkg / "__main__.py").write_text(
        "import json, os, sys\n"
        'print(json.dumps({"engine": "python", "suite": os.environ.get("GHOSTLESS_SUITE"), '
        '"launcher": os.environ.get("GHOSTLESS_LAUNCHER"), "args": sys.argv[1:]}))\n',
        encoding="utf-8",
    )
    return suite


def _clean_env(**extra: str) -> dict[str, str]:
    env = os.environ.copy()
    for key in ("GHOSTLESS_BIN", "GHOSTLESS_ENGINE", "GHOSTLESS_SUITE", "GHOSTLESS_LAUNCHER"):
        env.pop(key, None)
    env["GHOSTLESS_NO_UPDATE"] = "1"
    env["GHOSTLESS_PYTHON"] = sys.executable
    env.update(extra)
    return env


def _launchers_for_host() -> list[tuple[str, list[str], str | None]]:
    """Return available (label, argv_prefix_relative_to_suite, expected_launcher_env) tuples."""
    entries: list[tuple[str, list[str], str | None]] = []
    if os.name != "nt":
        entries.append(("bash", ["bin/ghostless"], None))
    if shutil.which("node"):
        entries.append(("node", ["node", "bin/ghostless.cjs"], "npm"))
    return entries


def _run_launcher(
    suite: Path,
    prefix: list[str],
    args: list[str],
    *,
    env: dict[str, str],
) -> subprocess.CompletedProcess[str]:
    cmd = ["node", str(suite / prefix[1]), *args] if prefix[0] == "node" else [str(suite / prefix[0]), *args]
    return subprocess.run(cmd, cwd=suite, env=env, check=False, capture_output=True, text=True)


class LauncherResolutionTests(unittest.TestCase):
    def test_resolution_precedence_and_python_fallback(self) -> None:
        tag = _platform_tag()
        if tag is None:
            self.skipTest("Native binary resolution is macOS/Linux x64/arm64 only")
        launchers = _launchers_for_host()
        self.assertTrue(launchers, "Expected at least one launcher to test")

        for label, prefix, expected_launcher in launchers:
            with self.subTest(launcher=label), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp)
                suite = _make_fake_suite(base)
                override_bin = base / "override" / "ghostless"
                packaged_bin = suite / "native" / tag / "ghostless"
                release_bin = suite / "target" / "release" / "ghostless"
                debug_bin = suite / "target" / "debug" / "ghostless"

                _write_stub(override_bin, "override")
                _write_stub(packaged_bin, "packaged")
                _write_stub(release_bin, "release")
                _write_stub(debug_bin, "debug")

                # 1. GHOSTLESS_BIN wins over everything.
                res = _run_launcher(
                    suite,
                    prefix,
                    ["--arg", "hello world"],
                    env=_clean_env(GHOSTLESS_BIN=str(override_bin)),
                )
                self.assertEqual(res.returncode, 0, res.stderr)
                payload = json.loads(res.stdout)
                self.assertEqual(payload["engine"], "override")
                self.assertEqual(payload["suite"], str(suite.resolve()))
                self.assertEqual(payload["launcher"], expected_launcher)
                self.assertEqual(payload["args"], ["--arg", "hello world"])

                # 2. Packaged native/<os>-<arch>/ghostless wins over checkout builds.
                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "packaged")

                # 3. target/release/ghostless wins over target/debug/ghostless.
                packaged_bin.unlink()
                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "release")

                # 4. target/debug/ghostless wins over Python fallback.
                release_bin.unlink()
                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "debug")

                # 5. Python fallback runs when no native binary exists.
                debug_bin.unlink()
                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                payload = json.loads(res.stdout)
                self.assertEqual(payload["engine"], "python")
                self.assertEqual(payload["suite"], str(suite.resolve()))
                self.assertEqual(payload["launcher"], expected_launcher)

    def test_engine_python_forces_python_over_all_native_candidates(self) -> None:
        tag = _platform_tag()
        if tag is None:
            self.skipTest("Native binary resolution is macOS/Linux x64/arm64 only")

        for label, prefix, _ in _launchers_for_host():
            with self.subTest(launcher=label), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp)
                suite = _make_fake_suite(base)
                override_bin = base / "override" / "ghostless"
                _write_stub(override_bin, "override")
                _write_stub(suite / "native" / tag / "ghostless", "packaged")
                _write_stub(suite / "target" / "release" / "ghostless", "release")
                _write_stub(suite / "target" / "debug" / "ghostless", "debug")

                res = _run_launcher(
                    suite,
                    prefix,
                    ["probe"],
                    env=_clean_env(GHOSTLESS_ENGINE="python", GHOSTLESS_BIN=str(override_bin)),
                )
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "python")

    def test_non_executable_native_candidates_are_skipped(self) -> None:
        tag = _platform_tag()
        if tag is None:
            self.skipTest("Native binary resolution is macOS/Linux x64/arm64 only")

        for label, prefix, _ in _launchers_for_host():
            with self.subTest(launcher=label), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp)
                suite = _make_fake_suite(base)
                packaged_bin = suite / "native" / tag / "ghostless"
                debug_bin = suite / "target" / "debug" / "ghostless"
                _write_stub(packaged_bin, "packaged")
                _write_stub(debug_bin, "debug")
                packaged_bin.chmod(0o644)

                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "debug")

                debug_bin.chmod(0o644)
                res = _run_launcher(suite, prefix, ["probe"], env=_clean_env())
                self.assertEqual(res.returncode, 0, res.stderr)
                self.assertEqual(json.loads(res.stdout)["engine"], "python")

    def test_invalid_ghostless_bin_fails_without_fallback(self) -> None:
        if os.name == "nt":
            self.skipTest("POSIX executable bit checks")

        for label, prefix, _ in _launchers_for_host():
            with self.subTest(launcher=label), tempfile.TemporaryDirectory() as tmp:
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
                        prefix,
                        ["probe"],
                        env=_clean_env(GHOSTLESS_BIN=str(bad_target)),
                    )
                    self.assertEqual(res.returncode, 1, f"{label} should reject {bad_target}")
                    self.assertIn("ghostless:", res.stderr)

    def test_exit_code_forwarding_from_native_binary(self) -> None:
        if os.name == "nt":
            self.skipTest("POSIX stub executable")

        for label, prefix, _ in _launchers_for_host():
            with self.subTest(launcher=label), tempfile.TemporaryDirectory() as tmp:
                base = Path(tmp)
                suite = _make_fake_suite(base)
                exit2_bin = base / "exit2"
                _write_stub(exit2_bin, "override", exit_code=2)

                res = _run_launcher(
                    suite,
                    prefix,
                    ["bad-flag"],
                    env=_clean_env(GHOSTLESS_BIN=str(exit2_bin)),
                )
                self.assertEqual(res.returncode, 2)
                self.assertEqual(json.loads(res.stdout)["engine"], "override")

    @unittest.skipIf(os.name == "nt", "Bash launcher runs on POSIX only")
    def test_symlinked_bash_launcher_finds_packaged_native_binary(self) -> None:
        tag = _platform_tag()
        if tag is None:
            self.skipTest("Native binary resolution is macOS/Linux x64/arm64 only")

        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            suite = _make_fake_suite(base)
            _write_stub(suite / "native" / tag / "ghostless", "packaged")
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
            self.assertEqual(payload["engine"], "packaged")
            self.assertEqual(payload["suite"], str(suite.resolve()))

    def test_checkout_launchers_exercise_python_and_rust_when_built(self) -> None:
        rust_bin = _checkout_rust_bin()
        for label, prefix, _ in _launchers_for_host():
            with self.subTest(launcher=label, engine="python"):
                py_env = _clean_env(GHOSTLESS_ENGINE="python")
                ver = _run_launcher(ROOT, prefix, ["--version"], env=py_env)
                self.assertEqual(ver.returncode, 0, ver.stderr)
                self.assertIn("ghostless 0.1.0", ver.stdout)
                which = _run_launcher(ROOT, prefix, ["which"], env=py_env)
                self.assertEqual(which.returncode, 0, which.stderr)
                self.assertIn(f"suite={ROOT.resolve()}", which.stdout)

            if rust_bin is not None:
                with self.subTest(launcher=label, engine="rust"):
                    # Point GHOSTLESS_PYTHON at a nonexistent path so a fallback would fail.
                    rust_env = _clean_env(GHOSTLESS_PYTHON="/nonexistent-ghostless-python")
                    ver = _run_launcher(ROOT, prefix, ["--version"], env=rust_env)
                    self.assertEqual(ver.returncode, 0, ver.stderr)
                    self.assertIn("ghostless 0.1.0", ver.stdout)
                    which = _run_launcher(ROOT, prefix, ["which"], env=rust_env)
                    self.assertEqual(which.returncode, 0, which.stderr)
                    self.assertIn(f"suite={ROOT.resolve()}", which.stdout)


if __name__ == "__main__":
    unittest.main()
