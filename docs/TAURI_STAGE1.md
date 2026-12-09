# Tauri Migration — Stage 1 Progress Tracker

Living tracker for Step 1 (`lib/ghostless/` -> `ghostless-core` + `crates/cli`) of [docs/TAURI_PLAN.md](TAURI_PLAN.md).

> Note: `editor/` (the Rune desktop editor) is not part of the npm package and requires a Git checkout; it stays untouched in tree and excluded from the root Cargo workspace during Stage 1.

## Module port status (22 functional modules)

| Python module (`lib/ghostless/`) | Rust target | Status | Notes |
| --- | --- | --- | --- |
| `io.py` | `ghostless-core::io` | ported + parity-verified | Atomic writes, `PythonJsonFormatter`, `StrictFloatSerializer`, `round_half_to_even`, `py_repr_str`, UTC ISO/date, `text_preview`, `sha256_text`, `File::lock`. |
| `paths.py` | `ghostless-core::paths` | ported + parity-verified | `suite_root`, `data_home`, `version`, `load_home_config`, `set_default_project`, `find_project_with_source` precedence. |
| `text.py` | `ghostless-core::text` | ported + parity-verified | Non-prose stripping, frontmatter, Unicode `[\p{L}\p{Nl}\p{No}]` words, `icu_casemap` casefold, contractions, em dashes, sentence splitting, `measure`. |
| `tells.py` | `ghostless-core::tells` | ported + parity-verified | 62-entry `AI_TELLS`, longest-span-first `split_catalog` / `ban_hits`, `structural_tells`, Unicode-scalar excerpts. |
| `schema.py` | `ghostless-core::schema` | ported + parity-verified | Constants, core enums, `PyNumber` (Python `int \| float` parity), full stats/judge/project/learn/rules/checks/session/bridge/eval/grade schemas with Python insertion-ordered `EvalReport` serialization. |
| `stats.py` | `ghostless-core::stats` | ported + parity-verified | Pools, weights, 25% `edited` cap, weighted medians, signature phrases, `apply_overrides`, `corpus_confidence`. |
| `project.py` | `ghostless-core::project` | ported + parity-verified | Manifest validation, overrides/placeholder validation, discovery, provenance, `init`/`migrate`/`save_note`, `Command::new("git")` local repo management, path containment. |
| `build.py` | `ghostless-core::build` | ported + parity-verified | `build_voice`, `stale_inputs` (modification time + deleted input detection). |
| `guide.py` | `ghostless-core::guide` | ported + parity-verified | `render_guide`, `render_paste`, exact `_num`/`_pct`/`json_compact` formatting. |
| `export.py` | `ghostless-core::export` | ported + parity-verified | `gold_excerpts`, `write_export` (`--excerpts`, `--out`). |
| `learn.py` | `ghostless-core::learn` (+ `difflib`) | ported + parity-verified | `SequenceMatcher` (`autojunk=False`/`True`), moved-span matching, structural diffs, edit receipts, `learn_edit`, `promote_final`, `refresh_edit_summary`, `render_edits_markdown`. |
| `rules.py` | `ghostless-core::rules` | ported + parity-verified | Rule mining, snippets/counterexamples, `rejected > retired > confirmed` decisions, `rules_summary`. |
| `checks.py` | `ghostless-core::checks` | ported + parity-verified | Check extraction, witness validation, `passes_check`, `confirm`/`reject`/`add`, `checks_summary`, `draft_skill_paths`, and `grade_confirmed` (`stats/check-grades/<session>.json` fingerprinting and persistence). |
| `sessions.py` | `ghostless-core::sessions` | ported + parity-verified | `start_session`, `list_sessions`, `snapshot_session`, idempotent `finish_session` with `beforeSha256` verification and `receipt.json` authority. |
| `judge.py` | `ghostless-core::judge` | ported + parity-verified | Mechanical scoring, confidence levels, overrides, confirmed cut rules, placeholder detection, `format_report`. |
| `eval.py` | `ghostless-core::eval` (+ `mt19937`) | ported + parity-verified | Exact CPython MT19937 (`init_by_array`, `random`, `getrandbits`, `randbelow`, `sample` pool/set branches, `shuffle`), seeded holdout splits, leave-one-out CV, `holdouts/`, Pearson/Spearman correlations, `format_eval`. |
| `cli.py` | `crates/cli/src/lib.rs` | partial | Full `clap` subcommand tree + exit-code contract (`0`/`1`/`2`); `--version`/`-V`, `locate`, `use`, `which`, `bridge`, `init`, `migrate`, `build`, `judge`, `export`, `save`, `learn`, `promote`, `rules`, `checks`, `eval`, `start`, `snapshot`, `finish`, `sessions` (list) wired; `edit`, `sessions --open`, and maintenance commands remain for 1c / Step 2. |
| `format.py` | `crates/cli/src/format.rs` | ported + parity-verified | Human-readable CLI formatters (`format_build`, `format_rules`, `format_checks`, `print_started`, `print_saved_checks`). |
| `bridge.py` | `crates/cli/src/bridge.rs` | ported + parity-verified | Strict NDJSON framing, mtime-cached `voice-stats.json` worker, all 14 bridge methods wired (`ping`, `resolve_project`, `judge_text`, `sessions_list`, `session_start`, `session_snapshot`, `session_finish`, `build`, `rules_list`, `rules_decide`, `checks_list`, `checks_decide`, `save_note`, `promote`). |
| `harness.py` | `ghostless-core::harness` | not started | Embedded skill install/update/doctor/reset/uninstall (M3). |
| `launch.py` | `crates/cli/src/launch.rs` | not started | Editor binary discovery/launch (superseded by dual-mode binary in Step 2). |
| `updatecheck.py` | `ghostless-core::updatecheck` | not started | Daily release check and Linux minisign self-update (M3). |

