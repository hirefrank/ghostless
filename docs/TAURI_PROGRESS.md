# Tauri Migration — Progress Tracker

Living tracker for [docs/TAURI_PLAN.md](TAURI_PLAN.md) across Stage 1 (Rust core + CLI parity) and Stage 2 (Tauri v2 dual-mode shell, UI SDK + CodeMirror 6 frontend, signing/updater, and Rune retirement).

> Note: `editor/` (the Rune desktop editor) is not part of the npm package and requires a Git checkout; both `editor/` and `lib/ghostless/` (the frozen Python oracle) remain untouched in tree during transition, and `editor/` is excluded from the root Cargo workspace.

## Milestone status

| Phase | Scope | Status | Summary |
| --- | --- | --- | --- |
| **1a** | Golden harness | done | 122 golden cases (`fixtures/golden/*.json`) captured from frozen Python oracle across Python 3.11–3.13. |
| **1b** | `ghostless-core` + `crates/cli` | done | All 22 functional Python modules (24 files) ported with compile-time no-`tauri`/no-`clap` core boundary, 122/122 goldens byte-identical, 28/28 live Rune bridge frames byte-identical. |
| **1c** | Native-first CLI launchers & npm thin wrapper | done (except full Rune GUI smoke) | `bin/ghostless{,.cjs}` prefer native Rust binary with Python fallback; `scripts/stage_native.sh` + `.github/workflows/native.yml` build & smoke `linux-x64`, `darwin-arm64`, `darwin-x64`. |
| **2a, part 1** | Dual-mode dispatch + `src-tauri/` shell + CI | done | Pure unit-tested `ghostless_cmd::dispatch` (Plan §7), thin `src-tauri/` (`ghostless-app`, binary `ghostless`, pinned `tauri = "=2.13.0"` / `tauri-build = "=2.8.0"`), Linux Wayland DMA-BUF guard, strict CSP, `capabilities/default.json`, placeholder RGBA icons, `.github/workflows/app.yml` (Ubuntu + macOS build & display-free CLI smoke). |
| **2a, part 2** | Frontend scaffold (`app/`) | done | Vite 8 + strict TypeScript 7 in `app/` (pnpm, exact pins, committed `pnpm-lock.yaml`): `@ui-sdk/core` + `@ui-sdk/web` (`0.1.0-beta.24`) isolated behind `app/src/ui/` wrappers (enforced by unit test), CodeMirror 6 Markdown editor, app frame (collapsible sidebar, tab strip, toolbar, editor pane, status bar), CSS tokens after `@layer ui-sdk;`, typed `app/src/ipc.ts`, Vitest unit tests, and frontend steps in `.github/workflows/app.yml`. |
| **2b, part 1** | Headless IPC handlers + sidebar tree + tabs/open/save | done | New headless `crates/studio` (`ghostless-studio`, zero `tauri`/`clap` deps enforced by `boundary.rs`) implementing `ping`, `resolve_project`, `scan_workspace` (mirroring `editor/src/workspace_tree.rs` semantics), `open_file`, `save_file` (atomic write + SHA-256 conflict check + `is_protected_voice_path` / `is_contained_in` guards), and `sessions_list` calling `ghostless-core` directly; registered as thin `#[tauri::command]` handlers in `src-tauri/src/main.rs`; `app/` wires sidebar `Tree` + `ScrollArea`, `Tabs` + `TabManager` (`(voiceProject, sessionId)` and single writable `mirrorPath` ownership invariants), and open/save/conflict handling through `app/src/ipc.ts`, covered by Rust temp-dir and mocked-`invoke` Vitest suites. |
| **2b, part 2+** | Remaining IPC commands, watcher/autosave/conflicts, single-instance, CSP & packaging | next | Wire remaining `ghostless-core` commands (`judge_text`, `session_start`/`snapshot`/`finish`, `build`, `rules_*`, `checks_*`, `save_note`, `promote`), file watcher + autosave/recovery, `tauri-plugin-single-instance`, live WKWebView/WebKitGTK CSP verification, macOS `tauri-plugin-updater` (`requireSignedVersion: true`) + `notarytool` placeholders, and Linux tarball + `ghostless update` (`minisign-verify` + shared `latest.json`). |
| **2c** | Retire Rune & Python | pending | Remove `editor/` and `lib/ghostless/`, update docs/workflows, switch `install-skills` to always-copy embedded skills. |

## Stage 1 module port status (22 functional modules)

