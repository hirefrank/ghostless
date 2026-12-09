# Moving ghostless to Tauri v2

Planning document. No code, config, or tests change with this file. It judges the
move by total cost of ownership over time, not by the near-term build.

## 1. Summary and recommendation

Rewrite `ghostless` as one Tauri v2 binary that is both the CLI and the desktop
Writing Studio, with the voice engine in Rust, a web editor (CodeMirror 6 or
similar) replacing Rune, and signed automatic updates.

Do it in two ordered steps:

1. **Rust core + CLI.** Port `lib/ghostless/` to a Rust core crate and CLI, using
   the current Python tests and fixtures as a frozen parity oracle. This removes
   Node and Python as user prerequisites while keeping `ghostless bridge`
   byte-compatible, so the Rune editor keeps working during the transition.
2. **Tauri v2 shell + web UI.** Call the Rust core in-process, rebuild the editor
   as a web UI, add installers, signing, and the updater, then retire `editor/`.

The decisive saving is not Tauri itself. It is collapsing today's three-language
stack (Node launcher, Python engine, Rust editor) into Rust plus TypeScript, and
removing the requirement that users install Node and Python.

## 2. Current state

Facts below are from the worktree on branch `otto/tauri-plan` (commit `fd8df9a`).

| Component | Paths | Verified details |
| --- | --- | --- |
| Voice engine | `lib/ghostless/` | 24 Python files, 392,531 bytes (~383 KiB). Pure standard library at runtime (`pyproject.toml` has no runtime deps). |
| Launchers | `bin/ghostless`, `bin/ghostless.cjs` | Bash launcher finds Python 3.11+, sets `PYTHONPATH`, execs `python -m ghostless`. Node 18+ launcher `spawnSync`s `py -3`, `python`, or `python3`. |
| Tests and gates | `tests/`, `scripts/check`, `.github/workflows/test.yml` | 26 `test_*.py` modules plus `smoke_editor.py` and `smoke_package.py` (28 Python files, 441,636 bytes), plus `run.cjs`/`run.sh`. `scripts/check` runs ruff, mypy, shellcheck, a 90% overall coverage gate, and a 75% per-module floor. CI covers Python 3.11, 3.12, 3.13. |
| Contracts | `SCHEMA.md`, `fixtures/contracts/` | JSON Schema Draft 2020-12 (`contracts.schema.json`, 85 KB) for seven file formats plus bridge request/response/result subschemas. `valid.json` and `invalid.json` are Python-generated goldens. |
| Desktop editor | `editor/` | 57 Rust files, 766,557 bytes in `editor/src/` (1.1 MB directory including `Cargo.lock`). Pins Rune and `rune-kit` to git rev `fa07f485dd52d8f66db317460566ef4dc4784821`, and patches `wgpu-hal` from the same rev for Windows DX12 (`editor/Cargo.toml`). Spawns `ghostless bridge` over NDJSON (`editor/src/bridge.rs`). |
| Packaging | `package.json`, `pyproject.toml`, `.github/workflows/` | npm tarball ships `bin/`, `lib/`, `skills/`, `docs/`, and `fixtures/` (excluding `fixtures/contracts/**`), plus root docs. The editor is not in the tarball. The wheel ships the Python package and console script, with no PyPI publish workflow. |
| Release status | `docs/RELEASE.md` | `v0.1.0` is unpublished on npm and PyPI. `editor.yml` uploads per-OS binaries as workflow artifacts, not release assets. There are no installers, no code signing, and no updater. |
| Agent skills | `skills/*/SKILL.md` | Three skills (`ghostless-draft`, `ghostless-edit`, `ghostless-learn`) that shell out to `ghostless` and read `voice-guide.md` locally. |
| Network | `README.md`, `lib/ghostless/updatecheck.py` | The only call is an optional once-a-day GET of the public GitHub `releases/latest` endpoint. It sends no writing. It fires only when `GHOSTLESS_LAUNCHER` is `npm`. |

The editor launch path is `ghostless edit draft.md` or
`ghostless sessions --open <id>` (`docs/EDITOR.md`), which starts the built
`ghostless-editor` binary. The launcher finds that binary in the checkout or on
`PATH`, or through `GHOSTLESS_EDITOR` (`lib/ghostless/launch.py`). The editor in
turn finds the `ghostless` CLI, overridable with `GHOSTLESS_CLI`
(`editor/src/cli.rs`).