## Golden harness counts

- **Total committed cases (`fixtures/golden/*.json`):** 89
- **Ported and passing byte-for-byte (`crates/cli/tests/ported.txt`):** 84 (all M1 + M2 + bridge/session/learn/promote/rules/checks + eval/grade cases)
- **Skipped (explicitly tracked):** 5 (`help`, `error_unknown_command`, `error_missing_judge_arg`, `error_save_missing_flag`, `bridge_malformed_json` — all documented under Known parity gaps)

## Decisions

| Decision | Choice | Reason |
| --- | --- | --- |
| Seeded `eval` splits | Port MT19937 (`random.Random(seed).sample`) | Keeps seeded holdout eval splits identical to the frozen Python oracle. |
| Transition coexistence | Keep `lib/ghostless/` + `editor/` in tree until cutover | Frozen Python oracle drives golden tests and Rune editor remains usable until 1c/2c. |
| Stage 2 UI SDK adapter | Plain TypeScript (`@ui-sdk/core` / `@ui-sdk/web`) | Zero framework runtime overhead inside WKWebView and WebKitGTK. |
| CLI exit codes & bridge | Keep `0`/`1`/`2` exit codes and NDJSON framing byte-identical | Preserves existing skills, callers, and unmodified Rune editor bridge compatibility. |
| Rust toolchain pin | Pin `1.99.1` in root `rust-toolchain.toml` | Matches existing `editor/` CI so editor workflows are undisturbed during Stage 1. |
| Core boundary enforcement | Workspace split + `crates/cli/tests/boundary.rs` | Enforces zero `tauri*`/`clap*` dependencies in `ghostless-core` automatically. |
| Python JSON & Unicode parity | Custom `PythonJsonFormatter`, `StrictFloatSerializer`, `PyNumber`, `icu_casemap`, `fancy-regex`, `difflib::SequenceMatcher` | Matches CPython `int` vs `float` (`0` vs `0.0`), float formatting (`1e+20`, `-0.0`), `allow_nan=False`, half-to-even rounding, Unicode `\w`/casefold, and token alignment ties verbatim. |
| Golden skip tracking | Explicit `crates/cli/tests/ported.txt` allowlist + deterministic `sample_stale` fixture setup | Prevents silent skips and mtime-granularity flakes; runner prints `golden: N passed, M skipped` and fails on stale names. |
| Oracle `argparse` normalisation | Normalise choice-list quoting `(choose from ...)` to unquoted form, collapse subparser `{choices}\n ...` usage ellipsis to `{choices} ...`, and pin `COLUMNS=80` / `NO_COLOR=1` in `scripts/golden/capture.py` | Keeps committed goldens deterministic across Python 3.11, 3.12, and 3.13 patch releases (`gh-120378`, `gh-125355`, `gh-75949`) and terminal environments; Rust targets the normalised modern form. |

## Known parity gaps

1. **`--help` output (`help` golden):** `clap` formats help text differently from Python `argparse` (`Usage:` vs `usage:`, flag alignment, subcommand table). Excluded from byte-identical golden diff; exit code `0` and CLI help presence are verified in `crates/cli/tests/boundary.rs`.
2. **CLI usage error wording (`error_unknown_command`, `error_missing_judge_arg`, `error_save_missing_flag`):** `clap` error phrasing differs from `argparse` stderr strings. Exit code `2` and non-empty stderr are verified in `crates/cli/tests/boundary.rs`.
3. **Malformed JSON syntax error string (`bridge_malformed_json`):** `serde_json` parse error wording differs from Python `json.JSONDecodeError`, while the NDJSON error envelope (`{"id":null,"ok":false,"error":"..."}`) and all protocol-level error strings (`bridge_protocol_errors`) match byte-for-byte.
4. **Remaining unported modules (3 full + 1 partial):** `harness` (maintenance commands `install-skills`/`setup`/`update`/`doctor`/`agents`/`routing`/`reset`/`uninstall`), `updatecheck`, and `launch` / GUI-entry commands (`edit`, `sessions --open`) remain for 1c / Step 2.
5. **Windows goldens:** goldens are not checked on Windows (dropped from the product per [docs/TAURI_PLAN.md](TAURI_PLAN.md)).

## Next milestone (1c)

- **1c (Rust CLI cutover):** Run unmodified Rune editor `tests/smoke_editor.py` against the Rust `ghostless bridge`, port `harness` + `updatecheck` with embedded skills, and switch launchers from Python to the Rust binary.