| Python module (`lib/ghostless/`) | Rust target | Status | Notes |
| --- | --- | --- | --- |
| `io.py` | `ghostless-core::io` | ported + parity-verified | Atomic writes, `PythonJsonFormatter`, `StrictFloatSerializer`, `round_half_to_even`, `py_repr_str`, UTC ISO/date, `text_preview`, `sha256_text`, `File::lock`. |
| `paths.py` | `ghostless-core::paths` | ported + parity-verified | `suite_root`, `data_home`, `version`, `load_home_config`, `set_default_project`, `find_project_with_source` precedence. |
| `text.py` | `ghostless-core::text` | ported + parity-verified | Non-prose stripping, frontmatter, Unicode `[\p{L}\p{Nl}\p{No}]` words, `icu_casemap` casefold, contractions, em dashes, sentence splitting, `measure`. |
| `tells.py` | `ghostless-core::tells` | ported + parity-verified | 62-entry `AI_TELLS`, longest-span-first `split_catalog` / `ban_hits`, `structural_tells`, Unicode-scalar excerpts. |
| `schema.py` | `ghostless-core::schema` | ported + parity-verified | Constants, core enums, `PyNumber`, full stats/judge/project/learn/rules/checks/session/bridge/eval/grade schemas with Python insertion-ordered `EvalReport` serialization. |
| `stats.py` | `ghostless-core::stats` | ported + parity-verified | Pools, weights, 25% `edited` cap, weighted medians, signature phrases, `apply_overrides`, `corpus_confidence`. |
| `project.py` | `ghostless-core::project` | ported + parity-verified | Manifest validation, overrides/placeholder validation, discovery, provenance, `init`/`migrate`/`save_note`, `Command::new("git")`, path containment. |
| `build.py` | `ghostless-core::build` | ported + parity-verified | `build_voice`, `stale_inputs` (mtime + deleted input detection). |
| `guide.py` | `ghostless-core::guide` | ported + parity-verified | `render_guide`, `render_paste`, exact `_num`/`_pct`/`json_compact` formatting. |
| `export.py` | `ghostless-core::export` | ported + parity-verified | `gold_excerpts`, `write_export` (`--excerpts`, `--out`). |
| `learn.py` | `ghostless-core::learn` (+ `difflib`) | ported + parity-verified | `SequenceMatcher` (`autojunk=False`/`True`), moved-span matching, structural diffs, edit receipts, `learn_edit`, `promote_final`, `refresh_edit_summary`, `render_edits_markdown`. |
| `rules.py` | `ghostless-core::rules` | ported + parity-verified | Rule mining, snippets/counterexamples, `rejected > retired > confirmed` decisions, `rules_summary`. |
| `checks.py` | `ghostless-core::checks` | ported + parity-verified | Check extraction, witness validation, `passes_check`, `confirm`/`reject`/`add`, `checks_summary`, `draft_skill_paths`, `grade_confirmed`. |
| `sessions.py` | `ghostless-core::sessions` | ported + parity-verified | `start_session`, `list_sessions`, `snapshot_session`, idempotent `finish_session` with `beforeSha256` verification and `receipt.json` authority. |
| `judge.py` | `ghostless-core::judge` | ported + parity-verified | Mechanical scoring, confidence levels, overrides, confirmed cut rules, placeholder detection, `format_report`. |
| `eval.py` | `ghostless-core::eval` (+ `mt19937`) | ported + parity-verified | Exact CPython MT19937, seeded holdout splits, leave-one-out CV, `holdouts/`, Pearson/Spearman correlations, `format_eval`. |
| `cli.py` | `crates/cli/src/{lib,argparse,dispatch}.rs` | ported + parity-verified + dual-mode dispatch | Full `clap` subcommand tree, `0`/`1`/`2` exit-code contract, Python `argparse`-compatible usage/help/errors, npm-gated daily update check, plus Stage 2a pure `ghostless_cmd::dispatch` for dual-mode GUI/CLI routing. |
| `format.py` | `crates/cli/src/format.rs` | ported + parity-verified | Human-readable CLI formatters (`format_build`, `format_rules`, `format_checks`, `print_started`, `print_saved_checks`). |
| `bridge.py` | `crates/cli/src/bridge.rs` | ported + parity-verified | Strict NDJSON framing, CPython `JSONDecodeError`-compatible diagnostics, mtime-cached `voice-stats.json` worker, all 14 bridge methods. |
| `harness.py` | `crates/cli/src/harness.rs` | ported + parity-verified | Maintenance commands (`install-skills`, `setup`, `update`, `doctor`, `agents`, `routing`, `reset`, `uninstall`) for macOS + Linux with embedded `skills/*/SKILL.md` fallback and injectable `CommandRunner`. |
| `launch.py` | `crates/cli/src/launch.rs` | ported + parity-verified | POSIX stable launcher helpers + external desktop editor launch for `ghostless-cmd` during Stage 1/transition (superseded by in-process GUI in `ghostless-app`). |
| `updatecheck.py` | `ghostless-core::updatecheck` | ported + parity-verified | Existing npm-gated daily release check with injectable HTTP transport; Linux minisign self-update follows in Step 2b. |