`ghostless bridge` has 14 methods: `ping`, `resolve_project`, `judge_text`,
`sessions_list`, `session_start`, `session_snapshot`, `session_finish`, `build`,
`rules_list`, `rules_decide`, `checks_list`, `checks_decide`, `save_note`,
`promote` (`SCHEMA.md`, `lib/ghostless/bridge.py`).

## 3. Total cost of ownership

| Cost driver | Today (Node + Python + Rune) | After (Rust + Tauri v2 + web UI) |
| --- | --- | --- |
| User prerequisites | Node 18+, Python 3.11+, plus a separately built or downloaded editor binary (`docs/CROSS_PLATFORM.md`). | One signed installer. No language runtimes. |
| Install and launcher glue | npm prefix drift, the `~/.local/bin/ghostless` stable launcher, `suite-root` indirection, Windows `.cmd` wrappers, a separate checkout build for the editor. | OS bundles (DMG, NSIS/MSI, deb/rpm/AppImage) and one updater. |
| IPC and type duplication | Python `schema.py`, `contracts.schema.json`, Rust `serde` structs, and a subprocess NDJSON bridge. | One Rust domain crate shared by CLI and Tauri commands; TypeScript types generated from it. |
| Editor upkeep | Hand-built Markdown decoration, scroll-anchor math, find/hunk/revert behavior across the modules under `editor/src/ui/`, a patched `wgpu-hal`, Linux Vulkan/Xvfb CI, Rust 1.99.1. | CodeMirror 6 supplies Markdown syntax, search, diffs, and cursor behavior; OS WebViews replace the GPU stack. |
| CI matrix | Python 3.11-3.13, Node 24, shellcheck, cargo, two smoke scripts. | Rust tests, web unit/Playwright tests, and Tauri bundle smoke tests. |

**Why Tauri likely wins over time**

- Rune is niche, unreleased, pinned, and needs a patched graphics crate (Section 4).
  Every Rune upgrade is a cross-cutting change across 57 Rust files.
- A web editor is the best-documented editor stack available, and coding agents
  write it well. CodeMirror 6 provides Markdown highlighting, search, merging,
  undo, and multi-cursor behavior that the project currently hand-builds.
- Tauri ships installers, code signing hooks, and an updater. That work is
  currently absent, not merely deferred.

**Costs to budget on the Tauri path**

- The engine port must reach exact parity before cutover (Section 5).
- Two languages remain: Rust and TypeScript. JavaScript dependency churn is real,
  so keep the UI dependency set small and pin it.
- WebView variance: WKWebView on macOS, WebView2 on Windows, WebKitGTK on Linux.
  Layout, fonts, IME, and shortcuts need per-OS checks.
- Test harness shift: the Rune headless `--snap`/`--tree` runner
  (`tests/smoke_editor.py`) becomes Playwright plus Rust integration tests.
- Signing overhead: Apple notarization and Windows Authenticode are required for
  a credible desktop release, independent of the UI toolkit.

## 4. Rune project health

Checked live via the GitHub API on **2026-12-09**:

- Created `2026-10-22` (about seven weeks old), MIT licensed, default branch `dev`.
- **Zero releases and zero tags.** Installation requires a git revision.
- 10,071 stars, 478 forks, 15 contributors. Commits are concentrated in two
  authors (`Hona` 2,708; `kitlangton` 2,014), with `opencodejr[bot]` at 164 and
  `thdxr` at 108.
- Very active: pushed `2026-12-09T11:34Z`, HEAD `6a7cb4f`, with recent commits
  referencing PRs in the #4,960s.
- The pinned rev `fa07f48` is dated `2026-11-11`, about four weeks behind HEAD.
- `editor.yml` records three unmaintained-crate advisories (`RUSTSEC-2026-0370`,
  `-0371`, `-0372` for `zvariant`, `zvariant_derive`, `zbus_names`) from Rune's
  pinned AccessKit stack, and requires Rust `1.99.1`.

**Takeaway:** Rune is innovative and fast-moving, not a low-maintenance
dependency. Staying on an unreleased pin means freezing with growing OS and
security drift, or absorbing frequent breaking upgrades. That is the strongest
argument for leaving it, and it favors leaving before more editor features land
on top of Rune.

