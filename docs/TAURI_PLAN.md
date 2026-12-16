# Moving ghostless to Tauri v2

Planning document. No code, config, or tests change with this file. It judges the
move by total cost of ownership over time, not by the near-term build.

## 1. Summary and recommendation

Rewrite `ghostless` as a Tauri v2 app and CLI sharing one Rust core on **macOS
and Linux** (a deliberate scope cut; Section 12): the voice engine in Rust,
[UI SDK](https://ui-sdk.dev/) for app chrome, CodeMirror 6 for the Markdown
surface, signed in-app updates on macOS (`tauri-plugin-updater`), and signed
home-folder tarball self-updates on Linux (`ghostless update`), replacing Rune.

Ship **one true dual-mode binary** (`ghostless`) on macOS and Linux. Parse args
with `clap` first: any subcommand or flag runs headlessly on stdio and exits
before Tauri/GTK starts, except `ghostless edit`, `ghostless sessions --open`,
and the editor launch flags (`--folder`, `--draft`, `--session`,
`--link-draft`), which open the GUI (Frank, Dec 9, 2026); **no args always
launches the GUI**.
Help is `ghostless --help`.

Do it in two ordered steps:

1. **Rust core + CLI.** Port `lib/ghostless/` to `ghostless-core` + `crates/cli`
   against the frozen Python oracle. Removes Node and Python prerequisites while
   keeping `ghostless bridge` byte-identical for Rune during transition.
2. **Tauri v2 shell + UI SDK + CodeMirror 6.** Link both crates into `src-tauri/`
   as one dual-mode binary, rebuild the editor with UI SDK and CodeMirror 6, add
   macOS notarization, shared minisign updates, and Linux tarball packaging,
   then retire `editor/`.

The decisive saving is collapsing Node + Python + Rust into Rust + TypeScript
and removing Node and Python as user prerequisites.

## 2. Current state

Facts below are from `main` (commit `fd8df9a`).

| Component | Paths | Verified details |
| --- | --- | --- |
| Voice engine | `lib/ghostless/` | 24 Python files, 392,531 bytes (~383 KiB). Pure stdlib (`pyproject.toml` has no runtime deps). |
| Launchers | `bin/ghostless`, `bin/ghostless.cjs` | Bash launcher finds Python 3.11+ and execs `python -m ghostless`. Node 18+ launcher `spawnSync`s Python from `lib/`. |
| Tests and gates | `tests/`, `scripts/check`, `.github/workflows/test.yml` | 26 `test_*.py` + `smoke_editor.py`/`smoke_package.py` (28 files, 441,636 bytes), `run.cjs`/`run.sh`. `scripts/check`: ruff, mypy, shellcheck, 90% overall / 75% per-module coverage. CI: Python 3.11–3.13. |
| Contracts | `SCHEMA.md`, `fixtures/contracts/` | JSON Schema Draft 2020-12 (`contracts.schema.json`, 85,309 bytes) for 7 file formats + bridge subschemas; `valid.json`, `invalid.json`, `session-ids.json`. |
| Desktop editor | `editor/` | 57 Rust files, 766,557 bytes in `editor/src/` (1.1 MB incl. `Cargo.lock`). Pins Rune/`rune-kit` rev `fa07f485dd52d8f66db317460566ef4dc4784821` + patched `wgpu-hal` (`editor/Cargo.toml`). Spawns `ghostless bridge` over NDJSON (`editor/src/bridge.rs`). |
| Packaging | `package.json`, `pyproject.toml`, `.github/workflows/` | npm tarball ships `bin/`, `lib/`, `skills/`, `docs/`, `fixtures/` (excl. `fixtures/contracts/**`), `setup`, root docs. The desktop editor in `editor/` is not part of the npm package and is not in the tarball (`docs/EDITOR.md` builds it from a Git checkout). Wheel ships Python + console script; no PyPI publish workflow. |
| Release status | `docs/RELEASE.md` | `v0.1.0` unpublished on npm/PyPI. `editor.yml` uploads workflow artifacts, not release assets. No installers, signing, or updater. |
| Agent skills | `skills/*/SKILL.md` | Three skills (`ghostless-draft`, `ghostless-edit`, `ghostless-learn`) shelling out to `ghostless` and reading `voice-guide.md`. |
| Network | `README.md`, `lib/ghostless/updatecheck.py` | Optional once-a-day GET of GitHub `releases/latest`; sends no writing; fires only when `GHOSTLESS_LAUNCHER=npm`. |

Launch path: `ghostless edit draft.md` or `ghostless sessions --open <id>`
(`docs/EDITOR.md`), locating `ghostless-editor` via checkout, `PATH`, or
`GHOSTLESS_EDITOR` (`lib/ghostless/launch.py`); editor locates `ghostless` via
`PATH` or `GHOSTLESS_CLI` (`editor/src/cli.rs`). `ghostless bridge` exposes 14
methods: `ping`, `resolve_project`, `judge_text`, `sessions_list`,
`session_start`, `session_snapshot`, `session_finish`, `build`, `rules_list`,
`rules_decide`, `checks_list`, `checks_decide`, `save_note`, `promote`
(`SCHEMA.md`, `lib/ghostless/bridge.py`).

### Impact of dropping Windows from ghostless today

Ghostless *today* supports Windows across its CLI, Rune editor, and CI. The
Tauri plan drops Windows as a deliberate scope cut (Section 12). **Listed only;
not changed in this PR.** Dropping Windows from the product would affect:

- **CI workflows:** `windows-latest` (and `ghostless-editor.exe`) in
  `.github/workflows/editor.yml`; `windows-latest` in `.github/workflows/package.yml`.
- **Docs:** Windows wording in `README.md`, `docs/CROSS_PLATFORM.md`,
  `docs/EDITOR.md`, `docs/RELEASE.md`, and `CHANGELOG.md`.
- **CLI and launchers (`bin/`, `lib/ghostless/`):**
  - `bin/ghostless.cjs`: `process.platform === 'win32'` branch probing `py -3`.
  - `lib/ghostless/harness.py`: `_is_windows()` / `os.name == "nt"`, `_shim_command`
    (`cmd /c` for `.cmd` shims), `npm.cmd`/`ghostless.cmd` lookups, prefix
    without `/bin`, `os.pathsep`/`os.path.normcase` `PATH` checks, copy-instead-of-symlink
    skill install (`os.name == "nt"`), `%LOCALAPPDATA%\pnpm-cache\dlx`, `npm/node_modules`.
  - `lib/ghostless/launch.py`: `_WINDOWS_LAUNCHER` (`%USERPROFILE%\.local\bin\ghostless.cmd`),
    `_is_windows()`, `ghostless-editor.exe`, `os.pathsep`/`os.path.normcase` `PATH`
    checks, and `_spawn_command` (`.py` interpreter and `.cmd`/`.bat` `cmd /c`
    CreateProcess workaround).
  - `lib/ghostless/sessions.py`: `PureWindowsPath` in `_is_absolute_path`
    (worth keeping even without Windows support so copied sessions reject drive paths).
- **Editor and tests (`editor/`, `tests/`):** `wgpu-hal` DX12 patch comment in
  `editor/Cargo.toml`, and `cfg!(windows)` / `#[cfg(windows)]` branches in
  `editor/src/{cli.rs,fs_io.rs,bridge.rs,workspace_tree.rs}`, plus Windows
  branches/mocks (`.exe`, `.cmd`, `win32`) in
  `tests/{run.cjs,smoke_package.py,smoke_editor.py,test_bridge.py,test_eval.py,test_harness.py,test_harness_native.py,test_launch.py,test_sessions.py,test_smoke_editor_artifacts.py}`
  (all retired with `lib/` and `editor/`).

## 3. Total cost of ownership

| Cost driver | Today (Node + Python + Rune) | After (Rust + Tauri v2 + UI SDK + CodeMirror 6) |
| --- | --- | --- |
| User prerequisites | Node 18+, Python 3.11+, separately built/downloaded editor (`docs/CROSS_PLATFORM.md`). | Signed macOS DMG / `.app.tar.gz` or Linux `.tar.gz` (system `webkit2gtk-4.1` for Linux GUI). No Node or Python. |
| Install & launcher glue | npm prefix drift, `~/.local/bin/ghostless` launcher, `suite-root`, checkout build. | Single dual-mode binary: macOS `.app` + `PATH` symlink/cask + `tauri-plugin-updater`; Linux `~/.local/bin/ghostless` + `.desktop` + signed `ghostless update`. |
| IPC & type duplication | Python `schema.py`, `contracts.schema.json`, Rust `serde`, subprocess NDJSON bridge. | One `ghostless-core` crate shared by CLI and Tauri commands; generated TS types. |
| Editor upkeep | Hand-built Markdown/diff/scroll UI across `editor/src/ui/`, patched `wgpu-hal`, Vulkan/Xvfb CI, Rust 1.99.1. | CodeMirror 6 (Markdown/search/diffs), UI SDK (accessible chrome), WKWebView + WebKitGTK. |
| CI matrix | Python 3.11–3.13, Node 24, shellcheck, cargo, two smoke scripts. | Rust tests, web unit/Playwright tests, macOS + Linux bundle smoke tests. |

**Why Tauri likely wins:** Rune is unreleased, pinned, and cuts across 57 Rust
files on upgrades (Section 4); UI SDK + CodeMirror 6 replace custom widgets with
a stack coding agents write well; macOS updates and Linux tarball self-updates
share one minisign keypair and `latest.json` (Section 7).

**Costs to budget:** exact engine parity before cutover (Section 5); UI SDK beta
churn and `@layer ui-sdk` CSP on WKWebView and WebKitGTK (Section 6); WebView
variance (IME, fonts, shortcuts, Wayland/Hyprland DMA-BUF); Playwright replacing
Rune `--snap`/`--tree`; Apple Developer ID + `notarytool` notarization and
minisign key management.

## 4. Rune project health

Checked live via GitHub API on **2026-12-09**: created `2026-10-22` (~7 weeks
old), MIT, default branch `dev`, **zero releases/tags** (git rev install only);
10,071 stars, 478 forks, 15 contributors (mostly `Hona` 2,708 and `kitlangton`
2,014); pushed `2026-12-09T11:34Z`, HEAD `6a7cb4f`, PRs in #4,960s. Pinned rev
`fa07f48` (`2026-11-11`) is ~4 weeks stale. `editor.yml` flags three unmaintained
AccessKit advisories (`RUSTSEC-2026-0370`, `-0371`, `-0372`) and pins Rust
`1.99.1`.

**Takeaway:** Staying on an unreleased pin trades security/OS drift against
constant churn. Do **not** carry over `editor/`'s Rust `1.99.1` pin to the Tauri
workspace: pin a current stable Rust release in `rust-toolchain.toml` and bump
on milestone cadence (avoiding both Rune lock-in and unpinned `@stable` release
drift).

## 5. Step 1: Python engine -> Rust core + CLI

### Workspace layout and core boundary rule

**Core boundary rule:** core MUST NEVER import `tauri` or `clap`—only domain
crates (`serde`, `serde_json`, `sha2`, `thiserror`, `minisign-verify`, etc.).
Every operation returns `serde::Serialize` structs and `Result<T, CoreError>`
shared verbatim by CLI and GUI.

- *Rejected — single crate in `src-tauri/` (`src/core/`):* relies on convention
  to keep `tauri`/`clap` out of core and drags `tauri`, `webkit2gtk-4.1`, and
  GTK3 into every Step 1 CLI build and headless test.
- *Chosen — small Cargo workspace:*
  - `crates/core/` (`ghostless-core`): pure library; `Cargo.toml` enforces zero
    `tauri`/`clap` at compile time (`AGENTS.md` Determinism Hierarchy; mirrors
    `tests/test_architecture.py`'s DAG).
  - `crates/cli/` (`ghostless-cmd`): `clap` CLI, formatters, `bridge`, and Linux
    tarball `update` runner; depends only on `ghostless-core` + `clap` (zero
    WebKitGTK/GTK deps—ships the headless Step 1 CLI and headless Linux builds).
  - `src-tauri/` (`ghostless-app`, Step 2): links `ghostless-core`,
    `ghostless-cmd`, and `tauri` into the **single dual-mode `ghostless` binary**,
    calling `ghostless_cmd` first and exiting before Tauri init on any arg/flag.

### Module inventory

22 functional modules + `__init__`/`__main__` (24 Python files):

| Python modules (`lib/ghostless/`) | Responsibility | Rust target |
| --- | --- | --- |
| `io`, `schema`, `paths` | Atomic temp+fsync+rename, SHA-256, UTC time, typed models, project discovery (`--project` > `GHOSTLESS_PROJECT` > cwd walk > `defaultProject`), `GHOSTLESS_HOME`. | `ghostless-core::{io, schema, paths}` |
| `text`, `tells` | Non-prose Markdown stripping, word/sentence/paragraph measures, contraction/em-dash rules, AI-tell catalog, tidy-structure detectors. | `ghostless-core::{text, tells}` |
| `stats`, `project`, `build`, `guide`, `export` | Pools/weights, 25% `edited` cap, spoken layer, medians, signature phrases, stale-input detection, `init`/`migrate`/`save`, guide and paste export. | `ghostless-core::{stats, project, build, guide, export}` |
| `learn`, `rules`, `checks`, `sessions`, `judge`, `eval` | Token alignment, edit receipts, decisions (`rejected > retired > confirmed`), session lifecycle + baseline SHA-256, scoring/confidence, CV/holdout eval. | `ghostless-core::{learn, rules, checks, sessions, judge, eval}` |
| `cli`, `format`, `bridge`, `harness`, `launch`, `updatecheck` | Subcommands/exit codes, formatters, NDJSON bridge, skill install/update/doctor/reset, editor launch, release check + minisign self-update. | `crates/cli` + shared core modules |

### Parity strategy and Python porting risks

Freeze Python at the cutover commit as the oracle. Capture stdout, stderr, exit
code, and written files for all commands (text + `--json`) and 14 bridge methods
against `fixtures/sample-voice/`, `fixtures/contracts/`, and edge cases (CRLF,
frontmatter, HTML comments, code fences, non-ASCII, corrupt JSON, diff ties).
Compare JSON, guides, bridge framing (`{"id","ok","result|error"}`, compact
separators, `ensure_ascii=false`, `NaN`/`Infinity` rejected), session IDs, exit
codes, and list order verbatim—normalizing only temp paths and wall-clock
timestamps (`1e-9` float tolerance only if formatting diverges). Verify
Python↔Rust project round trips.

| Risk | Source | Mitigation |
| --- | --- | --- |
| Regex dialect | `text.py` (`INLINE_CODE` lookaround + `\1`; `SENTENCE_END`, `DECIMAL_RE`), `tells.py`. | Write small scanners or use `fancy-regex` where `regex` lacks lookaround/backrefs. |
| Unicode | `str.casefold()`, Unicode `\w`/`\d`, `isalpha()`, scalar-count previews (`io.py`). | Real casefold crate, `\p{L}`/`\p{N}`, `char::is_alphabetic()`, `chars().take()`. |
| Token alignment | `learn.py` `difflib.SequenceMatcher(..., autojunk=False)`. | Port `SequenceMatcher(autojunk=False)`; Myers diverges on ties (`movedTokens`, `editRate`). |
| Numbers & JSON | Half-to-even `round()`, `1e+20` vs `1e20`, insertion-ordered keys. | Half-to-even rounding, canonical exponents, pinned key order. |
| Seeded eval | `eval.py` `random.Random(seed).sample` (MT19937). | Port MT19937 sampling or take one documented break (Decision #6). |
| Git & locking | `project.py`/`harness.py` exec `git`; atomic writes lack inter-process locks. | Keep `Command::new("git")` (not `libgit2`); add `std::fs::File::lock` (Section 6). |

### Agent CLI contract and bridge compatibility

Keep all 20 voice commands (`init`, `migrate`, `build`, `judge`, `learn`,
`promote`, `start`, `edit`, `finish`, `sessions`, `snapshot`, `save`, `export`,
`rules`, `checks`, `eval`, `bridge`, `locate`, `use`, `which`) and maintenance
commands (`install-skills`, `setup`, `update`, `doctor`, `agents`, `routing`,
`reset`, `uninstall`, `-V`/`--version`). Reconciling the agent CLI contract with
`lib/ghostless/cli.py` and `bridge.py`:

- **Already true:** `stdout` is strictly output/JSON and `stderr` holds errors,
  stale warnings, and update notices; `--help` is self-documenting; all 20 voice
  commands are non-interactive (`snapshot` reads JSON stdin by design);
  `ghostless bridge` is strict NDJSON and **must stay byte-identical** so
  `editor/src/bridge.rs` and `tests/smoke_editor.py` pass unchanged.
- **Additive:** add `--json` to text-only commands (`init`, `migrate`, `learn`,
  `promote`, `save`, `export`, `locate`, `use`, `which`, `doctor`, `agents`) and
  emit structured JSON errors (`{"error": ..., "message": ...}`) in `--json` mode.
- **Breaking if changed — preserve:**
  - *Exit codes:* `0` success, `1` failed `judge`/`eval` threshold (and aborted
    `reset` / unsupported `update`), `2` usage/`ProjectError`/`OSError`.
    Changing `1`/`2` to generic runtime/usage codes breaks existing callers.
  - *Global `--json`:* today `--json` is per-subcommand (`build`, `judge`,
    `start`, `edit`, `finish`, `sessions`, `rules`, `checks`, `eval`). Making it
    a global `clap` flag is additive only if bare `ghostless --json` errors as
    CLI usage (never boots GUI) and `bridge` rejects/ignores it.
  - *Non-interactive `reset`/`uninstall`:* `harness.py` `reset()` already fails
    without `--yes` on non-TTY stdin (`ProjectError`), while prompting on a TTY.
    Keep `--yes` required non-interactively without removing the TTY confirmation.

**Transitional Python sidecar? No.** At ~383 KiB of stdlib Python with an
enforced DAG, bundling Python only adds bloat to delete later.

## 6. Step 2: Tauri v2 shell, UI SDK chrome, and CodeMirror 6

**Decided UI framework:** [UI SDK](https://ui-sdk.dev/) for app chrome plus
CodeMirror 6 for the Markdown surface, bundled by Vite in Tauri v2, calling
`ghostless-core` in-process and retiring `editor/`.

### Why UI SDK fits—and where it stops

- **Architecture:** Framework-free `@ui-sdk/core` (zero runtime deps, Apache-2.0)
  plus adapters (`react`, `vue`, `svelte`, `solid`, `web`, `angular`) ship 50+
  behaviors and 50+ unstyled components ([index](https://ui-sdk.dev/llms.txt),
  [README](https://github.com/vercel-labs/ui/blob/main/README.md),
  [launch](https://ui-sdk.dev/docs/core/changelog/introducing-ui-sdk)). Static
  client-side Vite assets fit WKWebView and WebKitGTK. Ignore `createAgent`.
- **Editor split:** UI SDK has no document editor (`TokenInput` is a short
  chip field). **UI SDK** owns chrome (sidebar tree, tabs, menus, command
  palette, quick switcher, dialogs, split-pane resize, toolbar, toasts, scroll
  areas) and text helpers (`fuzzyScore`, `matchSegments`, `isComposing`,
  `createFocusRecovery`; [Core text](https://ui-sdk.dev/docs/core/llms.txt)).
  **CodeMirror 6** owns the document surface, bridged via `@ui-sdk/core`'s
  `@stable` [`TextEditorAdapter`](https://github.com/vercel-labs/ui/blob/main/packages/core/src/foundation/text/text-editor.ts)
  for caret-anchored `TriggerMenu` popups.
- **Beta risk, adapter, and CSP:** Public beta ([Vercel beta terms](https://vercel.com/docs/release-phases/public-beta-agreement)):
  `@ui-sdk/core` `0.1.0-beta.24` (2026-12-03; 21 prereleases in 21 days);
  [`vercel-labs/ui`](https://github.com/vercel-labs/ui) (~8.8k stars, 188 open
  issues, pushed 2026-12-09). Pin exact versions + lockfile, upgrade per
  milestone, isolate behind `src/ui/` wrappers, pick one adapter (Decision #1),
  and verify `@layer ui-sdk` runtime CSS under Tauri v2's
  [`app.security.csp`](https://v2.tauri.app/security/csp/) (`<meta property="csp-nonce">`
  or explicit `style-src`) on WKWebView and WebKitGTK early in 2a.

### Feature mapping

| Current feature (`docs/EDITOR.md`, `editor/src/`) | UI SDK + CodeMirror 6 equivalent |
| --- | --- |
| Sidebar tree, sessions, voice files (`workspace_tree.rs`, `ui/sidebar.rs`) | UI SDK `Tree` + `ScrollArea` fed by Rust workspace scanner. |
| Tabs, toolbar, menus (`ui/{tabs,toolbar}.rs`) | UI SDK `Tabs`, `Toolbar`, `Menu` (roving focus + ARIA). |
| Write canvas, Markdown decor/shortcuts (`markdown_decor.rs`, `markdown_edit.rs`, `ui/canvas.rs`) | CodeMirror 6 Markdown + frontmatter/fence decor + `Cmd/Ctrl+B/I/K` + `TextEditorAdapter`. |
| Preview (`ui/preview.rs`) | `markdown-it` + strict sanitizer in `ScrollArea` with source-range attrs. |
| Reference Split (`ui/reference.rs`) | UI SDK `Resizable` split pane with read-only CodeMirror or Preview. |
| Compare, Split/Unified, hunk revert (`hunks.rs`, `ui/compare.rs`) | `@codemirror/merge` backed by Rust hunk/revert logic. |
| Voice Inspector & Voice Lens (`ui/inspector.rs`, `voice_lens.rs`) | In-process judge panel + CodeMirror `StateField` underlines on shared non-prose ranges. |
| Rules/Checks, Finish & Learn, conflicts, status, toasts (`ui/{voice_studio,finish_modal,external_conflict,status_bar,notifications}.rs`) | UI SDK `Dialog` modals and `Toast` notifications calling Tauri commands. |
| Find/replace, folder search, quick switcher, command palette (`ui/{find_bar,folder_search,quick_switcher,command_palette}.rs`) | `@codemirror/search`; cancellable Rust folder search; UI SDK `Dialog` + `Command` (`fuzzyScore`/`matchSegments`). |
| Autosave (1.5 s / 800 ms), blur/close flush, recovery, watcher (`state/autosave.rs`, `worker.rs`, `watcher.rs`) | Rust owns atomic writes, recovery, SHA-256 conflicts, `notify`; flush on `onFocusChanged`/`onCloseRequested` + Rust `CloseRequested`. |
| Focus mode, themes, fonts (`theme.rs`, `prefs.rs`) | CSS tokens (after `@layer ui-sdk;`) persisted in `~/.ghostless/editor-state.json`. |

### Linux Wayland/Hyprland guard and tiling layout

- **DMA-BUF guard:** In `src-tauri/src/main.rs`, after `clap` dispatch and
  **before** spawning threads or initializing GTK/Tauri, on `#[cfg(target_os = "linux")]`
  set `WEBKIT_DISABLE_DMABUF_RENDERER=1` **only if unset** (honoring user
  overrides) to prevent blank `webkit2gtk-4.1` WebViews on Wayland/Hyprland.
- **Tiling WM UX:** Degrade cleanly at narrow half- and quarter-screen widths
  (collapsible sidebar/inspector, no fixed window sizes or rigid min-width
  traps). Set `StartupWMClass=ghostless` in the `.desktop` entry so Hyprland
  rules and launchers (Walker/Rofi/Wofi) match the window cleanly.

### Concurrency between CLI and Studio

An agent may run CLI commands while the Studio is open on the same project.

- **No SQLite / no WAL:** ghostless stores local JSON and Markdown files (no
  database), so SQLite WAL / `busy_timeout` advice does not apply.
- **Existing foundations:** `atomic_write_text`/`atomic_write_json` (temp +
  `fsync` + `os.replace`, `lib/ghostless/io.py`), shared core path resolution,
  `receipt.json` + baseline SHA-256 validation (`sessions.py`), `notify` 8
  recursive watching with 250 ms debounce ignoring `.ghostless-tmp-*`/`.git`/
  `.swp`/`.tmp`/`~` (`editor/src/watcher.rs`), and the external-conflict banner
  (**Keep Mine**, **Reload from Disk**, **Compare**; `editor/src/ui/external_conflict.rs`).
- **Missing piece:** atomic rename prevents torn reads, not lost updates across
  concurrent read-modify-write cycles on `rules.json`, `checks.json`,
  `manifest.json`, or `sessions/<id>/`. Add OS advisory locks (`std::fs::File::lock`,
  stable since Rust 1.89) around multi-step writes in `ghostless-core` while
  `notify` refreshes the open Studio and surfaces conflicts on dirty tabs.
  Only the Studio half exists today (`crates/studio/src/recovery.rs` locks
  `GHOSTLESS_HOME/locks/<sha256>.lock` around its own mutations); the CLI and
  bridge never acquire those locks, so overlapping CLI/Studio writes can still
  silently drop one side's decision, exactly as in the Python engine.

### `editor/AGENTS.md` invariants and in-process IPC

- **Ranges, focus, IME, caches:** Keep non-prose ranges, hunks, and path
  protection in Rust; convert UTF-8/UTF-16 at one IPC boundary. Centralize focus
  restore around UI SDK `Dialog`/`createPopup` + `createFocusRecovery`; use
  `isComposing` in chrome inputs alongside CodeMirror IME. Key tab caches by
  `(voice_project, judge_epoch, section)` and `(generation, theme)`.
- **Protection, editability, workers, tests:** Enforce `is_protected_voice_path`,
  `is_contained_in`, and `(Write | Preview | Compare) × (editable | read-only |
  locked | voice-guide.md)` in Rust I/O as well as UI state. Separate serialized
  save/`Finish` lanes from cancellable judge/search/watch lanes; drop stale
  `(doc_id, generation)` replies; keep dirty buffers on save failure; fall back
  diverged mirrors to the local session copy. Replace `rune::Runtime` suites
  with Playwright flows + Rust I/O tests.
- **In-process IPC:** Call `ghostless-core` via `#[tauri::command]` with
  mtime-cached stats in `tauri::State`, push watcher/judge events via
  `Emitter::emit`, and stream search/updater progress via `tauri::ipc::Channel`.

## 7. Unified binary, CLI on PATH, and updates

### Single dual-mode binary dispatch

Ship **one binary** (`ghostless`) on macOS and Linux. Parse args with `clap` at
the top of `src-tauri/src/main.rs` **before** `tauri::Builder` (never use
`tauri-plugin-cli`):

- Any subcommand or flag (`init`, `build`, `judge`, `bridge`, `-h`/`--help`,
  `-V`/`--version`, ...) except the GUI-entry commands and flags below runs on stdio
  and calls `std::process::exit(code)` with no WebView or GTK init, running
  freely while the Studio is open.
- **No args always launches the GUI.** macOS LaunchServices, a Linux `.desktop`
  entry (`Exec=/home/<user>/.local/bin/ghostless`, no flags), and terminal
  launches behave identically. Help is `ghostless --help`.
- **Two approved GUI-entry commands (Frank, Dec 9, 2026):** `ghostless edit
  <draft>` and `ghostless sessions --open <id>` open the app window, as they do
  today (`docs/EDITOR.md`). In the clap-first flow, `main` parses args, then
  matches on the parsed subcommand: `Edit { .. }`, and `Sessions` when
  `--open` is set, skip the CLI exit and fall through to Tauri startup, passing
  the draft or session id to the Studio; `sessions` without `--open` stays a
  CLI command. Every other subcommand or flag runs as the CLI. `--project`
  applies to either mode. If the Studio is already open,
  `tauri-plugin-single-instance` focuses it and forwards the draft or session.
- **Editor launch flags open the GUI (Frank, Dec 9, 2026):** `--folder DIR`,
  `--draft FILE`, `--session ID`, and `--link-draft [FILE]` open the app
  window, for example `ghostless --folder ~/writing`. The top-level clap
  parser declares them as optional GUI-launch arguments alongside an optional
  subcommand, so one parse yields both. After parsing, `main` checks for a
  parsed subcommand first:
  - No subcommand and at least one of these flags: skip the CLI exit and start
    Tauri, handing the Studio a launch target built from their values (folder,
    draft, session id, linked draft), keeping today's editor rules: pass the
    draft once, exactly one of `--draft` or `--session`, and no mixing of
    workspace and session targets (`editor/src/session.rs`).
  - A CLI subcommand together with any of these flags (for example `ghostless
    judge --folder ~/writing`): a usage error printed to stderr, exit `2`,
    before Tauri starts. `--session` used as a CLI subcommand's own option
    (`finish --session`, `snapshot --session`) stays a CLI option.
  - The GUI-entry commands `edit <draft>` and `sessions --open <id>` take no
    editor launch flags today (`lib/ghostless/cli.py`), so combining them with
    one is the same usage error, exit `2`.
- Register [`tauri-plugin-single-instance`](https://v2.tauri.app/plugin/single-instance/)
  first in `tauri::Builder` (GUI path only) so a second GUI launch focuses the
  running window and forwards args.

**Agent skills rule and audit:** Agent skills must **always** pass an explicit
subcommand, never bare `ghostless` (bare invocation now opens a window). Audit
of `main` (not modified in this PR): **zero** bare `ghostless` invocations in
`skills/{ghostless-draft,ghostless-edit,ghostless-learn}/SKILL.md`,
`docs/AGENTS.md.snippet`, or `lib/ghostless/` subprocesses (`harness.py` runs
`install-skills --force`; `launch.py` forwards `"$@"`). `ghostless-edit`
intentionally cites `ghostless edit draft.md` for desktop editing. Only
`lib/ghostless/cli.py` prints help on empty `argv`, exercised by
`tests/{test_cli_gaps.py,test_docs_sync.py,test_updatecheck.py}` via `main([])`—switch
those to `--help` at cutover.

### CLI on PATH

| OS | Layout | Strategy |
| --- | --- | --- |
| macOS | `Ghostless.app/Contents/MacOS/ghostless` | Symlink `~/.local/bin/ghostless` (or `/usr/local/bin/ghostless`) to `Contents/MacOS/ghostless`; optional in-app **Install CLI in PATH** menu item for `.dmg` installs; Homebrew cask `binary "#{appdir}/Ghostless.app/Contents/MacOS/ghostless"` (`auto_updates true`). Updating `.app` updates GUI and CLI together. |
| Linux | `~/.local/bin/ghostless` + `~/.local/share/applications/ghostless.desktop` | Signed `.tar.gz` unpacked to `~/.local/bin/` + `.desktop` (`Exec=<home>/.local/bin/ghostless`, `StartupWMClass=ghostless`). Optional AUR `ghostless-bin` later installs `/usr/bin/ghostless` + `/usr/share/applications/ghostless.desktop`. |

### Auto-update, Linux tarball self-update, and signing

- **macOS (`tauri-plugin-updater` + `latest.json`):** Gate `tauri-plugin-updater`
  to `#[cfg(target_os = "macos")]`, set `bundle.createUpdaterArtifacts: true`
  and `plugins.updater.requireSignedVersion: true` (defaults to `false` in
  [`config.rs`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/config.rs)).
  `Update::install` verifies before writing (`v2.14.0+`) and swaps `.app`
  atomically via APFS `renamex_np` (`RENAME_SWAP`, preserving the prior app on
  failure since `v2.13.2`; [`updater.rs`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs)).
  Sign and notarize every public macOS build with Apple `Developer ID Application`
  + Hardened Runtime via **`notarytool`** (`APPLE_API_KEY`, `APPLE_API_ISSUER`,
  `APPLE_API_KEY_PATH`) and staple ([macOS Signing](https://v2.tauri.app/distribute/sign/macos/)).
  Do **not** rely on `xattr -cr` to clear quarantine—unsigned builds are not a
  distribution story.
- **Linux (home-folder `.tar.gz` + `ghostless update`; skip AppImage):** Drop
  `.deb`/`.rpm` and `pkexec`/askpass escalation. **Skip AppImage** to avoid FUSE
  v2/v3 failures and rolling-distro (Arch/Omarchy) glibc/Mesa/WebKitGTK
  mismatches. Ship a signed `.tar.gz` on GitHub Releases installed to
  `~/.local/bin/` (GUI requires system `webkit2gtk-4.1` + `gtk3`); `ghostless update`
  extracts to a sibling temp file, renames atomically, and refreshes embedded
  skills. Optional AUR `ghostless-bin` later with CI-generated real `sha256sums`—never
  `sha256sums=('SKIP')`.
- **Shared minisign verification across macOS GUI and Linux CLI (verified):**
  - *Signature format:* Tauri signs files with Ed25519 minisign (`minisign`
    crate) in [`updater_signature::sign_file`](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-cli/src/helpers/updater_signature.rs)
    and base64-encodes the `.sig` box. `--app-version <ver>` ([`signer/sign.rs`](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-cli/src/signer/sign.rs),
    automatic in `tauri build`) writes `timestamp:<unix>\tfile:<name>\tversion:<ver>`
    into the **trusted comment**, which minisign's global signature covers—binding
    the artifact to the release version and preventing manifest downgrade swaps.
  - *CLI verification without `tauri`:* Because `tauri-plugin-updater` depends on
    `tauri`, `ghostless update` verifies the exact same base64 pubkey and `.sig`
    using the zero-dependency **`minisign-verify` `0.3`** crate—the same crate
    [`tauri-plugin-updater` `2.14.1`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/Cargo.toml)
    uses ([`rust-minisign-verify`](https://github.com/jedisct1/rust-minisign-verify/blob/master/src/lib.rs))—plus
    `base64`: decode pubkey/signature, call `public_key.verify(&bytes, &sig, true)`
    (matching the plugin's own call, so legacy-mode signatures behave the same),
    then parse `version:` from `sig.trusted_comment()` and require exact semver
    match against `latest.json`'s `version`.
  - *Single `latest.json`:* [`RemoteReleaseInner::Static`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs)
    deserializes `platforms` as `HashMap<String, ReleaseManifestPlatform>`, and
    `Updater::get_urls` queries only `{os}-{arch}-{installer}` then `{os}-{arch}`.
    CI signs the Linux tarball with `tauri signer sign --app-version <ver>` using
    `TAURI_SIGNING_PRIVATE_KEY` and adds `linux-x86_64-tarball` (and
    `linux-aarch64-tarball` if built) to `latest.json`; macOS `tauri-plugin-updater`
    ignores those entries cleanly.
- **Reconciling `ghostless update`:** `ghostless update` already exists
  (`lib/ghostless/harness.py` `update()`), updating a global npm install or
  clean Git checkout and relinking skills (exiting `1` otherwise). **Reuse the
  name:** detect install source—self-update `~/.local/bin` Linux tarballs via
  `latest.json` + `minisign-verify` and refresh embedded skills; guide
  Homebrew/AUR installs to their package manager (or macOS in-app updater) while
  refreshing skills; keep checkout/npm transition support until `lib/` retires.
  Extend `doctor` to report install method, binary path, harnesses, and Linux
  `webkit2gtk-4.1`.
- **Installer guardrails:** Do not parse GitHub release JSON with `grep -oE`—read
  the fixed `latest.json` URL via `serde_json` or `jq`. Never `rm -rf` an
  existing `.app` before `mv` (swap atomically, as `renamex_np` does). Any
  `curl | sh` script is an optional verified bootstrapper only, never a
  substitute for signed DMG / Homebrew cask / signed `ghostless update`.

## 8. Data compatibility and privacy

- **Unchanged files (`SCHEMA.md`):** `manifest.json`, `voice-stats.json`,
  `voice-guide.md`, `voice-guide.paste.md`, `edits-summary.{json,md}`,
  `rules.json`, `checks.json`, `STYLE.md`, `AUDIENCE.md`, `gold/<slug>/meta.json`,
  `sessions/<id>/{session.json,before.md,after.md,notes.md,receipt.json}`,
  `stats/check-grades/<id>.json`, `~/.ghostless/{config.json,editor-state.json}`.
  Core invariants stay (`receipt.json` + `beforeSha256`, `rejected > retired >
  confirmed`, single-tab ownership of `(voice_project, session_id)` and writable
  `mirror_path`).
- **Parity pins:** All 7 file subschemas + bridge subschemas in
  `fixtures/contracts/contracts.schema.json` against `valid.json`, `invalid.json`,
  `session-ids.json`, plus corpus metrics, `EDITED_MAX_SHARE = 0.25`, spoken
  isolation, ban/tell/rule/check rules, `eval`, session IDs, finish idempotence,
  and exit codes.
- **Privacy promise (`README.md`):** Preserve all four opt-outs
  (`GHOSTLESS_NO_UPDATE=1`, `GHOSTLESS_UPDATE_CHECK=0`, home `config.json`
  `updateCheck:false`, `manifest.json` `updateCheck:false`), at most one daily
  release check with zero identifiers, explicit consent before downloading, one
  update mechanism, and zero telemetry.

## 9. Distribution: npm, PyPI, and skills

`v0.1.0` was never published on npm or PyPI, so no users need migration.

- **Primary:** GitHub Releases carrying notarized macOS DMG + signed `.app.tar.gz`,
  signed Linux `.tar.gz`, and shared `latest.json`; Homebrew cask on macOS
  (`auto_updates true`, `binary` stanza); optional AUR `ghostless-bin` later.
- **PyPI:** retired (no publish workflow; wheel lacked skills).
- **npm:** retired. Node is not needed to install or run Ghostless, so the
  launcher, staged `native/` binaries, and the npm publish workflow are gone
  (Decision #4). `package.json` remains only as the version and suite marker
  that `paths.rs`, `version_sync.rs`, and `release.yml` read.
- **`install-skills`:** embed `skills/*/SKILL.md` in the binary (no `suite-root`,
  npm, or checkout needed); copy skills (never symlink into versioned app paths);
  preserve `.ghostless-installed`, `installed.json`, `GHOSTLESS_SKILLS_DIR`,
  `reset` (`--yes` required non-interactively), `uninstall`, `doctor`; re-copy
  after updates. Existing harnesses work unchanged once `ghostless` is on `PATH`.

## 10. Phased milestones

| Phase | Scope | Effort | Exit criteria |
| --- | --- | --- | --- |
| **1a** | Golden harness | S | Frozen Python oracle capturing stdout, stderr, exit codes, and files for all commands and 14 bridge methods in CI. |
| **1b** | `ghostless-core` + `crates/cli` | L | All 22 functional modules (24 files) ported with compile-time no-`tauri`/no-`clap` core and atomic writes; CLI-side `File::lock` open (Section 6). Goldens and contracts pass on macOS + Linux. |
| **1c** | Rust CLI replaces Python | M | Unmodified Rune editor passes `tests/smoke_editor.py` against Rust bridge; embedded skills work; Node and Python no longer required. |
| **2a** | Tauri shell, UI SDK, CodeMirror 6 | XL | Full `docs/EDITOR.md` + `editor/AGENTS.md` parity; UI SDK behind `src/ui/` wrappers; CSP verified on WKWebView + WebKitGTK; Linux DMA-BUF guard + tiling layout; in-process IPC + watcher/conflicts; Playwright + Rust suites pass on macOS + Linux. |
| **2b** | Packaging, signing, updater | M | Dual-mode dispatch (no-arg GUI, `--help`, concurrent CLI) + `PATH` verified on macOS + Linux; Apple `notarytool`, macOS `tauri-plugin-updater` (`requireSignedVersion: true`, `renamex_np`), and Linux `ghostless update` (`minisign-verify` + shared `latest.json`) tested end to end. |
| **2c** | Retire Rune | S | Remove `editor/`, `wgpu-hal` patch, Rust `1.99.1` pin, and Rune CI. Update `README.md`, `AGENTS.md`, `docs/{EDITOR,RELEASE,CROSS_PLATFORM}.md`. |

## 11. Risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Python-to-Rust drift | Scores, receipts, or `editRate` shift silently. | Freeze 1a; port `SequenceMatcher`, half-to-even rounding, and MT19937 explicitly; gate 1b on exact parity. |
| Oracle rot | Parity measured against a moving target. | Pin Python commit + locked venv; never edit Python during the port. |
| UI SDK beta churn & CSP | Breaking prereleases or blocked `@layer ui-sdk` styles. | Exact version pin + lockfile, `src/ui/` wrappers, verify `app.security.csp` on WKWebView + WebKitGTK in 2a. |
| WebKitGTK / Wayland / Hyprland | Blank DMA-BUF views, missing `webkit2gtk-4.1`, cramped tiling. | `WEBKIT_DISABLE_DMABUF_RENDERER=1` if unset before GTK init; `doctor` check; responsive layout + `StartupWMClass=ghostless`. |
| Concurrent CLI + Studio writes | Lost updates on `rules.json`, `checks.json`, `manifest.json`, `sessions/`. | `std::fs::File::lock` around multi-step writes in `ghostless-core` + atomic rename + `notify` 8 conflict banner. |
| Bare `ghostless` in scripts/skills | Opens GUI instead of printing help. | Skills always pass subcommands (audited: zero bare calls); switch `main([])` tests to `--help`. |
| UTF-8 vs UTF-16 offsets | Non-ASCII underlines/finds/reverts misalign. | Single conversion boundary; Playwright + Rust tests for emoji, frontmatter, hidden Markdown. |
| WebView differences | WKWebView vs WebKitGTK shortcut/IME/font/scroll drift. | Minimal CSS/DOM, `isComposing` + CodeMirror IME tests, per-OS checks before 2b. |
| Signing delays or key loss | Gatekeeper warnings or broken updates. | Provision Apple Developer ID early; offline minisign backup; `requireSignedVersion: true` from v1. |
| Scope creep | UI redesign stalls port. | 2a is strict parity; new features wait until 2c. |

## 12. Decision log

| Decision | Choice | Rationale |
| --- | --- | --- |
| UI framework (round 2) | [UI SDK](https://ui-sdk.dev/) chrome + CodeMirror 6 surface | Framework-free accessible primitives + mature Markdown/diff editor; avoids hand-built Rune widgets. |
| Target platforms (round 3) | **Drop Windows;** macOS and Linux only | Deliberate scope cut eliminating a companion console binary, second OS signing stack, and third WebView. Existing product impact inventoried in Section 2 (unchanged in this PR). |
| Binary dispatch (round 3) | **Single dual-mode binary** on macOS and Linux | `clap` parses first and exits as CLI on any subcommand/flag; zero args always launches GUI (`ghostless --help` for help). |
| GUI-entry commands (Dec 9, 2026) | **Decided by Frank:** `ghostless edit` and `ghostless sessions --open` open the app window; every other subcommand or flag is CLI; no args opens the GUI | Keeps today's editor-launch commands working for writers and the `ghostless-edit` skill. |
| Editor launch flags (Dec 9, 2026) | **Decided by Frank:** `--folder`, `--draft`, `--session`, `--link-draft` open the app window with their values (e.g. `ghostless --folder ~/writing`); combined with a CLI subcommand they are a usage error, exit `2` | Same launch behavior as today's Rune editor. |
| Linux distribution (round 3) | **Home-folder `.tar.gz`** + `ghostless update`; **skip AppImage**; optional AUR `-bin` later | Drops `.deb`/`.rpm` `pkexec` escalation and avoids FUSE + rolling-distro glibc/Mesa/WebKitGTK issues; verifies minisign via shared `latest.json`. |
| Cargo layout (round 3) | **Small Cargo workspace** (`ghostless-core` + `crates/cli` + `src-tauri/`) | Compile-time enforcement of zero `tauri`/`clap` in core; headless Step 1 and Linux CLI builds need no WebKitGTK; compiles one dual-mode binary in Step 2. |
| Self-update command (round 3) | **Reuse `ghostless update`** | Extends existing subcommand for signed Linux tarballs while keeping managed-package guidance and embedded skill refreshes in one command. |
| Rust toolchain (round 3) | **Pinned stable via `rust-toolchain.toml`** (drop `1.99.1`) | `1.99.1` is a Rune snapshot artifact; milestone-bumped stable avoids both Rune lock-in and unpinned `@stable` CI drift. |

## 13. Open decisions for Frank

1. **UI SDK adapter:** vanilla TS (`@ui-sdk/core`/`@ui-sdk/web`, zero framework
   runtime) or one framework adapter (`@ui-sdk/react` on React 19, `@ui-sdk/svelte`,
   or `@ui-sdk/vue` 3.5+)?
2. **Linux `arm64` (`aarch64`):** ship `linux-x86_64` only initially, or build
   `linux-aarch64` alongside it for ARM Linux workstations and VMs?
3. **Bootstrap installer:** rely on signed DMG / Homebrew cask + direct tarball
   downloads, or also host a verified `curl | sh` bootstrapper (never `xattr -cr`
   or `rm -rf` before `mv`)?
4. **npm:** retire entirely, or keep a thin native-binary wrapper for
   `npm i -g ghostless` discovery? **Decided:** retired entirely — no npm
   package, no Node requirement.
5. **Apple Developer ID account:** confirm account and `$99/yr` budget for
   `notarytool` notarization before 2b?
6. **Seeded `eval`:** port MT19937 for identical splits, or accept one documented
   break in `eval` goldens?
7. **Retirement cadence:** delete `lib/ghostless/` at 1c and `editor/` at 2c, or
   keep one transition release?
8. **Minimum OS support:** which macOS (WKWebView) and Linux (WebKitGTK 4.1 /
   glibc, e.g. Ubuntu 22.04+ and current Arch/Omarchy) floors?
9. **Update check:** keep the existing npm-gated once-a-day release check, or
   replace it with one opt-in updater check shared by the macOS updater and
   Linux `ghostless update`? (Carried from round 2; privacy section says "one
   update mechanism" but does not choose which.)
