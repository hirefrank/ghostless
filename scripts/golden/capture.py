#!/usr/bin/env python3
"""Capture or verify golden outputs from the frozen Python ghostless CLI oracle.

Stdlib-only script.

Usage:
  python3 scripts/golden/capture.py           # regenerate fixtures/golden/*.json
  python3 scripts/golden/capture.py --check   # regenerate into a temp dir and diff
"""

from __future__ import annotations

import argparse
import difflib
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from datetime import UTC, datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
CASES_PATH = Path(__file__).resolve().parent / "cases.json"
GOLDEN_DIR = ROOT / "fixtures" / "golden"
SAMPLE_VOICE = ROOT / "fixtures" / "sample-voice"

ISO_TIMESTAMP_RE = re.compile(r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d+)?(?:Z|\+00:00)")
PYTHON_VERSION_RE = re.compile(r"(?m)^Python: \d+\.\d+\.\d+$")
# Oracle normalisations for CPython stdlib argparse formatting drift across 3.11-3.13:
# 1. Choice quoting in invalid-choice errors changed between quoted repr ('init', ...)
#    and unquoted str (init, ...) across 3.12/3.13 patch releases (gh-120378 / gh-125355).
#    Normalise to the modern unquoted form.
ARGPARSE_CHOICES_RE = re.compile(r"(invalid choice: [^\n]+? \(choose from )([^)\n]+)(\))")
# 2. Python 3.13 keeps subparser `{choices} ...` together on one usage line (gh-75949),
#    whereas 3.11-3.12 wrapped `...` onto a continuation line. Normalise to the 3.13 form.
ARGPARSE_USAGE_ELLIPSIS_RE = re.compile(r"(\{[^}\n]+\})\n[ ]+\.\.\.(?=\n)")
# 3. Python 3.13 prints the metavar once for aliased value options (`--agent, --agents AGENT`,
#    gh-53520), whereas 3.11-3.12 repeated it per flag (`--agent AGENT, --agents AGENT`).
#    Normalise to the 3.13 form.
ARGPARSE_OPTION_METAVAR_RE = re.compile(r"(?m)^([ ]+)(--?[A-Za-z0-9-]+) ([A-Z0-9_]+), (--?[A-Za-z0-9-]+) \3(?=$|  )")
MAX_INLINE_BYTES = 65536


def _utc_today() -> str:
    return datetime.now(UTC).strftime("%Y-%m-%d")


def _substitute(template: str, mapping: dict[str, str]) -> str:
    result = template
    for key, value in mapping.items():
        result = result.replace(key, value)
    return result


def _normalize_argparse_choices(match: re.Match[str]) -> str:
    prefix, raw_choices, suffix = match.groups()
    items = [item.strip() for item in raw_choices.split(",")]
    unquoted = [item[1:-1] if len(item) >= 2 and item[0] == "'" and item[-1] == "'" else item for item in items]
    return f"{prefix}{', '.join(unquoted)}{suffix}"


def _normalize_argparse(text: str) -> str:
    """Normalise Python-version-sensitive argparse help/error output to the modern form."""
    out = ARGPARSE_CHOICES_RE.sub(_normalize_argparse_choices, text)
    if "usage: " in out:
        out = ARGPARSE_USAGE_ELLIPSIS_RE.sub(r"\1 ...", out)
        out = ARGPARSE_OPTION_METAVAR_RE.sub(r"\1\2, \4 \3", out)
    return out


def _normalize(text: str, *, tmp_paths: list[str], suite_root: str, today: str) -> str:
    out = text
    # Replace temp paths before suite root, longest first.
    for path in sorted(set(tmp_paths), key=len, reverse=True):
        if path:
            out = out.replace(path, "<TMP>")
    if suite_root:
        out = out.replace(suite_root, "<SUITE>")
    out = ISO_TIMESTAMP_RE.sub("<TIMESTAMP>", out)
    out = PYTHON_VERSION_RE.sub("Python: <PYTHON>", out)
    if today:
        out = out.replace(today, "<TODAY>")
    return out