## Golden harness counts

- **Total committed cases (`fixtures/golden/*.json`):** 122
- **Ported and passing byte-for-byte (`crates/cli/tests/ported.txt`):** 122 (100%)
- **Skipped (explicitly tracked):** 0

## Decisions

| Decision | Choice | Reason |
| --- | --- | --- |
| Seeded `eval` splits | Port MT19937 (`random.Random(seed).sample`) | Keeps seeded holdout eval splits identical to the frozen Python oracle. |
| Transition coexistence | Keep `lib/ghostless/` + `editor/` in tree until cutover | Frozen Python oracle drives golden tests and Rune editor remains usable until 2c. |
| Stage 2 UI SDK adapter | Plain TypeScript (`@ui-sdk/core` / `@ui-sdk/web`) | Zero framework runtime overhead inside WKWebView and WebKitGTK. |
| CLI exit codes & bridge | Keep `0`/`1`/`2` exit codes and NDJSON framing byte-identical | Preserves existing skills, callers, and unmodified Rune editor bridge compatibility. |
| Rust toolchain pin | Pin `1.99.1` in root `rust-toolchain.toml` | Matches existing `editor/` CI so editor workflows are undisturbed during transition. |
| Core boundary enforcement | Workspace split + `crates/cli/tests/boundary.rs` | Enforces zero `tauri*`/`clap*` dependencies in `ghostless-core` automatically. |
| Python JSON & Unicode parity | Custom `PythonJsonFormatter`, `StrictFloatSerializer`, `PyNumber`, `icu_casemap`, `fancy-regex`, `difflib::SequenceMatcher` | Matches CPython `int` vs `float`, float formatting, `allow_nan=False`, half-to-even rounding, Unicode `\w`/casefold, and token alignment ties verbatim. |
| Dual-mode dispatch isolation (2a part 1) | Pure `ghostless_cmd::dispatch(args) -> Result<Mode, DispatchError>` in `crates/cli/src/dispatch.rs` reusing `Command` | Keeps all dispatch/exclusivity logic unit-testable headlessly without WebKitGTK while leaving `ghostless_cmd::run` 100% golden-parity-identical for Stage 1 CLI tests. |
| Exact Tauri v2 version pins (2a part 1) | Pin `tauri = "=2.13.0"` and `tauri-build = "=2.8.0"` in `src-tauri/Cargo.toml` + `default-members = ["crates/core", "crates/cli"]` | Prevents unexpected minor/v3-alpha drift while keeping headless `cargo` runs on Linux hosts without WebKitGTK headers fast and clean. |
| Placeholder `frontendDist` in CI (2a part 1) | Generate `app/dist/index.html` in `.github/workflows/app.yml` only when absent instead of committing a stub `app/` | Avoids fighting `.gitignore`'s `dist/` entry or creating a fake `app/` package before Stage 2a part 2 initializes the real pnpm frontend. |
| Headless vs GUI CI split (2a part 1) | Keep `.github/workflows/rust.yml` headless (`--exclude ghostless-app`) and add `.github/workflows/app.yml` for full Ubuntu + macOS `ghostless-app` builds and display-free CLI smoke | Keeps fast headless golden/parity CI independent of WebKitGTK packages while verifying the dual-mode Tauri binary on both target OSes. |
| Linux Wayland guard (2a part 1) | Set `WEBKIT_DISABLE_DMABUF_RENDERER=1` on Linux GUI startup only when unset (`should_set_linux_dmabuf_guard`) | Prevents blank WebKitGTK views on Wayland/Hyprland while honoring explicit user overrides and never touching env in CLI mode. |
| Exact frontend pins & pnpm lockfile (2a part 2) | Pin `@ui-sdk/{core,web}@0.1.0-beta.24`, `@codemirror/{state,view,lang-markdown,commands,search}`, `@tauri-apps/api@2.13.0`, `vite@8.4.2`, `typescript@7.0.2`, `vitest@5.1.2`, `jsdom@31.0.1` with zero `^`/`~` in `app/package.json` + `app/pnpm-lock.yaml` | Keeps the frontend independent of the root CLI `package.json`, matches `tauri = "=2.13.0"`, and insulates the app from UI SDK beta churn. |
| UI SDK wrapper boundary (2a part 2) | Isolate every `@ui-sdk/*` import inside `app/src/ui/` and enforce it in `ui-wrappers.test.ts` | Satisfies Plan 2a's wrapper exit criterion automatically via tests (`AGENTS.md` Determinism Hierarchy). |
| Constructed stylesheets + cascade order (2a part 2) | Add `<meta property="csp-nonce" />` in `app/index.html` and declare `@layer ui-sdk;` before unlayered Ghostless CSS tokens in `app/src/styles/tokens.css` | Allows `@ui-sdk/web` to adopt constructed stylesheets under strict CSP while letting Ghostless tokens override UI SDK layer rules cleanly. |
| Injectable typed IPC client (2a part 2) | Mirror core + workspace commands and `get_launch_options` in `app/src/ipc.ts` via `createIpcClient(invoker = invoke)` | Lets Vitest verify command names, payloads, and structured error handling headlessly without a Tauri runtime. |
| Headless `crates/studio` crate (2b part 1) | Place workspace scanning, path-protection/containment, conflict-checked file I/O, and core IPC handlers in `crates/studio` (`ghostless-studio`) with zero `tauri`/`clap` deps (checked by `boundary.rs`) | Keeps all desktop backend logic unit-testable headlessly on Linux hosts without WebKitGTK headers while `src-tauri/` stays a thin registration shell. |
| Structured `StudioError` IPC enum (2b part 1) | Serialize typed `{ code, message, ... }` errors (including `conflict` with `expectedSha256`/`actualSha256`, `protectedPath`, `outsideWorkspace`) across Tauri IPC | Lets the frontend branch deterministically on save conflicts and protected voice files without fragile string matching. |
| Pure `TabManager` ownership model (2b part 1) | Centralize tab ownership (`(voiceProject, sessionId)` uniqueness, single writable `mirrorPath` with session-local fallback, read-only edit guards, fail-safe dirty preservation) in `app/src/tabs-state.ts` with `verifyTabInvariants` | Enforces `AGENTS.md` and `editor/AGENTS.md` invariants in state rather than UI buttons and makes every edge case directly unit-testable. |

