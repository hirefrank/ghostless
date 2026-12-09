# Tauri Migration — Stage 1 Progress Tracker

Living tracker for Step 1 (`lib/ghostless/` -> `ghostless-core` + `crates/cli`) of [docs/TAURI_PLAN.md](TAURI_PLAN.md).

> Note: `editor/` (the Rune desktop editor) is not part of the npm package and requires a Git checkout; it stays untouched in tree and excluded from the root Cargo workspace during Stage 1.

## Module port status (22 functional modules)

| Python module (`lib/ghostless/`) | Rust target | Status | Notes |
| --- | --- | --- | --- |
| `io.py` | `ghostless-core::io` | ported + parity-verified | Atomic writes, `PythonJsonFormatter`, `StrictFloatSerializer`, `round_half_to_even`, UTC ISO/date, `text_preview`, `sha256_text`, `File::lock`. |
| `paths.py` | `ghostless-core::paths` | ported + parity-verified | `suite_root`, `data_home`, `version`, `load_home_config`, `set_default_project`, `find_project_with_source` precedence. |
| `text.py` | `ghostless-core::text` | ported + parity-verified | Non-prose stripping, frontmatter, Unicode `[\p{L}\p{Nl}\p{No}]` words, `icu_casemap` casefold, contractions, em dashes, sentence splitting, `measure`. |
| `tells.py` | `ghostless-core::tells` | ported + parity-verified | 62-entry `AI_TELLS`, longest-span-first `split_catalog` / `ban_hits`, `structural_tells`, Unicode-scalar excerpts. |
| `schema.py` | `ghostless-core::schema` | partial | Constants, core enums, tell/bridge/project-resolve structs ported; full stats/judge/eval/session schemas deferred to M2/M3. |
| `stats.py` | `ghostless-core::stats` | not started | Pools, weights, 25% `edited` cap, weighted medians, signature phrases. |
| `project.py` | `ghostless-core::project` | not started | Manifest validation, discovery, provenance, `init`/`migrate`/`save`. |
| `build.py` | `ghostless-core::build` | not started | `build_voice`, `stale_inputs`. |
| `guide.py` | `ghostless-core::guide` | not started | `render_guide`, `render_paste`. |
| `export.py` | `ghostless-core::export` | not started | `write_export`. |
| `learn.py` | `ghostless-core::learn` | not started | `SequenceMatcher(autojunk=False)`, edit receipts, `learn_edit`, `promote_final`. |
| `rules.py` | `ghostless-core::rules` | not started | Rule mining and `rejected > retired > confirmed` decisions. |
| `checks.py` | `ghostless-core::checks` | not started | Check extraction, grading, and `checks.json` decisions. |
| `sessions.py` | `ghostless-core::sessions` | not started | Session lifecycle, `beforeSha256`, idempotent `finish`. |
| `judge.py` | `ghostless-core::judge` | not started | Mechanical scoring, confidence levels, placeholder detection. |
| `eval.py` | `ghostless-core::eval` | not started | Leave-one-out CV, MT19937 seeded holdout splits, correlations. |
| `cli.py` | `crates/cli/src/lib.rs` | partial | Full `clap` subcommand tree + exit-code contract (`0`/`1`/`2`); `--version`/`-V`, `locate`, `use`, `which`, `bridge` wired. |
| `format.py` | `crates/cli/src/format.rs` | not started | Human-readable CLI formatters. |
| `bridge.py` | `crates/cli/src/bridge.rs` | partial | Strict NDJSON framing, `ping`, `resolve_project`, protocol errors wired; 12 remaining methods deferred to M2/M3. |
| `harness.py` | `ghostless-core::harness` | not started | Embedded skill install/update/doctor/reset/uninstall. |
| `launch.py` | `crates/cli/src/launch.rs` | not started | Editor binary discovery/launch (superseded by dual-mode binary in Step 2). |
| `updatecheck.py` | `ghostless-core::updatecheck` | not started | Daily release check and Linux minisign self-update. |