## 5. Step 1: Python engine -> Rust core + CLI

Create a Cargo workspace with `ghostless-core` (pure library, no UI deps) and
`ghostless-cli` (a thin `clap` binary). Keep the current module DAG and the
one-helper-per-job convention that `tests/test_architecture.py` enforces.

### Module inventory

| Python modules (`lib/ghostless/`) | Responsibility | Rust target |
| --- | --- | --- |
| `io`, `schema`, `paths` | Atomic temp+fsync+rename writes, SHA-256, UTC time, typed models, suite/data/project discovery (`--project` > `GHOSTLESS_PROJECT` > cwd walk > `defaultProject`), `GHOSTLESS_HOME`. | `ghostless-core::{io, schema, paths}` |
| `text`, `tells` | Non-prose Markdown stripping, word/sentence/paragraph measures, contraction and em-dash rules, AI-tell catalog, tidy-structure detectors. | `ghostless-core::{text, tells}` |
| `stats`, `project`, `build`, `guide`, `export` | Pools and weights, the 25% `edited` cap, spoken layer, medians, signature phrases, stale-input detection, `init`/`migrate`/`save`, guide and paste export. | `ghostless-core::{stats, project, build, guide, export}` |
| `learn`, `rules`, `checks`, `sessions`, `judge`, `eval` | Token alignment, edit receipts, rule/check decisions with `rejected > retired > confirmed`, session lifecycle and baseline SHA-256, scoring and confidence, CV/holdout eval. | `ghostless-core::{learn, rules, checks, sessions, judge, eval}` |
| `cli`, `format`, `bridge`, `harness`, `launch`, `updatecheck` | Subcommands and exit codes, human formatters, NDJSON bridge worker, skill install/update/doctor/reset, stable launcher and editor discovery, release check. | `ghostless-cli` + shared modules in core |

### Parity strategy

Treat the current Python tree as a **frozen oracle**. Record it at the cutover
commit and do not "fix" Python while porting.

- **Golden corpus.** Run the Python CLI against `fixtures/sample-voice/`,
  `fixtures/contracts/`, and edge fixtures (CRLF, YAML frontmatter, HTML
  comments, fenced and inline code, non-ASCII prose, stale/corrupt JSON,
  ambiguous diff ties). Capture stdout, stderr, exit code, and every written
  file for every subcommand, in human and `--json` form. Do the same for all 14
  bridge methods.
- **Exact comparison.** JSON files, `voice-guide.md`, `voice-guide.paste.md`,
  bridge framing (`{"id","ok","result|error"}`, compact separators,
  `ensure_ascii=false`, `NaN`/`Infinity` rejected), session ids, and exit codes.
  Also pin list order, including sorted `removedWords` and decision arrays.
- **Normalized comparison.** Absolute temp paths and wall-clock fields
  (`createdAt`, `finishedAt`, `generatedAt`, `savedAt`) are replaced with
  placeholders. Floats compare as text first; a documented `1e-9` tolerance is a
  fallback only where formatting cannot match.
- **Cross-runtime round trip.** A project written by Python must be read,
  judged, and finished by Rust, and the reverse, for every schema file.

### Python-specific porting risks

| Risk | Source | Mitigation |
| --- | --- | --- |
| Regex dialect | `text.py` `INLINE_CODE` uses lookbehind, lookahead, and a `\1` backreference; `SENTENCE_END`, `DECIMAL_RE`, and `tells.py` use lookaround. | Rust `regex` has neither. Replace these with small hand-written scanners, or use `fancy-regex` only where a scanner is awkward. |
| Unicode | `text.py` uses `str.casefold()`, Unicode `\w`/`\d`, and `isalpha()`; `io.py` previews by scalar count. | Use a real casefold crate (not `to_lowercase`), `\p{L}`/`\p{N}`, `char::is_alphabetic()`, and `chars().take()`. |
| Token alignment | `learn.py` `_align_tokens` uses `difflib.SequenceMatcher(..., autojunk=False)`; ties change `movedTokens` and `editRate`. | Port `SequenceMatcher(autojunk=False)` semantics exactly. A generic Myers diff will produce different opcodes on ties. |
| Numbers and JSON | Python `round()` is half-to-even; Python emits `1e+20`, `serde_json` emits `1e20`; Python `json.dumps` preserves insertion order. | Implement half-to-even explicitly, canonicalize exponent formatting, and pin key order. Compare rendered text, not parsed values. |
| Seeded eval | `eval.py` uses `random.Random(seed).sample` (Mersenne Twister). | Port MT19937 sample selection, or make one documented break and regenerate `eval` goldens. |
| Git | `project.py` and `harness.py` call `git` as an argv list (never a shell). | Keep `Command::new("git")`; do not switch to `libgit2`, whose behavior and error text differ. |
| Locking | Writes are atomic but there is no inter-process lock; CLI and editor can overlap. | Keep temp+`sync_all`+rename. Add an advisory lock (or a single-writer queue in the app) around `rules.json`, `checks.json`, and `sessions/`. |

