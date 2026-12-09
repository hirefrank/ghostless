"""Install the packed npm artifact and exercise its installed CLI, offline."""

from __future__ import annotations

import json
import os
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


def run(args: list[str], *, cwd: Path, env: dict[str, str] | None = None) -> str:
    completed = subprocess.run(args, cwd=cwd, env=env, check=False, text=True, capture_output=True)
    if completed.returncode:
        raise RuntimeError(f"{args!r} exited {completed.returncode}\n{completed.stdout}\n{completed.stderr}")
    return completed.stdout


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


def _run_cli_smoke(executable: Path, work_dir: Path, env: dict[str, str]) -> None:
    work_dir.mkdir(parents=True, exist_ok=True)
    home = work_dir / "home"
    home.mkdir()
    run_env = env.copy()
    run_env.update(
        {
            "GHOSTLESS_NO_UPDATE": "1",
            "GHOSTLESS_HOME": str(home / ".ghostless"),
            "GHOSTLESS_SKILLS_DIR": str(work_dir / "skills"),
            "HOME": str(home),
            "USERPROFILE": str(home),
        }
    )

    def cli(*args: str) -> str:
        return run([str(executable), *args], cwd=work_dir, env=run_env)

    assert "ghostless 0.1.0" in cli("--version")
    cli("install-skills")
    launcher_name = "ghostless.cmd" if os.name == "nt" else "ghostless"
    launcher = home / ".local" / "bin" / launcher_name
    if not launcher.is_file() or "ghostless launcher" not in launcher.read_text(encoding="utf-8"):
        raise RuntimeError(f"Stable launcher was not installed: {launcher}")
    skill = work_dir / "skills" / "ghostless-draft"
    assert (skill / "SKILL.md").is_file()
    assert (skill / ".ghostless-installed").is_file() if os.name == "nt" else skill.is_symlink()

    project = work_dir / "voice"
    cli("init", str(project))
    (project / "corpus" / "gold" / "mine.md").write_text(
        "I write this myself. And I write another sentence.\n", encoding="utf-8"
    )
    cli("build", "--project", str(project))
    assert (project / "voice-stats.json").is_file()
    draft = work_dir / "draft.md"
    draft.write_text("I write this myself.\n", encoding="utf-8")
    final = work_dir / "final.md"
    final.write_text("I wrote this myself. And I kept the ending.\n", encoding="utf-8")
    cli("learn", "--before", str(draft), "--after", str(final), "--project", str(project))
    cli("build", "--project", str(project))
    # A mechanical mismatch may return 1; inspect the report rather than its verdict.
    judged = subprocess.run(
        [str(executable), "judge", str(draft), "--project", str(project)],
        cwd=work_dir,
        env=run_env,
        check=False,
        text=True,
        capture_output=True,
    )
    if judged.returncode not in (0, 1) or "ghostless mechanical check" not in judged.stdout:
        raise RuntimeError(f"Installed judge failed: {judged.stdout}\n{judged.stderr}")
    # Edit sessions (from #8): start, snapshot, and finish through the
    # installed CLI, then learn once into gold/.
    session = json.loads(
        cli("start", str(draft), "--project", str(project), "--json", "--source", "https://example.org/reference")
    )
    session_dir = project / session["path"]
    if (session_dir / "before.md").read_text(encoding="utf-8") != draft.read_text(encoding="utf-8"):
        raise RuntimeError("The session baseline differs from the draft")
    snap = subprocess.run(
        [str(executable), "snapshot", "--session", session["id"], "--project", str(project)],
        cwd=work_dir,
        env=run_env,
        input=json.dumps({"after": "A better line.\n", "notes": "Cut the filler."}),
        text=True,
        capture_output=True,
        check=False,
    )
    if snap.returncode:
        raise RuntimeError(f"Installed snapshot failed: {snap.stdout}\n{snap.stderr}")
    receipt = json.loads(cli("finish", "--session", session["id"], "--project", str(project), "--json"))
    if receipt["sources"] != ["https://example.org/reference"]:
        raise RuntimeError(f"Session sources not recorded: {receipt.get('sources')!r}")
    if (session_dir / "after.md").read_text(encoding="utf-8") != "A better line.\n":
        raise RuntimeError("The session final was not stored")
    if json.loads(cli("finish", "--session", session["id"], "--project", str(project), "--json")) != receipt:
        raise RuntimeError("Finish was not idempotent")


