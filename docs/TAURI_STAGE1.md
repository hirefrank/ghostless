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
| `cli.py` | `crates/cli/src/{lib,argparse}.rs` | ported + parity-verified | Full `clap` subcommand tree + exit-code contract (`0`/`1`/`2`) + Python `argparse`-compatible usage/help/error rendering + npm-gated daily update check hook; all 20 voice commands (`--version`/`-V`, `locate`, `use`, `which`, `bridge`, `init`, `migrate`, `build`, `judge`, `export`, `save`, `learn`, `promote`, `rules`, `checks`, `eval`, `start`, `edit`, `snapshot`, `finish`, `sessions` incl. `--open`) and all 8 maintenance commands (`install-skills`, `setup`, `update`, `doctor`, `agents`, `routing`, `reset`, `uninstall`) wired. |
| `format.py` | `crates/cli/src/format.rs` | ported + parity-verified | Human-readable CLI formatters (`format_build`, `format_rules`, `format_checks`, `print_started`, `print_saved_checks`). |
| `bridge.py` | `crates/cli/src/bridge.rs` | ported + parity-verified | Strict NDJSON framing, CPython `json.JSONDecodeError`-compatible malformed-JSON diagnostics, mtime-cached `voice-stats.json` worker, all 14 bridge methods wired (`ping`, `resolve_project`, `judge_text`, `sessions_list`, `session_start`, `session_snapshot`, `session_finish`, `build`, `rules_list`, `rules_decide`, `checks_list`, `checks_decide`, `save_note`, `promote`). |
| `harness.py` | `crates/cli/src/harness.rs` | ported + parity-verified | Maintenance commands (`install-skills`, `setup`, `update`, `doctor`, `agents`, `routing`, `reset`, `uninstall`) for macOS + Linux, symlink/copy skill ownership (`installed.json`, `suite-root`, `.ghostless-installed`), embedded `skills/*/SKILL.md` (`include_str!`) fallback for standalone binaries without a suite root, non-TTY `--yes` enforcement on `reset`/`uninstall` (exit `2`) with TTY confirmation (`y`/`yes`, exit `1` on abort), checkout & npm update paths behind an injectable `CommandRunner` trait, and `argparse`-compatible maintenance subcommand help/error rendering. |
| `launch.py` | `crates/cli/src/launch.rs` | ported + parity-verified | POSIX stable launcher helpers + desktop editor discovery (`GHOSTLESS_EDITOR`, checkout `editor/target/release/ghostless-editor`, `PATH`) and launch for `edit` and `sessions --open` (macOS + Linux only; Windows branches dropped per plan; superseded by dual-mode binary in Step 2). |
| `updatecheck.py` | `ghostless-core::updatecheck` | ported + parity-verified | Existing npm-gated once-a-day release check (`parse_version`, `version_gt`, `plan`, env/home/manifest opt-outs, 24h `last-update-check` cooldown, `curl` HTTPS GET with stubbable transport for offline unit tests); Linux minisign self-update follows in Step 2b. |

## Golden harness counts

- **Total committed cases (`fixtures/golden/*.json`):** 122
- **Ported and passing byte-for-byte (`crates/cli/tests/ported.txt`):** 122 (100% — all M1 + M2 + bridge/session/learn/promote/rules/checks + eval/grade + argparse help/usage-error + bridge malformed-JSON + `edit` / `sessions --open` stub-editor launch + update-notice-suppressed + all 18 `harness` maintenance cases)
- **Skipped (explicitly tracked):** 0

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
| Oracle `argparse` normalisation | Normalise choice-list quoting `(choose from ...)` to unquoted form, collapse subparser `{choices}\n ...` usage ellipsis to `{choices} ...`, deduplicate aliased option metavars (`--agent, --agents AGENT`), and pin `COLUMNS=80` / `NO_COLOR=1` in `scripts/golden/capture.py` | Keeps committed goldens deterministic across Python 3.11, 3.12, and 3.13 patch releases (`gh-120378`, `gh-125355`, `gh-75949`, `gh-53520`) and terminal environments; Rust targets the normalised modern form. |
| CLI help/error & JSON error parity | Render `argparse`-compatible usage/help/errors directly from the `clap::Command` tree (`crates/cli/src/argparse.rs`) and diagnose `serde_json` parse errors with a CPython `JSONDecodeError`-compatible scanner (`crates/cli/src/bridge.rs`) | Closes the last 5 golden gaps without weakening the golden comparator or adding external crate dependencies. |
| `launch` platform scope & `updatecheck` HTTP transport | Port POSIX-only `launch` (dropping Windows `.cmd`/`.exe`/CreateProcess branches per [docs/TAURI_PLAN.md](TAURI_PLAN.md)) and use `Command::new("curl")` behind an injectable `HttpResponse` transport in `ghostless-core::updatecheck` | Matches existing npm-gated daily check and macOS/Linux editor launch byte-for-byte with zero new Cargo dependencies and fully offline unit/golden tests. |
| `harness` placement, `DEVNULL` stdin & `CommandRunner` | Port `harness` in `crates/cli/src/harness.rs` (CLI-only with `clap` option parsing, keeping `ghostless-core` free of `clap`), set `stdin=subprocess.DEVNULL` when `stdin` is `None` in `scripts/golden/capture.py`, exclude `multiple` derive `ArgGroup`s in `crates/cli/src/argparse.rs`, and abstract `npm`/`git` execution behind `CommandRunner` | Preserves `ghostless-core` boundary invariants, keeps non-TTY `reset`/`uninstall` golden capture deterministic under PTYs, renders maintenance subcommand usage/errors identically to Python `argparse`, and unit-tests npm/git/HTTP update paths completely offline. |
| 1c-prep embedded skills & Rune bridge parity | Embed `skills/*/SKILL.md` via `include_str!` as standalone fallback in `crates/cli/src/harness.rs` (keeping checkout/npm symlink parity intact until cutover), add `scripts/smoke_editor_rust.py` wrapper (leaving `tests/smoke_editor.py` untouched), add live 28-frame Python-vs-Rust `crates/cli/tests/editor_bridge_parity.rs` covering all `editor/src/bridge.rs` ops, and run `capture.py --check` + headless smoke in `.github/workflows/rust.yml` | Verifies standalone binary skill installs byte-for-byte and exact Rune editor NDJSON bridge parity without touching frozen `lib/ghostless/`, `editor/`, or `bin/` launchers before cutover. |