### CLI and bridge compatibility

- Keep all 20 voice commands: `init`, `migrate`, `build`, `judge`, `learn`,
  `promote`, `start`, `edit`, `finish`, `sessions`, `snapshot`, `save`, `export`,
  `rules`, `checks`, `eval`, `bridge`, `locate`, `use`, `which`.
- Keep maintenance commands: `install-skills`, `setup`, `update`, `doctor`,
  `agents`, `routing`, `reset`, `uninstall`, `--version`.
- Keep exit codes: `0` success, `1` a failed `judge`/`eval` threshold, `2` for
  usage errors, `ProjectError`, or `OSError` (`lib/ghostless/cli.py`).
- Keep `ghostless bridge` identical so `editor/src/bridge.rs` and
  `tests/smoke_editor.py` run unchanged against the Rust CLI. This is the
  transition contract: it lets Step 1 ship before Step 2 starts.

### Transitional Python sidecar?

**Do not build one.** Bundling a Python runtime re-adds multi-runtime packaging,
tens of megabytes, antivirus friction, and dual signing, only to delete it later.
The engine is ~383 KiB of standard-library Python with no runtime dependencies
and an enforced DAG, so a direct port is the lower-risk path. A sidecar would be
justified only if the engine depended on heavy Python-only ML packages, or if a
Tauri UI had to ship months before any engine port could start. Neither holds.

## 6. Step 2: Tauri v2 shell and web UI

Build the Studio in TypeScript + Vite + CodeMirror 6 inside Tauri v2, calling
`ghostless-core` directly and retiring `editor/`.

| Current feature (`docs/EDITOR.md`, `editor/src/`) | Web equivalent |
| --- | --- |
| Sidebar tree, sessions, voice files (`workspace_tree.rs`, `ui/sidebar.rs`) | Web tree fed by a Rust workspace scan (port the existing scanner). |
| Write canvas, Markdown decoration and shortcuts (`markdown_decor.rs`, `markdown_edit.rs`, `ui/canvas.rs`) | CodeMirror 6 with Markdown language support, frontmatter/fence decorations, and `Cmd/Ctrl+B/I/K` keymaps. |
| Preview (`ui/preview.rs`) | `markdown-it` plus a strict sanitizer, emitting source-range attributes for scroll/find sync. |
| Reference Split (`ui/reference.rs`) | Resizable pane with read-only CodeMirror or Preview for another file or `before.md`. |
| Compare, Split and Unified, hunk revert (`hunks.rs`, `ui/compare.rs`) | `@codemirror/merge` view backed by the Rust hunk/revert logic. |
| Voice Inspector and Voice Lens (`ui/inspector.rs`, `voice_lens.rs`) | Inspector panel from an in-process judge call; CodeMirror `StateField` underlines using the shared non-prose ranges. |
| Rules & Checks, Finish & Learn, status bar, notifications (`ui/{voice_studio,finish_modal,status_bar,notifications}.rs`) | Typed modals and banners wired to Tauri commands (`rules_*`, `checks_*`, `session_finish`, `build`). |
| Find/replace, folder search, quick switcher, command palette (`ui/{find_bar,folder_search,quick_switcher,command_palette}.rs`) | `@codemirror/search` for the active document; Rust cancellable search lane for the folder; web overlays for switcher and palette. |
| Tabs, autosave (1.5 s files, 800 ms sessions), blur/close flush, recovery, external conflict, watcher (`state/autosave.rs`, `worker.rs`, `watcher.rs`) | Rust owns atomic writes, recovery copies, SHA-256 conflict detection, and `notify` events. Web tabs debounce saves and flush on `onFocusChanged`/`onCloseRequested`. |
| Focus mode, themes, fonts (`theme.rs`, `prefs.rs`) | CSS tokens persisted to `~/.ghostless/editor-state.json`. |