def main() -> int:
    npm = shutil.which("npm.cmd" if os.name == "nt" else "npm")
    if npm is None:
        raise RuntimeError("npm is required for the artifact smoke test")
    with tempfile.TemporaryDirectory() as tmp:
        base = Path(tmp)
        pack = json.loads(run([npm, "pack", "--json", "--pack-destination", str(base)], cwd=ROOT))
        files = {row["path"] for row in pack[0]["files"]}
        required = {
            "bin/ghostless.cjs",
            "fixtures/sample-voice/manifest.json",
            "fixtures/sample-voice/README.md",
            "lib/ghostless/build.py",
            "lib/ghostless/cli.py",
            "lib/ghostless/harness.py",
            "lib/ghostless/io.py",
            "lib/ghostless/schema.py",
            "lib/ghostless/sessions.py",
            "skills/ghostless-draft/SKILL.md",
        }
        if not required.issubset(files):
            raise RuntimeError(f"Missing packaged files: {sorted(required - files)}")
        forbidden = sorted(
            path
            for path in files
            if path.startswith(("tests/", "scripts/", ".github/", "fixtures/contracts/", "editor/", "tla/"))
            or ".egg-info" in path
            or "__pycache__" in path
            or ".ruff_cache" in path
            or ".mypy_cache" in path
            or path.endswith((".pyc", ".pyo"))
        )
        if forbidden:
            raise RuntimeError(f"Packed forbidden build/cache/test files: {forbidden}")
        archive = base / pack[0]["filename"]
        with tarfile.open(archive, "r:gz") as tar:
            for member in tar.getmembers():
                if (
                    not member.isfile()
                    or not member.name.startswith("package/docs/")
                    or not member.name.endswith(".md")
                ):
                    continue
                extracted = tar.extractfile(member)
                if extracted is None:
                    continue
                doc_text = extracted.read().decode("utf-8")
                if "editor/" in doc_text or "editor/Cargo.toml" in doc_text:
                    lower = doc_text.lower()
                    excludes_tarball = any(
                        phrase in lower
                        for phrase in (
                            "not part of the npm package",
                            "not in the tarball",
                            "not included in the npm",
                        )
                    )
                    mentions_checkout = any(word in lower for word in ("checkout", "clone"))
                    if not (excludes_tarball and mentions_checkout):
                        raise RuntimeError(
                            f"Packed doc {member.name} references editor/ without stating it requires a Git checkout outside the npm tarball"
                        )
        prefix = base / "npm-prefix"
        run([npm, "install", "--global", "--prefix", str(prefix), str(archive)], cwd=base)
        executable = prefix / ("ghostless.cmd" if os.name == "nt" else "bin/ghostless")
        if not executable.is_file():
            raise RuntimeError(f"npm did not install the CLI: {executable}")

        clean_env = os.environ.copy()
        for key in ("GHOSTLESS_BIN", "GHOSTLESS_ENGINE"):
            clean_env.pop(key, None)

        # 1. Default installed package (no native binary bundled): exercises Python fallback.
        python_env = clean_env.copy()
        python_env["GHOSTLESS_PYTHON"] = sys.executable
        _run_cli_smoke(executable, base / "python-run", python_env)
        exercised = ["python"]

        # 2. When a built Rust binary exists on macOS/Linux, exercise GHOSTLESS_BIN,
        #    packaged native/<os>-<arch>/ghostless, and GHOSTLESS_ENGINE=python override.
        tag = _platform_tag()
        rust_bin = _checkout_rust_bin()
        if tag is not None and rust_bin is not None:
            no_python_env = clean_env.copy()
            no_python_env["GHOSTLESS_PYTHON"] = "/nonexistent-ghostless-python"
            no_python_env["GHOSTLESS_NO_UPDATE"] = "1"

            override_env = no_python_env.copy()
            override_env["GHOSTLESS_BIN"] = str(rust_bin)
            override_ver = run([str(executable), "--version"], cwd=base, env=override_env)
            if "ghostless 0.1.0" not in override_ver:
                raise RuntimeError(f"GHOSTLESS_BIN version mismatch: {override_ver!r}")

            installed_pkg = prefix / "lib" / "node_modules" / "ghostless"
            native_target = installed_pkg / "native" / tag / "ghostless"
            native_target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(rust_bin, native_target)
            native_target.chmod(0o755)

            _run_cli_smoke(executable, base / "rust-run", no_python_env)

            # Confirm GHOSTLESS_ENGINE=python bypasses the packaged native binary.
            forced_py_env = python_env.copy()
            forced_py_env["GHOSTLESS_ENGINE"] = "python"
            forced_py_env["GHOSTLESS_NO_UPDATE"] = "1"
            assert "ghostless 0.1.0" in run([str(executable), "--version"], cwd=base, env=forced_py_env)

            forced_bad_py_env = no_python_env.copy()
            forced_bad_py_env["GHOSTLESS_ENGINE"] = "python"
            forced_fail = subprocess.run(
                [str(executable), "--version"],
                cwd=base,
                env=forced_bad_py_env,
                check=False,
                text=True,
                capture_output=True,
            )
            if forced_fail.returncode == 0:
                raise RuntimeError("GHOSTLESS_ENGINE=python unexpectedly used the packaged native binary")

            exercised.append("rust")

        print(f"Installed artifact smoke passed on {sys.platform} ({', '.join(exercised)}): {archive.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