## Known parity gaps

1. **All 22 functional Python modules are ported and parity-verified on macOS/Linux** (122/122 golden cases passing byte-for-byte + 28/28 live editor NDJSON bridge exchanges matching Python byte-for-byte).
2. **Rune editor GUI smoke on this dev host:** `editor/` cannot link on this Linux container because `libxkbcommon-dev` is absent (`rust-lld: error: unable to find library -lxkbcommon`). The headless CLI, workspace, and bridge portions of `tests/smoke_editor.py` pass via `python3 scripts/smoke_editor_rust.py --headless-check`, and `crates/cli/tests/editor_bridge_parity.rs` verifies all 11 `editor/src/bridge.rs::BridgeOp` variants plus CLI-only methods and one-shot `session_finish` against Python byte-for-byte. Full Rune GUI rendering smoke against `target/debug/ghostless` remains for a host/CI runner with `libxkbcommon-dev` + `mesa-vulkan-drivers` + `xvfb` (or macOS).
3. **Windows goldens:** goldens are not checked on Windows (dropped from the product per [docs/TAURI_PLAN.md](TAURI_PLAN.md)).
4. **Stage 2 / Step 2b deferred features:** dual-mode GUI dispatch (bare `ghostless`, `--folder`/`--draft`/`--session`/`--link-draft`), switching `install-skills` to always-copy embedded skills even inside a checkout, and Linux tarball `minisign-verify` self-update are intentionally deferred to 1c/Step 2 so Stage 1 remains byte-identical to the frozen Python oracle.

## Next milestone (1c checklist)

1c-prep is complete (launchers untouched). Remaining items for **1c (Rust CLI cutover)**:

- [ ] **Full Rune editor GUI smoke against Rust CLI:** Build `editor/target/release/ghostless-editor` on a Linux runner with `libxkbcommon-dev` + `mesa-vulkan-drivers` + `xvfb` (or macOS) and run `python3 scripts/smoke_editor_rust.py` end-to-end against the Rust binary.
- [ ] **Switch `bin/` launchers:** Update `bin/ghostless` (and `bin/ghostless.cjs` if keeping an npm wrapper) to dispatch to the Rust `ghostless` binary instead of `python -m ghostless`, removing the runtime Python 3.11+ requirement.
- [ ] **npm / PyPI packaging cutover (Plan §9, Decisions #4 & #7):** Decide whether to retire npm or ship a thin native-binary wrapper in `package.json`, retire `pyproject.toml` wheel distribution, and publish/wire prebuilt macOS + Linux binaries.
- [ ] **Standalone skill & `doctor` defaults:** Once `lib/` and `suite-root` retire, switch `install-skills` to always copy embedded `SKILL.md` bytes (no symlinks into versioned paths) and extend `doctor` to report binary path and install method.
- [ ] **Update test & CI workflows for cutover:** Switch `tests/smoke_editor.py`, `tests/smoke_package.py`, `tests/run.{sh,cjs}`, and `.github/workflows/{test,editor,package}.yml` to test the Rust CLI binary as the primary CLI, then retire `lib/ghostless/` per Decision #7.