def _snapshot_tree(root: Path) -> dict[str, bytes]:
    files: dict[str, bytes] = {}
    for path in sorted(root.rglob("*")):
        if not path.is_file():
            continue
        rel = path.relative_to(root).as_posix()
        if "/.git/" in f"/{rel}/" or rel.startswith(".git/"):
            continue
        files[rel] = path.read_bytes()
    return files


def _base_env(home_dir: Path) -> dict[str, str]:
    env = os.environ.copy()
    for key in (
        "GHOSTLESS_PROJECT",
        "GHOSTLESS_SUITE",
        "GHOSTLESS_LAUNCHER",
        "GHOSTLESS_STABLE_LAUNCHER",
        "GHOSTLESS_EDITOR",
        "GHOSTLESS_SKILLS_DIR",
        "GHOSTLESS_PYTHON",
        "GHOSTLESS_UPDATE_CHECK",
        "GHOSTLESS_JUST_UPDATED",
        "GHOSTLESS_UPDATE_INTERVAL_SECONDS",
        "GHOSTLESS_STUB_OUT",
        "GHOSTLESS_STUB_EXIT",
        "GHOSTLESS_STUB_GIT_DIFF",
        "GHOSTLESS_STUB_GIT_CACHED",
        "GHOSTLESS_STUB_GIT_PULL",
        "NPM_CONFIG_PREFIX",
        "FORCE_COLOR",
    ):
        env.pop(key, None)
    env["COLUMNS"] = "80"
    env["NO_COLOR"] = "1"
    env["GHOSTLESS_NO_UPDATE"] = "1"
    env["PYTHONUTF8"] = "1"
    env["PYTHONPATH"] = str(ROOT / "lib")
    env["HOME"] = str(home_dir)
    env["USERPROFILE"] = str(home_dir)
    env["GHOSTLESS_HOME"] = str(home_dir / ".ghostless")
    return env


def _write_editor_stub(tmp_dir: Path) -> None:
    stub = tmp_dir / "stub-editor"
    stub.write_text(
        "#!/bin/sh\n"
        'out="${GHOSTLESS_STUB_OUT:-$(dirname "$0")/editor-argv.txt}"\n'
        ': > "$out"\n'
        'for arg in "$@"; do\n'
        '  printf \'%s\\n\' "$arg" >> "$out"\n'
        "done\n"
        'exit "${GHOSTLESS_STUB_EXIT:-0}"\n',
        encoding="utf-8",
        newline="\n",
    )
    stub.chmod(0o755)


def _write_python_stub(tmp_dir: Path) -> None:
    bin_dir = tmp_dir / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    stub = bin_dir / "python3"
    stub.write_text(
        '#!/bin/sh\necho "Python 3.12.0"\n',
        encoding="utf-8",
        newline="\n",
    )
    stub.chmod(0o755)


def _write_git_stub(tmp_dir: Path) -> None:
    bin_dir = tmp_dir / "bin"
    bin_dir.mkdir(parents=True, exist_ok=True)
    stub = bin_dir / "git"
    stub.write_text(
        "#!/bin/sh\n"
        'case "$*" in\n'
        '  *"diff --cached --quiet"*) exit "${GHOSTLESS_STUB_GIT_CACHED:-0}" ;;\n'
        '  *"diff --quiet"*) exit "${GHOSTLESS_STUB_GIT_DIFF:-0}" ;;\n'
        '  *"pull --ff-only"*) exit "${GHOSTLESS_STUB_GIT_PULL:-0}" ;;\n'
        "  *) exit 0 ;;\n"
        "esac\n",
        encoding="utf-8",
        newline="\n",
    )
    stub.chmod(0o755)


