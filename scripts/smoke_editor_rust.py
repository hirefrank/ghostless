#!/usr/bin/env python3
"""Run tests/smoke_editor.py against the Rust ghostless CLI binary.

Stdlib-only wrapper that leaves tests/smoke_editor.py unmodified while steering
both its direct CLI invocations and the Rune editor's GHOSTLESS_CLI env var to
target/debug/ghostless (or an explicit GHOSTLESS_CLI override).

Usage:
  python3 scripts/smoke_editor_rust.py [--build] [smoke_editor.py args...]
  python3 scripts/smoke_editor_rust.py --headless-check [--build]
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path
from types import ModuleType

ROOT = Path(__file__).resolve().parents[1]
DEFAULT_RUST_CLI = ROOT / "target" / "debug" / ("ghostless.exe" if os.name == "nt" else "ghostless")
SMOKE_EDITOR_PATH = ROOT / "tests" / "smoke_editor.py"


def load_smoke_editor() -> ModuleType:
    spec = importlib.util.spec_from_file_location("smoke_editor", SMOKE_EDITOR_PATH)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Cannot load {SMOKE_EDITOR_PATH}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def resolve_rust_cli(*, force_build: bool) -> Path:
    override = os.environ.get("GHOSTLESS_CLI")
    if override:
        cli = Path(override).expanduser().resolve()
        if not cli.is_file():
            raise RuntimeError(f"GHOSTLESS_CLI does not exist: {cli}")
        return cli

    if force_build or not DEFAULT_RUST_CLI.is_file():
        cargo = shutil.which("cargo")
        if cargo is None:
            raise RuntimeError("cargo is required to build target/debug/ghostless")
        completed = subprocess.run(  # noqa: S603  # fixed cargo build invocation
            [cargo, "build", "--bin", "ghostless", "--locked"],
            cwd=ROOT,
            check=False,
        )
        if completed.returncode != 0:
            raise RuntimeError(f"cargo build --bin ghostless --locked failed with exit {completed.returncode}")
    if not DEFAULT_RUST_CLI.is_file():
        raise RuntimeError(f"Rust CLI binary not found: {DEFAULT_RUST_CLI}")
    return DEFAULT_RUST_CLI


def run_headless_bridge_checks(smoke: ModuleType, cli: Path) -> None:
    """Run the non-GUI CLI, workspace, and NDJSON bridge checks from smoke_editor.py."""
    cli_str = str(cli)
    with tempfile.TemporaryDirectory(prefix="ghostless-smoke-rust-") as tmp:
        base = Path(tmp)
        env = os.environ.copy()
        env.update(
            {
                "GHOSTLESS_CLI": cli_str,
                "GHOSTLESS_NO_UPDATE": "1",
                "GHOSTLESS_HOME": str(base / "home"),
                "PYTHONUTF8": "1",
            }
        )

        # 1. Exercise init + build + judge + start/snapshot/finish (idempotent), matching smoke_editor.py.
        project = base / "voice"
        smoke.run(smoke._cli_cmd(cli_str, "init", "--no-git", str(project)), cwd=base, env=env)
        draft = base / "draft.md"
        draft.write_text("It's not a note, it's a framework.\n", encoding="utf-8")
        started = json.loads(
            smoke.run(
                smoke._cli_cmd(cli_str, "start", str(draft), "--project", str(project), "--json"),
                cwd=base,
                env=env,
            )
        )
        session_id = str(started["id"])
        snap = subprocess.run(  # noqa: S603  # local ghostless CLI binary under test
            smoke._cli_cmd(cli_str, "snapshot", "--session", session_id, "--project", str(project)),
            cwd=base,
            env=env,
            input=json.dumps(
                {
                    "after": "I changed this draft. Café stays. And the ending is mine.\n",
                    "notes": "I cut the filler.",
                }
            ),
            text=True,
            encoding="utf-8",
            capture_output=True,
            check=False,
        )
        if snap.returncode != 0:
            raise RuntimeError(f"snapshot failed: {snap.stdout}\n{snap.stderr}")

        receipt = json.loads(
            smoke.run(
                smoke._cli_cmd(cli_str, "finish", "--session", session_id, "--project", str(project), "--json"),
                cwd=base,
                env=env,
            )
        )
        again = json.loads(
            smoke.run(
                smoke._cli_cmd(cli_str, "finish", "--session", session_id, "--project", str(project), "--json"),
                cwd=base,
                env=env,
            )
        )
        if again != receipt:
            raise RuntimeError("Finish was not idempotent against Rust CLI")

        smoke.run(smoke._cli_cmd(cli_str, "build", "--project", str(project)), cwd=base, env=env)
        judged = subprocess.run(  # noqa: S603  # local ghostless CLI binary under test
            smoke._cli_cmd(
                cli_str,
                "judge",
                str(project / "sessions" / session_id / "after.md"),
                "--project",
                str(project),
            ),
            cwd=base,
            env=env,
            text=True,
            encoding="utf-8",
            capture_output=True,
            check=False,
        )
        if judged.returncode not in (0, 1) or "ghostless mechanical check" not in judged.stdout:
            raise RuntimeError(f"Cannot judge finished draft via Rust CLI: {judged.stdout}\n{judged.stderr}")

        # 2. Exercise smoke_editor.studio_workspace against the Rust binary.
        _workspace, studio_voice, studio_draft = smoke.studio_workspace(base, cli_str, env)

        # 3. Exercise the persistent NDJSON bridge protocol directly against GHOSTLESS_CLI.
        requests = [
            {"id": 1, "method": "ping", "params": {}},
            {"id": 2, "method": "resolve_project", "params": {"path": str(studio_draft.parent)}},
            {
                "id": 3,
                "method": "judge_text",
                "params": {"project": str(studio_voice), "text": smoke.STUDIO_DRAFT, "section": None},
            },
            {"id": 4, "method": "sessions_list", "params": {"project": str(studio_voice)}},
            {"id": 5, "method": "build", "params": {"project": str(studio_voice)}},
        ]
        ndjson_in = "".join(json.dumps(req, separators=(",", ":")) + "\n" for req in requests)
        bridge = subprocess.run(  # noqa: S603  # local ghostless CLI binary under test
            smoke._cli_cmd(cli_str, "bridge"),
            cwd=base,
            env=env,
            input=ndjson_in,
            text=True,
            encoding="utf-8",
            capture_output=True,
            check=False,
        )
        if bridge.returncode != 0 or bridge.stderr:
            raise RuntimeError(f"Rust bridge failed ({bridge.returncode}): {bridge.stderr}")
        lines = bridge.stdout.splitlines()
        if len(lines) != len(requests):
            raise RuntimeError(f"Expected {len(requests)} bridge replies, got {len(lines)}")
        for req, raw_line in zip(requests, lines, strict=True):
            reply = json.loads(raw_line)
            if reply.get("id") != req["id"] or reply.get("ok") is not True:
                raise RuntimeError(f"Bridge reply failed for {req['method']}: {reply!r}")

    print(f"Rust CLI headless smoke_editor checks passed ({cli})")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--build",
        action="store_true",
        help="Build target/debug/ghostless with cargo before running.",
    )
    parser.add_argument(
        "--headless-check",
        action="store_true",
        help="Run the non-GUI CLI, workspace, and bridge checks without the Rune editor binary.",
    )
    args, remainder = parser.parse_known_args(argv)

    rust_cli = resolve_rust_cli(force_build=args.build)
    smoke = load_smoke_editor()

    if args.headless_check:
        run_headless_bridge_checks(smoke, rust_cli)
        return 0

    if not smoke.EDITOR.is_file():
        print(
            f"Rune editor binary is not built: {smoke.EDITOR}\n"
            "Build it first (`cargo build --manifest-path editor/Cargo.toml --locked --release`, "
            "requiring libxkbcommon-dev on Linux) or pass --headless-check for non-GUI bridge checks.",
            file=sys.stderr,
        )
        return 2

    # Point tests/smoke_editor.py at the Rust CLI without modifying tests/smoke_editor.py.
    os.environ["GHOSTLESS_CLI"] = str(rust_cli)
    smoke.find_cli = lambda: str(rust_cli)
    sys.argv = [str(SMOKE_EDITOR_PATH), *remainder]
    smoke.main()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