### How `editor/AGENTS.md` invariants carry over

- **One source of truth for ranges and eligibility.** Non-prose ranges, hunk
  boundaries, and path protection stay in Rust. Preview anchor visibility and
  find targets use one shared TypeScript helper. Convert UTF-8 byte offsets and
  UTF-16 code units at one IPC boundary, never ad hoc.
- **Focus return and caches.** Every dismissal path (`Escape`, close button,
  backdrop) goes through one focus-restore helper aimed at the active pane. Keep
  `cached_judge` and decoration caches on the tab model, keyed by
  `(voice_project, judge_epoch, section)` and `(generation, theme)`.
- **File protection and editability.** Reuse
  `workspace_tree::is_protected_voice_path` and `fs_io::is_contained_in` at both
  UI dispatch and the Rust command/I/O boundary, including Quick Switcher,
  session links, `--draft`, and symlinks. Enforce `(Write | Preview | Compare) ×
  (editable | read-only | locked | voice-guide.md)` in state and in write
  handlers, not only in disabled controls.
- **Worker isolation and fail-safe lifecycle.** Saves and `Finish` run on a
  serialized write lane, isolated from cancellable judge/search/watch work, and
  every async reply carries `(doc_id, generation)` so stale replies drop. A write
  failure keeps the dirty buffer, shows the error in the status bar, and keeps
  retry enabled. Linked mirrors fall back to the local session copy when
  containment or the baseline SHA-256 diverges.
- **End-to-end tests.** Replace `rune::Runtime` interaction suites with
  Playwright flows (`edit -> switch view -> open/dismiss`) covering frontmatter,
  hidden Markdown, emoji, and focus assertions, plus Rust integration tests for
  I/O, protection, and mirror safety.

### In-process IPC

Replace the bridge subprocess with `#[tauri::command]` handlers that call
`ghostless-core` in-process, holding the mtime-cached stats in `tauri::State`.
Watcher batches and judge completions become Tauri events instead of polling.
This removes spawn latency, `PATH`/`GHOSTLESS_CLI` lookup failures, and one JSON
serialization layer. Keep the NDJSON bridge in the CLI for scripts and for the
transition window.

## 7. Unified binary, CLI on PATH, updates

### One binary, two modes

Decide from `std::env::args()` before any WebView starts:

- A known subcommand (`init`, `build`, `judge`, `bridge`, `--version`, ...) runs
  on stdio and exits with the CLI code, with no window.
- No arguments on a terminal prints help and exits `0`, as `ghostless` does
  today. No arguments from a desktop launch (double-click in Finder, Start menu,
  Linux app menu) opens the Studio. A TTY check alone is not enough, because a
  script that runs bare `ghostless` with piped output also has no TTY and must
  keep getting help. Detect a desktop launch by platform instead: macOS passes a
  `-psn_...` process-serial argument to apps opened from Finder (older macOS),
  and Windows and Linux can use a shortcut/`.desktop` flag such as `--gui`. Add a
  test that bare `ghostless` with redirected stdout still prints help.
- Editor-only flags (`--folder`, `--draft`) start the Studio. Both the CLI
  (`lib/ghostless/cli.py`) and the editor (`editor/src/session.rs`) accept a
  `--project` flag, so on its own `--project` does not pick a mode; it applies to
  whichever mode the subcommand or other flags select. `ghostless edit` and
  `ghostless sessions --open` forward into the Studio. Use
  `tauri-plugin-single-instance` so a second launch focuses the open window.

### CLI on PATH

| OS | Layout | Strategy |
| --- | --- | --- |
| macOS | `Ghostless.app/Contents/MacOS/ghostless` | Homebrew cask `binary` stanza, an in-app **Install Command Line Tool** menu action (symlink into `~/.local/bin` or `/usr/local/bin`), or a `.pkg` postinstall symlink. |
| Linux | `.deb`/`.rpm` install `/usr/bin/ghostless`; AppImage is portable | Package installs land on `PATH`. AppImage offers a menu action to symlink into `~/.local/bin`. |
| Windows | NSIS/MSI adds the install directory to the user `PATH` | Ship a small console-subsystem `ghostless.exe` shim next to the GUI binary (the VS Code `code` pattern). It forwards argv and inherits stdio. |