## Golden harness counts

- **Total committed cases (`fixtures/golden/*.json`):** 44
- **Ported and passing byte-for-byte (`crates/cli/tests/ported.txt`):** 12 (`version`, `version_short`, `locate_cwd`, `locate_env`, `locate_no_project`, `use_project`, `use_not_a_project`, `which_with_project`, `which_no_project`, `bridge_ping`, `bridge_resolve_project`, `bridge_protocol_errors`)
- **Skipped (explicitly tracked):** 32 (27 unported command/bridge cases + 5 parser/syntax-message cases documented under Known parity gaps)

## Decisions

| Decision | Choice | Reason |
| --- | --- | --- |
| Seeded `eval` splits | Port MT19937 (`random.Random(seed).sample`) | Keeps seeded holdout eval splits identical to the frozen Python oracle. |
| Transition coexistence | Keep `lib/ghostless/` + `editor/` in tree until cutover | Frozen Python oracle drives golden tests and Rune editor remains usable until 1c/2c. |
| Stage 2 UI SDK adapter | Plain TypeScript (`@ui-sdk/core` / `@ui-sdk/web`) | Zero framework runtime overhead inside WKWebView and WebKitGTK. |
| CLI exit codes & bridge | Keep `0`/`1`/`2` exit codes and NDJSON framing byte-identical | Preserves existing skills, callers, and unmodified Rune editor bridge compatibility. |
| Rust toolchain pin | Pin `1.99.1` in root `rust-toolchain.toml` | Matches existing `editor/` CI so editor workflows are undisturbed during Stage 1. |
| Core boundary enforcement | Workspace split + `crates/cli/tests/boundary.rs` | Enforces zero `tauri*`/`clap*` dependencies in `ghostless-core` automatically. |
| Python JSON & Unicode parity | Custom `PythonJsonFormatter`, `StrictFloatSerializer`, `icu_casemap`, `fancy-regex` | Matches CPython float formatting (`1e+20`, `-0.0`), `allow_nan=False`, half-to-even rounding, and Unicode `\w`/casefold. |
| Golden skip tracking | Explicit `crates/cli/tests/ported.txt` allowlist | Prevents silent skips; runner prints `golden: N passed, M skipped` and fails on stale names. |

## Known parity gaps

1. **`--help` output (`help` golden):** `clap` formats help text differently from Python `argparse` (`Usage:` vs `usage:`, flag alignment, subcommand table). Excluded from byte-identical golden diff; exit code `0` and CLI help presence are verified in `crates/cli/tests/boundary.rs`.
2. **CLI usage error wording (`error_unknown_command`, `error_missing_judge_arg`, `error_save_missing_flag`):** `clap` error phrasing differs from `argparse` stderr strings. Exit code `2` and non-empty stderr are verified in `crates/cli/tests/boundary.rs`.
3. **Malformed JSON syntax error string (`bridge_malformed_json`):** `serde_json` parse error wording differs from Python `json.JSONDecodeError`, while the NDJSON error envelope (`{"id":null,"ok":false,"error":"..."}`) and all protocol-level error strings (`bridge_protocol_errors`) match byte-for-byte.
4. **Unported modules (15 full + 3 partial):** `init`, `migrate`, `build`, `judge`, `learn`, `promote`, `start`, `edit`, `finish`, `sessions`, `snapshot`, `save`, `export`, `rules`, `checks`, `eval`, maintenance commands, and 12 bridge methods remain skipped until M2/M3.

## Next milestone (M2)

- Port `stats`, `project`, `build`, `guide`, `export`, `judge`, and `format` into `ghostless-core` + `crates/cli`.
- Wire `init`, `build`, `judge`, `export`, `save`, and bridge `build` / `judge_text` / `save_note`.
- Move their golden cases (14+ cases, including all judge markdown/Unicode edge cases) into `crates/cli/tests/ported.txt` and verify byte-for-byte parity.