def _write_temp_suite(suite_dir: Path, *, git_dir: bool) -> None:
    (suite_dir / "bin").mkdir(parents=True, exist_ok=True)
    (suite_dir / "package.json").write_text(
        '{"name": "ghostless", "version": "0.1.0"}\n',
        encoding="utf-8",
        newline="\n",
    )
    (suite_dir / "bin" / "ghostless").write_text("#!/bin/sh\n", encoding="utf-8", newline="\n")
    shutil.copytree(ROOT / "skills", suite_dir / "skills")
    if git_dir:
        (suite_dir / ".git").mkdir(parents=True, exist_ok=True)


def _run_python_cli(
    argv: list[str],
    *,
    cwd: Path,
    env: dict[str, str],
    stdin_text: str | None = None,
) -> subprocess.CompletedProcess[bytes]:
    if stdin_text is not None:
        return subprocess.run(
            [sys.executable, "-m", "ghostless", *argv],
            cwd=cwd,
            env=env,
            input=stdin_text.encode("utf-8"),
            capture_output=True,
            check=False,
        )
    return subprocess.run(
        [sys.executable, "-m", "ghostless", *argv],
        cwd=cwd,
        env=env,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        check=False,
    )


def _capture_case(case: dict[str, object]) -> dict[str, object]:
    name = str(case["name"])
    setup = str(case["setup"])
    raw_argv_obj = case["argv"]
    if not isinstance(raw_argv_obj, list):
        raise ValueError(f"argv must be a list in case {name!r}")
    raw_argv = [str(item) for item in raw_argv_obj]
    raw_stdin = case.get("stdin")
    raw_files = case.get("files") or {}
    raw_env = case.get("env") or {}

    assert isinstance(raw_files, dict)
    assert isinstance(raw_env, dict)
    assert raw_stdin is None or isinstance(raw_stdin, str)

    today = _utc_today()
    suite_root = str(ROOT.resolve())

    with tempfile.TemporaryDirectory(prefix="ghostless-golden-") as raw_tmp:
        tmp_raw_path = Path(raw_tmp)
        tmp_dir = tmp_raw_path.resolve()
        home_dir = tmp_dir / "home"
        home_dir.mkdir(parents=True, exist_ok=True)
        project_dir = tmp_dir / "project"
        empty_dir = tmp_dir / "empty"

        env = _base_env(home_dir)

        if setup == "empty":
            empty_dir.mkdir(parents=True, exist_ok=True)
            cwd = empty_dir
        elif setup == "sample":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
        elif setup == "sample_built":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            prep = _run_python_cli(["build"], cwd=project_dir, env=env)
            if prep.returncode != 0:
                raise RuntimeError(f"setup build failed for {name}: {prep.stderr.decode('utf-8', 'replace')}")
        elif setup == "sample_stale":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            prep = _run_python_cli(["build"], cwd=project_dir, env=env)
            if prep.returncode != 0:
                raise RuntimeError(f"setup build failed for {name}: {prep.stderr.decode('utf-8', 'replace')}")
            stats_mtime = (project_dir / "voice-stats.json").stat().st_mtime_ns
            desk = project_dir / "corpus" / "gold" / "notes" / "desk.md"
            desk.write_text(
                desk.read_text(encoding="utf-8") + "\nI add one fresh line.\n",
                encoding="utf-8",
            )
            newer = stats_mtime + 10_000_000_000
            os.utime(desk, ns=(newer, newer))
        elif setup == "sample_from_empty":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            empty_dir.mkdir(parents=True, exist_ok=True)
            cwd = empty_dir
        elif setup == "sample_with_session":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            prep = _run_python_cli(
                ["start", str(project_dir / "drafts" / "ai-ish.md"), "--section", "notes"],
                cwd=project_dir,
                env=env,
            )
            if prep.returncode != 0:
                raise RuntimeError(f"setup start failed for {name}: {prep.stderr.decode('utf-8', 'replace')}")
        elif setup == "sample_with_editor_stub":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            _write_editor_stub(tmp_dir)
        elif setup == "sample_with_session_and_editor_stub":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            prep = _run_python_cli(
                ["start", str(project_dir / "drafts" / "ai-ish.md"), "--section", "notes"],
                cwd=project_dir,
                env=env,
            )
            if prep.returncode != 0:
                raise RuntimeError(f"setup start failed for {name}: {prep.stderr.decode('utf-8', 'replace')}")
            _write_editor_stub(tmp_dir)
        elif setup == "empty_with_python_stub":
            empty_dir.mkdir(parents=True, exist_ok=True)
            _write_python_stub(tmp_dir)
            cwd = empty_dir
        elif setup == "sample_with_installed_skills":
            shutil.copytree(SAMPLE_VOICE, project_dir)
            cwd = project_dir
            _write_python_stub(tmp_dir)
            _write_editor_stub(tmp_dir)
            prep_env = env.copy()
            prep_env["PATH"] = ""
            prep = _run_python_cli(
                ["install-skills", "--agent", "claude-code"],
                cwd=project_dir,
                env=prep_env,
            )
            if prep.returncode != 0:
                raise RuntimeError(
                    f"setup install-skills failed for {name}: {prep.stderr.decode('utf-8', 'replace')}"
                )
        elif setup == "home_with_installed_skills":
            empty_dir.mkdir(parents=True, exist_ok=True)
            cwd = empty_dir
            prep_env = env.copy()
            prep_env["PATH"] = ""
            prep = _run_python_cli(
                ["install-skills", "--agent", "cursor", "--copy"],
                cwd=empty_dir,
                env=prep_env,
            )
            if prep.returncode != 0:
                raise RuntimeError(
                    f"setup install-skills failed for {name}: {prep.stderr.decode('utf-8', 'replace')}"
                )
        elif setup == "temp_git_checkout":
            empty_dir.mkdir(parents=True, exist_ok=True)
            _write_temp_suite(tmp_dir / "checkout", git_dir=True)
            _write_temp_suite(tmp_dir / "plain-suite", git_dir=False)
            _write_git_stub(tmp_dir)
            cwd = empty_dir
        else:
            raise ValueError(f"Unknown setup {setup!r} in case {name!r}")

        mapping = {
            "{PROJECT}": str(project_dir),
            "{EMPTY}": str(empty_dir),
            "{TMP}": str(tmp_dir),
            "{HOME}": str(home_dir),
            "{TODAY}": today,
        }

        for rel_path, content in raw_files.items():
            target = tmp_dir / str(rel_path)
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(str(content).encode("utf-8"))

        for key, value in raw_env.items():
            env[str(key)] = _substitute(str(value), mapping)

        argv = [_substitute(arg, mapping) for arg in raw_argv]
        stdin_text = _substitute(raw_stdin, mapping) if raw_stdin is not None else None

        before = _snapshot_tree(tmp_dir)
        completed = _run_python_cli(argv, cwd=cwd, env=env, stdin_text=stdin_text)
        after = _snapshot_tree(tmp_dir)

        tmp_paths = [str(tmp_dir), str(tmp_raw_path)]

        def norm(value: str) -> str:
            return _normalize(value, tmp_paths=tmp_paths, suite_root=suite_root, today=today)

        written_files: list[dict[str, object]] = []
        for rel, data in sorted(after.items()):
            if before.get(rel) == data:
                continue
            norm_path = norm(rel)
            if len(data) <= MAX_INLINE_BYTES:
                try:
                    decoded = data.decode("utf-8")
                except UnicodeDecodeError:
                    written_files.append(
                        {
                            "bytes": len(data),
                            "path": norm_path,
                            "sha256": hashlib.sha256(data).hexdigest(),
                        }
                    )
                else:
                    written_files.append(
                        {
                            "content": norm(decoded),
                            "path": norm_path,
                        }
                    )
            else:
                written_files.append(
                    {
                        "bytes": len(data),
                        "path": norm_path,
                        "sha256": hashlib.sha256(data).hexdigest(),
                    }
                )
        written_files.sort(key=lambda item: str(item["path"]))

        return {
            "argv": raw_argv,
            "env": {str(k): str(v) for k, v in sorted(raw_env.items())},
            "exit_code": completed.returncode,
            "files": {str(k): str(v) for k, v in sorted(raw_files.items())},
            "name": name,
            "setup": setup,
            "stderr": _normalize_argparse(norm(completed.stderr.decode("utf-8", errors="replace"))),
            "stdin": raw_stdin,
            "stdout": _normalize_argparse(norm(completed.stdout.decode("utf-8", errors="replace"))),
            "written_files": written_files,
        }