A GUI-subsystem binary has no console on Windows, so `AttachConsole` plus reopened
std handles is the single-exe fallback. The shim is more predictable for pipes,
redirects, and exit codes, and it is what the skills and CI scripts need.

### Auto-update and signing

- `tauri-plugin-updater` updates the whole bundle, so the CLI is updated with the
  app. Serve a signed `latest.json` from GitHub Releases
  (`.../releases/latest/download/latest.json`). If Windows uses a separate shim,
  ship it in the same bundle so it updates too; alternatively make the shim a
  stable forwarder to the app binary.
- Linux `.deb`/`.rpm` installs **cannot** be updated by the Tauri updater. Detect
  a package-managed install (dpkg/rpm ownership) and show a read-only notice that
  points at GitHub Releases, leaving the actual upgrade to the package manager.
  AppImage updates normally.
- Provision three things: an Apple Developer ID certificate plus notarization, a
  Windows Authenticode identity (Azure Trusted Signing or an EV certificate), and
  a Tauri Ed25519 updater keypair. Keep the private keys in CI secrets and an
  offline backup; losing the updater key breaks every installed client.

## 8. Data compatibility and privacy

### Files that must not change

Every path in `SCHEMA.md` stays readable and writable with no migration:
`manifest.json`, `voice-stats.json`, `voice-guide.md`, `voice-guide.paste.md`,
`edits-summary.{json,md}`, `rules.json`, `checks.json`, `STYLE.md`,
`AUDIENCE.md`, `gold/<slug>/meta.json`,
`sessions/<id>/{session.json,before.md,after.md,notes.md,receipt.json}`,
`stats/check-grades/<id>.json`, and
`~/.ghostless/{config.json,editor-state.json}`.

Core invariants stay: `receipt.json` is the authority for a finished session and
is validated against the baseline SHA-256 before mutation; decisions rank
`rejected > retired > confirmed`; one tab owns each `(voice_project, session_id)`
pair and one writable `mirror_path`.

### What parity tests pin

- All seven file subschemas plus `BridgeRequest`, `BridgeResponse`, and each
  `<method>Result` in `fixtures/contracts/contracts.schema.json`, against
  `valid.json`, `invalid.json`, and `session-ids.json`.
- Corpus metrics, tier weights, the `EDITED_MAX_SHARE = 0.25` cap, spoken-layer
  isolation, ban lists, structural tells, the `goldVoiceMinimum` bronze
  format-only threshold, `diff_texts` receipts, rule/check mining, check-grade
  fingerprints, and `eval` output.
- Session id generation (`YYYY-MM-DD[-section][-N]`), finish idempotence, and
  every exit code.

### Privacy promise

`README.md` says the only network call is the optional once-a-day release check,
and it sends no writing. Keep that literally true:

- Keep the existing check metadata-only (a GET of the public release endpoint),
  and keep all four opt-outs: `GHOSTLESS_NO_UPDATE=1`,
  `GHOSTLESS_UPDATE_CHECK=0`, home `config.json` `updateCheck:false`, and
  `manifest.json` `updateCheck:false`.
- Do not let the Tauri updater become a silent background phone-home. Check at
  most once a day, send no identifiers, and require explicit user consent before
  downloading an installer. Offer a single mechanism, not the old check plus a
  new one.
- No telemetry, crash beacons, or analytics in either mode.

## 9. Distribution: npm, PyPI, and skills

`v0.1.0` is unpublished on both registries, so there are no installed users to
migrate and every option is open.

- **Primary:** signed GitHub Releases with Tauri bundles (macOS DMG, Windows
  NSIS/MSI, Linux deb/rpm/AppImage), plus a Homebrew cask.
- **PyPI:** retire after Step 1. There is no publish workflow today, and the
  wheel never carried the skills.
- **npm:** retire by default to drop Node from the matrix. If `npm i -g ghostless`
  discovery still matters, publish a thin wrapper that downloads or forwards to
  the native binary (the esbuild/biome pattern), never the Python engine.
