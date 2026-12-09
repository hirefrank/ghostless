#!/usr/bin/env bash
# Run ghostless tests. Quiet unless a test fails.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export PYTHONPATH="$ROOT/lib${PYTHONPATH:+:$PYTHONPATH}"
export PYTHONUTF8=1
export GHOSTLESS_NO_UPDATE=1
python3 -m unittest discover -s "$ROOT/tests" -p 'test_*.py'
bash -n "$ROOT/bin/ghostless" "$ROOT/setup" "$ROOT/tests/run.sh"
env -u GHOSTLESS_BIN GHOSTLESS_ENGINE=python "$ROOT/bin/ghostless" --version >/dev/null
if [[ (-f "$ROOT/target/release/ghostless" && -x "$ROOT/target/release/ghostless") || (-f "$ROOT/target/debug/ghostless" && -x "$ROOT/target/debug/ghostless") ]]; then
  env -u GHOSTLESS_BIN -u GHOSTLESS_ENGINE GHOSTLESS_PYTHON=/nonexistent-ghostless-python "$ROOT/bin/ghostless" --version >/dev/null
fi