## Known gaps

1. **No local WebKitGTK/GTK headers on this Linux dev container:** `cargo build -p ghostless-app` cannot link locally here; full `ghostless-app` compilation, `clippy`, frontend build, and display-free CLI-mode smoke (`--version`, `--help`, invalid launch-flag+subcommand exit `2`, `build` + `judge` on `fixtures/sample-voice`) run in `.github/workflows/app.yml` on `ubuntu-latest` and `macos-latest`.
2. **Rune editor GUI smoke on this dev host:** `editor/` cannot link locally because `libxkbcommon-dev` is absent; headless bridge/workspace checks pass via `scripts/smoke_editor_rust.py --headless-check` and `crates/cli/tests/editor_bridge_parity.rs`.
3. **Remaining core IPC commands, file watcher, autosave/recovery, and single-instance (Stage 2b part 2+):** `src-tauri/` now registers `get_launch_options`, `ping`, `resolve_project`, `scan_workspace`, `open_file`, `save_file`, and `sessions_list`, while `judge_text`, `session_start`/`snapshot`/`finish`, `build`, `rules_*`, `checks_*`, `save_note`, `promote`, `notify` watching, autosave/recovery, and `tauri-plugin-single-instance` remain to be wired.
4. **Live WebView CSP check pending (Stage 2b part 2+):** `@ui-sdk/web` uses `<meta property="csp-nonce" />` for constructed stylesheets, but CodeMirror 6 (`style-mod`) and `@layer ui-sdk` still need live verification under `src-tauri/tauri.conf.json`'s strict `style-src 'self'` CSP on both WKWebView and WebKitGTK (adjusting CSP or nonce wiring if `style-mod` requires it).
5. **Placeholder icons & no macOS `.icns` yet:** `src-tauri/icons/*.png` are minimal valid 8-bit RGBA placeholders sufficient for `tauri-codegen` on Linux and macOS; production icon artwork and `.icns` bundling follow in Stage 2b packaging.
6. **Updater, signing, and packaging (Stage 2b packaging):** `bundle.active` is `false` and updater config is intentionally omitted until Stage 2b packaging (`tauri-plugin-updater` on macOS, `minisign-verify` Linux tarball `ghostless update`).

## Next milestone (Stage 2b, part 2)

- [ ] **Remaining in-process voice IPC handlers:** Wire `judge_text` (with mtime-cached stats in `tauri::State`), `session_start`, `session_snapshot`, `session_finish`, `build`, `rules_list`/`rules_decide`, `checks_list`/`checks_decide`, `save_note`, and `promote` through `ghostless-studio` and thin `src-tauri/` commands.
- [ ] **Watcher, autosave/recovery & single-instance:** Add `notify` workspace/project watcher, autosave timers + crash recovery, external conflict banner (**Keep Mine** / **Reload from Disk** / **Compare**), and `tauri-plugin-single-instance` on the GUI path.
- [ ] **Verify strict CSP on live WebViews:** Confirm UI SDK constructed stylesheets (`@layer ui-sdk`) and CodeMirror 6 (`style-mod`) run cleanly under `src-tauri/tauri.conf.json`'s strict CSP on both WKWebView and WebKitGTK.