- **`install-skills`:** embed `skills/*/SKILL.md` as binary resources so the
  command works with no suite root, npm, or checkout. Today `paths._is_suite`
  requires `package.json`, `bin/ghostless`, and `skills/`, and the installer
  writes a `.ghostless-installed` marker plus `~/.ghostless/installed.json`.
  Replace the suite root with the embedded resource directory, copy skills
  (rather than symlinking into a versioned app path), and re-run the copy after
  an update. Keep `GHOSTLESS_SKILLS_DIR`, `reset`, `uninstall`, and `doctor`.
- **Harness discovery:** all three skills invoke `ghostless` on `PATH` and read
  `voice-guide.md` from the project. Once Section 7 puts the binary on `PATH`,
  Claude Code, Cursor, Codex, OpenCode, Pi, Gemini CLI, Hermes, and Muse work
  unchanged. `doctor` should report the binary path and the detected harnesses.

## 10. Phased milestones

| Phase | Scope | Effort | Exit criteria |
| --- | --- | --- | --- |
| **1a** | Golden harness | S | Frozen Python oracle at the cutover commit. Runner captures stdout, stderr, exit code, and files for every command and all 14 bridge methods, with documented normalization. CI runs it. |
| **1b** | Port to `ghostless-core` + `ghostless-cli` | L | All 24 modules ported with a clean DAG and atomic writes. Goldens and contract validation pass on macOS, Linux, and Windows, including Unicode and diff-tie cases. |
| **1c** | Rust CLI replaces Python | M | The unmodified Rune editor passes `tests/smoke_editor.py` against the Rust bridge. `install-skills` serves embedded skills. Node and Python are no longer runtime requirements. |
| **2a** | Tauri shell and web UI parity | XL | Every `docs/EDITOR.md` feature works; `editor/AGENTS.md` invariants are tested; IPC is in-process; Playwright and Rust suites pass on all three OSes. |
| **2b** | Installers, signing, updater | M | One binary dispatches CLI/GUI. `PATH` install is verified per OS. Notarization, Authenticode, and signed update are tested end to end, including the deb/rpm notice. |
| **2c** | Retire Rune | S | Remove `editor/`, the `wgpu-hal` patch, the Rust pin, and the Rune CI steps. Update `README.md`, `AGENTS.md`, `EDITOR.md`, `RELEASE.md`, and `CROSS_PLATFORM.md`. |

## 11. Risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Subtle Python-to-Rust drift | Scores, receipts, and `editRate` shift silently. | Freeze 1a first; port `SequenceMatcher`, half-to-even rounding, and MT19937 explicitly; gate 1b on exact parity. |
| Oracle rot | "Parity" is measured against a moving target. | Record the Python commit and a locked venv/Docker image; do not change Python during the port. |
| Windows console behavior | Skills and scripts lose stdout or exit codes. | Console shim on `PATH`, tested with pipes and redirects; `AttachConsole` only as fallback. |
| UTF-8 vs UTF-16 offsets | Underlines, finds, and reverts corrupt non-ASCII text. | One conversion boundary; Playwright and Rust cases for emoji, frontmatter, and hidden Markdown. |
| WebView differences | Shortcut, IME, font, or scroll regressions. | Minimal CSS/DOM, per-OS automated checks, manual smoke before 2b. |
| Signing delays or key loss | Gatekeeper/SmartScreen warnings, or broken updates. | Provision accounts early; offline key backup; signing in CI from the first installer build. |
| npm/PyPI users | A stale install path. | Both are unpublished, so deprecate loudly and ship installers before any registry publish. |
| Scope creep | UI redesign stalls the port. | 2a is strict parity; new features wait until 2c. |

## 12. Open decisions for Frank

1. **UI stack:** vanilla TypeScript + CodeMirror 6, or Svelte/React/Solid for the
   sidebar, inspector, and modals?
2. **npm:** retire entirely, or keep a thin native-binary wrapper for discovery?
3. **Windows CLI:** dual-binary shim (recommended) or single-exe `AttachConsole`?
4. **Signing:** which Apple and Windows identities, and is the budget approved
   before 2b?
5. **Seeded eval:** port MT19937 for identical splits, or accept one documented
   break in `eval` goldens?
6. **Retirement cadence:** delete `lib/ghostless/` at 1c and `editor/` at 2c, or
   keep one transition release?
7. **Update check:** keep the existing npm-gated release check, or replace it
   entirely with a single opt-in updater check?
8. **Minimum OS support:** which macOS, Windows, and Linux versions, and is the
   WebView2 bootstrapper acceptable for older Windows?