def _render_golden(record: dict[str, object]) -> str:
    return json.dumps(record, indent=2, ensure_ascii=False, sort_keys=True) + "\n"


def capture_all(output_dir: Path) -> list[str]:
    cases_raw = json.loads(CASES_PATH.read_text(encoding="utf-8"))
    if not isinstance(cases_raw, list):
        raise ValueError("cases.json must contain a list of cases")
    output_dir.mkdir(parents=True, exist_ok=True)
    names: list[str] = []
    seen: set[str] = set()
    for case in cases_raw:
        if not isinstance(case, dict):
            raise ValueError("Each case in cases.json must be an object")
        name = str(case["name"])
        if name in seen:
            raise ValueError(f"Duplicate golden case name: {name}")
        seen.add(name)
        record = _capture_case(case)
        (output_dir / f"{name}.json").write_text(_render_golden(record), encoding="utf-8", newline="\n")
        names.append(name)
    # Remove any stale golden files not in cases.json.
    for existing in sorted(output_dir.glob("*.json")):
        if existing.stem not in seen:
            existing.unlink()
    return names


def check_goldens(golden_dir: Path) -> list[str]:
    errors: list[str] = []
    with tempfile.TemporaryDirectory(prefix="ghostless-golden-check-") as tmp:
        fresh_dir = Path(tmp) / "golden"
        capture_all(fresh_dir)

        expected_files = sorted(p.name for p in fresh_dir.glob("*.json"))
        actual_files = sorted(p.name for p in golden_dir.glob("*.json")) if golden_dir.is_dir() else []

        missing = sorted(set(expected_files) - set(actual_files))
        extra = sorted(set(actual_files) - set(expected_files))
        if missing:
            errors.append(f"Missing committed golden files: {missing}")
        if extra:
            errors.append(f"Extra committed golden files not in cases.json: {extra}")

        for filename in sorted(set(expected_files) & set(actual_files)):
            expected = (fresh_dir / filename).read_text(encoding="utf-8")
            actual = (golden_dir / filename).read_text(encoding="utf-8")
            if expected != actual:
                diff = "".join(
                    difflib.unified_diff(
                        actual.splitlines(keepends=True),
                        expected.splitlines(keepends=True),
                        fromfile=f"committed/{filename}",
                        tofile=f"fresh/{filename}",
                    )
                )
                errors.append(f"Drift in {filename}:\n{diff}")
    return errors


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Capture or check ghostless Python oracle goldens.")
    parser.add_argument(
        "--check",
        action="store_true",
        help="Regenerate into a temp dir and diff against fixtures/golden/ (nonzero on drift).",
    )
    args = parser.parse_args(argv)

    if args.check:
        errors = check_goldens(GOLDEN_DIR)
        if errors:
            for err in errors:
                print(err, file=sys.stderr)
            return 1
        count = len(list(GOLDEN_DIR.glob("*.json")))
        print(f"golden check: ok ({count} cases match)")
        return 0

    names = capture_all(GOLDEN_DIR)
    print(f"golden capture: wrote {len(names)} cases to {GOLDEN_DIR.relative_to(ROOT)}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
