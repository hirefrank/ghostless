# Moving ghostless to Tauri v2

Planning document. No code, config, or tests change with this file. It judges the
move by total cost of ownership over time, not by the near-term build.

## 1. Summary and recommendation

Rewrite `ghostless` as a Tauri v2 app and CLI sharing one Rust core: the voice
engine in Rust, [UI SDK](https://ui-sdk.dev/) for app chrome, CodeMirror 6 for
the Markdown document surface, and signed automatic updates replacing Rune.
(Linux ships one binary. macOS keeps one app bundle but adds a second CLI
executable inside it, and Windows ships a companion console-subsystem
`ghostless.exe` in the same installer; see Section 7.)

Do it in two ordered steps:

1. **Rust core + CLI.** Port `lib/ghostless/` to a Rust core crate and CLI, using
   the current Python tests and fixtures as a frozen parity oracle. This removes
   Node and Python as user prerequisites while keeping `ghostless bridge`
   byte-compatible so the Rune editor keeps working during the transition.
2. **Tauri v2 shell + UI SDK + CodeMirror 6.** Call the Rust core in-process,
   rebuild the editor chrome with UI SDK and the document surface with CodeMirror
   6, add installers, signing, and the updater, then retire `editor/`.

The decisive saving is not Tauri itself. It is collapsing today's three-language
stack (Node launcher, Python engine, Rust editor) into Rust plus TypeScript, and
removing the requirement that users install Node and Python.

## 2. Current state

Facts below are from `main` (commit `fd8df9a`).

| Component | Paths | Verified details |
| --- | --- | --- |
| Voice engine | `lib/ghostless/` | 24 Python files, 392,531 bytes (~383 KiB). Pure stdlib at runtime (`pyproject.toml` has no runtime deps). |
| Launchers | `bin/ghostless`, `bin/ghostless.cjs` | Bash launcher finds Python 3.11+, sets `PYTHONPATH`, execs `python -m ghostless`. Node 18+ launcher `spawnSync`s `py -3`/`python`/`python3` on Windows (`python3`/`python` on POSIX). |
| Tests and gates | `tests/`, `scripts/check`, `.github/workflows/test.yml` | 26 `test_*.py` modules plus `smoke_editor.py` and `smoke_package.py` (28 Python files, 441,636 bytes), plus `run.cjs`/`run.sh`. `scripts/check` runs ruff, mypy, shellcheck, a 90% overall coverage gate, and a 75% per-module floor. CI covers Python 3.11–3.13. |
| Contracts | `SCHEMA.md`, `fixtures/contracts/` | JSON Schema Draft 2020-12 (`contracts.schema.json`, 85,309 bytes) for seven file formats plus bridge request/response/result subschemas. `valid.json`, `invalid.json`, and `session-ids.json` pin both runtimes. |
| Desktop editor | `editor/` | 57 Rust files, 766,557 bytes in `editor/src/` (1.1 MB dir incl. `Cargo.lock`). Pins Rune/`rune-kit` to rev `fa07f485dd52d8f66db317460566ef4dc4784821` and patches `wgpu-hal` from that rev for Windows DX12 (`editor/Cargo.toml`). Spawns `ghostless bridge` over NDJSON (`editor/src/bridge.rs`). |
| Packaging | `package.json`, `pyproject.toml`, `.github/workflows/` | npm tarball ships `bin/`, `lib/`, `skills/`, `docs/`, `fixtures/` (excluding `fixtures/contracts/**`), `setup`, and listed root docs. The editor is not in the tarball. The wheel ships the Python package and console script, with no PyPI publish workflow. |
| Release status | `docs/RELEASE.md` | `v0.1.0` is unpublished on npm and PyPI. `editor.yml` uploads per-OS binaries as workflow artifacts, not release assets. No installers, code signing, or updater. |
| Agent skills | `skills/*/SKILL.md` | Three skills (`ghostless-draft`, `ghostless-edit`, `ghostless-learn`) that shell out to `ghostless` and read `voice-guide.md` locally. |
| Network | `README.md`, `lib/ghostless/updatecheck.py` | Only an optional once-a-day GET of the public GitHub `releases/latest` endpoint. Sends no writing; fires only when `GHOSTLESS_LAUNCHER=npm`. |

The editor launch path is `ghostless edit draft.md` or
`ghostless sessions --open <id>` (`docs/EDITOR.md`), starting `ghostless-editor`
from the checkout, `PATH`, or `GHOSTLESS_EDITOR` (`lib/ghostless/launch.py`).
The editor finds `ghostless` on `PATH` or via `GHOSTLESS_CLI` (`editor/src/cli.rs`).

`ghostless bridge` has 14 methods: `ping`, `resolve_project`, `judge_text`,
`sessions_list`, `session_start`, `session_snapshot`, `session_finish`, `build`,
`rules_list`, `rules_decide`, `checks_list`, `checks_decide`, `save_note`,
`promote` (`SCHEMA.md`, `lib/ghostless/bridge.py`).

## 3. Total cost of ownership

| Cost driver | Today (Node + Python + Rune) | After (Rust + Tauri v2 + UI SDK + CodeMirror 6) |
| --- | --- | --- |
| User prerequisites | Node 18+, Python 3.11+, plus a separately built or downloaded editor binary (`docs/CROSS_PLATFORM.md`). | One signed installer. No language runtimes. |
| Install and launcher glue | npm prefix drift, `~/.local/bin/ghostless` stable launcher, `suite-root` indirection, Windows `.cmd` wrappers, separate checkout build. | OS bundles (DMG, NSIS/MSI, deb/rpm/AppImage) and one updater. |
| IPC and type duplication | Python `schema.py`, `contracts.schema.json`, Rust `serde` structs, and a subprocess NDJSON bridge. | One Rust domain crate shared by CLI and Tauri commands; generated TS types. |
| Editor upkeep | Hand-built Markdown decoration, scroll-anchor math, find/hunk/revert across `editor/src/ui/`, patched `wgpu-hal`, Linux Vulkan/Xvfb CI, Rust 1.99.1. | CodeMirror 6 supplies Markdown, search, diffs, and cursor behavior; UI SDK supplies accessible chrome; OS WebViews replace the GPU stack. |
| CI matrix | Python 3.11–3.13, Node 24, shellcheck, cargo, two smoke scripts. | Rust tests, web unit/Playwright tests, and Tauri bundle smoke tests. |

**Why Tauri likely wins over time**

- Rune is niche, unreleased, pinned, and needs a patched graphics crate (Section 4);
  every upgrade cuts across 57 Rust files.
- CodeMirror 6 (document surface) plus [UI SDK](https://ui-sdk.dev/) (framework-free
  accessible chrome behaviors and unstyled components) replaces hand-built Rune
  widgets with a stack coding agents write well.
- Tauri ships installers, signing hooks, and a signed updater across all three OSes.

**Costs to budget on the Tauri path**

- Exact engine-port parity before cutover (Section 5).
- UI SDK beta churn and CSP verification for runtime `@layer ui-sdk` styles;
  mitigate via exact pinning and a local `src/ui/` wrapper boundary (Section 6).
- WebView variance (WKWebView, WebView2, WebKitGTK) across layout, fonts, IME,
  CSP, and shortcuts.
- Test harness shift: Rune headless `--snap`/`--tree` (`tests/smoke_editor.py`)
  becomes Playwright plus Rust integration tests.
- Signing overhead: Apple `notarytool` notarization and Windows Authenticode
  (Artifact Signing or OV/EV cert) are required regardless of UI toolkit.

## 4. Rune project health

Checked live via the GitHub API on **2026-12-09**:

- Created `2026-10-22` (~7 weeks old), MIT licensed, default branch `dev`.
- **Zero releases and zero tags.** Installation requires a git revision.
- 10,071 stars, 478 forks, 15 contributors; commits concentrated in two authors
  (`Hona` 2,708; `kitlangton` 2,014), with `opencodejr[bot]` (164) and `thdxr` (108).
- Very active: pushed `2026-12-09T11:34Z`, HEAD `6a7cb4f`, PRs in the #4,960s.
- Pinned rev `fa07f48` is dated `2026-11-11` (~4 weeks behind HEAD).
- `editor.yml` notes three unmaintained-crate advisories (`RUSTSEC-2026-0370`,
  `-0371`, `-0372` for `zvariant`, `zvariant_derive`, `zbus_names`) from Rune's
  AccessKit stack, and pins Rust `1.99.1`.

**Takeaway:** Rune is innovative and fast-moving, not a low-maintenance
dependency. Staying on an unreleased pin means freezing with growing OS and
security drift or absorbing frequent breaking upgrades—favoring a move before
more editor features land on top of it.

## 5. Step 1: Python engine -> Rust core + CLI

Create a Cargo workspace with `ghostless-core` (pure library, no UI deps) and
`ghostless-cli` (`clap`). Keep the current module DAG and one-helper-per-job
rules enforced by `tests/test_architecture.py`.

### Module inventory

22 functional modules below plus `__init__` (`__version__`) and `__main__` (24 Python files total):

| Python modules (`lib/ghostless/`) | Responsibility | Rust target |
| --- | --- | --- |
| `io`, `schema`, `paths` | Atomic temp+fsync+rename writes, SHA-256, UTC time, typed models, project discovery (`--project` > `GHOSTLESS_PROJECT` > cwd walk > `defaultProject`), `GHOSTLESS_HOME`. | `ghostless-core::{io, schema, paths}` |
| `text`, `tells` | Non-prose Markdown stripping, word/sentence/paragraph measures, contraction/em-dash rules, AI-tell catalog, tidy-structure detectors. | `ghostless-core::{text, tells}` |
| `stats`, `project`, `build`, `guide`, `export` | Pools and weights, 25% `edited` cap, spoken layer, medians, signature phrases, stale-input detection, `init`/`migrate`/`save`, guide and paste export. | `ghostless-core::{stats, project, build, guide, export}` |
| `learn`, `rules`, `checks`, `sessions`, `judge`, `eval` | Token alignment, edit receipts, decisions (`rejected > retired > confirmed`), session lifecycle and baseline SHA-256, scoring/confidence, CV/holdout eval. | `ghostless-core::{learn, rules, checks, sessions, judge, eval}` |
| `cli`, `format`, `bridge`, `harness`, `launch`, `updatecheck` | Subcommands and exit codes, formatters, NDJSON bridge worker, skill install/update/doctor/reset, stable launcher and editor discovery, release check. | `ghostless-cli` + shared core modules |

### Parity strategy

Treat the Python tree as a **frozen oracle** at the cutover commit; do not "fix" Python while porting.

- **Golden corpus.** Run Python against `fixtures/sample-voice/`, `fixtures/contracts/`,
  and edge fixtures (CRLF, YAML frontmatter, HTML comments, fenced/inline code,
  non-ASCII prose, stale/corrupt JSON, ambiguous diff ties). Capture stdout,
  stderr, exit code, and every written file for every command (human and `--json`)
  and all 14 bridge methods.
- **Exact vs. normalized comparison.** Compare JSON files, `voice-guide.md`,
  `voice-guide.paste.md`, bridge framing (`{"id","ok","result|error"}`, compact
  separators, `ensure_ascii=false`, `NaN`/`Infinity` rejected), session ids,
  exit codes, and list ordering (`removedWords`, decision arrays) verbatim.
  Normalize only temp paths and wall-clock timestamps (`createdAt`, `finishedAt`,
  `generatedAt`, `savedAt`), with `1e-9` float tolerance only if formatting diverges.
- **Cross-runtime round trip.** Projects written by Python must be read, judged,
  and finished by Rust, and vice versa, for every schema file.

### Python-specific porting risks

| Risk | Source | Mitigation |
| --- | --- | --- |
| Regex dialect | `text.py` `INLINE_CODE` uses lookaround + `\1`; `SENTENCE_END`, `DECIMAL_RE`, `tells.py` use lookaround. | Rust `regex` lacks both; write small scanners, or use `fancy-regex` where awkward. |
| Unicode | `text.py` uses `str.casefold()`, Unicode `\w`/`\d`, `isalpha()`; `io.py` previews by scalar count. | Use a real casefold crate (not `to_lowercase`), `\p{L}`/`\p{N}`, `char::is_alphabetic()`, `chars().take()`. |
| Token alignment | `learn.py` `_align_tokens` uses `difflib.SequenceMatcher(..., autojunk=False)`. | Port `SequenceMatcher(autojunk=False)` semantics; Myers diff diverges on ties (`movedTokens`, `editRate`). |
| Numbers and JSON | Half-to-even `round()`, `1e+20` vs `1e20`, insertion-ordered JSON keys. | Implement half-to-even, canonicalize exponents, pin key order; compare rendered text. |
| Seeded eval | `eval.py` uses `random.Random(seed).sample` (MT19937). | Port MT19937 sampling or take one documented golden break (Decision #5). |
| Git & locking | `project.py`/`harness.py` exec `git` via argv; atomic writes lack inter-process locks. | Keep `Command::new("git")` (not `libgit2`); keep temp+`sync_all`+rename and add an advisory lock or app write queue around `rules.json`, `checks.json`, and `sessions/`. |

### CLI and bridge compatibility

- Keep all 20 voice commands (`init`, `migrate`, `build`, `judge`, `learn`,
  `promote`, `start`, `edit`, `finish`, `sessions`, `snapshot`, `save`, `export`,
  `rules`, `checks`, `eval`, `bridge`, `locate`, `use`, `which`) and maintenance
  commands (`install-skills`, `setup`, `update`, `doctor`, `agents`, `routing`,
  `reset`, `uninstall`, `-V`/`--version`).
- Keep exit codes: `0` success, `1` failed `judge`/`eval` threshold, `2` usage
  error, `ProjectError`, or `OSError` (`lib/ghostless/cli.py`).
- Keep `ghostless bridge` byte-identical so `editor/src/bridge.rs` and
  `tests/smoke_editor.py` pass unchanged against the Rust CLI.

### Transitional Python sidecar?

**No.** Bundling Python re-adds tens of megabytes, antivirus friction, and dual
signing only to delete it later. At ~383 KiB of stdlib-only Python with an
enforced DAG, a direct port is lower risk.

## 6. Step 2: Tauri v2 shell, UI SDK chrome, and CodeMirror 6

**Decided UI framework:** [UI SDK](https://ui-sdk.dev/) for application chrome
plus CodeMirror 6 for the Markdown document surface, bundled by Vite inside
Tauri v2, calling `ghostless-core` in-process and retiring `editor/`.

### Why UI SDK fits—and where it stops

- **What it is and ships:** Interaction behavior (keyboard nav, focus, selection,
  dismissal, popups, drag/drop, lists, trees, ARIA) lives once in framework-free
  `@ui-sdk/core` (zero runtime deps, Apache-2.0); per-framework adapters
  (`@ui-sdk/react`, `vue`, `svelte`, `solid`, `web`, `angular`) render it
  ([index](https://ui-sdk.dev/llms.txt), [README](https://github.com/vercel-labs/ui/blob/main/README.md)).
  It ships **both** 50+ composable behavior primitives and 50+ ready-made
  unstyled components ([launch post](https://ui-sdk.dev/docs/core/changelog/introducing-ui-sdk),
  [React components](https://ui-sdk.dev/docs/react/components)). Pure client-side
  DOM/TypeScript with no server or SSR; static Vite assets fit WKWebView,
  WebView2, and WebKitGTK. Ignore its optional agent/WebMCP bridge (`createAgent`).
- **Explicit split and text-editing story:** UI SDK ships **no** document or
  Markdown editor (`TokenInput` is a short mixed text/chip field). **UI SDK**
  owns app chrome (sidebar tree, tabs, menus, command palette, quick switcher,
  dialogs/modals, split-pane resize, toolbar, toasts, scroll areas) plus text
  helpers (`fuzzyScore`, `matchRanges`, `matchSegments`, `createTypeahead`,
  `isComposing`, `createFocusRecovery`; [Core text](https://ui-sdk.dev/docs/core/llms.txt)).
  **CodeMirror 6** owns the document surface. A small CodeMirror extension
  implementing `@ui-sdk/core`'s `@stable` [`TextEditorAdapter`](https://github.com/vercel-labs/ui/blob/main/packages/core/src/foundation/text/text-editor.ts)
  (`element`, `textBefore`, `selection`, `rectAt`, `replace`, `subscribe`,
  `composing`) connects them whenever `TriggerMenu` needs caret-anchored popups
  or undoable insertions.
- **Beta risk, adapter choice, and CSP:** Public beta under [Vercel beta terms](https://vercel.com/docs/release-phases/public-beta-agreement):
  `@ui-sdk/core` `0.1.0-beta.24` (published 2026-12-03; first publish 2026-11-12,
  21 prereleases in 21 days); [`vercel-labs/ui`](https://github.com/vercel-labs/ui)
  created 2026-10-26 (~8.8k stars, 319 forks, 188 open issues, pushed 2026-12-09).
  Pin exact versions (no `^`/`~`) + lockfile, upgrade on milestone cadence, and
  isolate all `@ui-sdk/*` imports behind local `src/ui/` wrappers. Pick one
  adapter (Decision #1): vanilla TS (`@ui-sdk/core`/`@ui-sdk/web`, zero framework
  runtime) vs. one adapter (`@ui-sdk/react` requires React 19; `vue` 3.5+;
  `solid` 2.0+; `svelte` imports `@ui-sdk/core/web.css`). UI SDK injects runtime
  structural CSS in `@layer ui-sdk`, which Tauri v2's [`app.security.csp`](https://v2.tauri.app/security/csp/)
  does not auto-nonce like static assets—wire `<meta property="csp-nonce">` or
  an explicit `style-src` and verify on all three WebViews early in 2a.

### Feature mapping

| Current feature (`docs/EDITOR.md`, `editor/src/`) | UI SDK + CodeMirror 6 equivalent |
| --- | --- |
| Sidebar tree, sessions, voice files (`workspace_tree.rs`, `ui/sidebar.rs`) | UI SDK `Tree` + `ScrollArea` fed by the ported Rust workspace scanner. |
| Tabs, toolbar, menus (`ui/{tabs,toolbar}.rs`) | UI SDK `Tabs`, `Toolbar`, and `Menu` (roving focus + ARIA). |
| Write canvas, Markdown decoration and shortcuts (`markdown_decor.rs`, `markdown_edit.rs`, `ui/canvas.rs`) | CodeMirror 6 with Markdown language, frontmatter/fence decorations, `Cmd/Ctrl+B/I/K`, and a `TextEditorAdapter` extension for `TriggerMenu`. |
| Preview (`ui/preview.rs`) | `markdown-it` + strict sanitizer in UI SDK `ScrollArea`, emitting source-range attrs for scroll/find sync. |
| Reference Split (`ui/reference.rs`) | UI SDK `Resizable` split pane with read-only CodeMirror or Preview (`before.md` or another file). |
| Compare, Split/Unified, hunk revert (`hunks.rs`, `ui/compare.rs`) | `@codemirror/merge` backed by Rust hunk/revert logic. |
| Voice Inspector and Voice Lens (`ui/inspector.rs`, `voice_lens.rs`) | Inspector panel from in-process judge call; CodeMirror `StateField` underlines on shared non-prose ranges. |
| Rules & Checks, Finish & Learn, conflicts, status bar, notifications (`ui/{voice_studio,finish_modal,external_conflict,status_bar,notifications}.rs`) | UI SDK `Dialog` modals and `Toast` notifications wired to Tauri commands (`rules_*`, `checks_*`, `session_finish`, `build`). |
| Find/replace, folder search, quick switcher, command palette (`ui/{find_bar,folder_search,quick_switcher,command_palette}.rs`) | `@codemirror/search` for active doc; Rust cancellable folder search; UI SDK `Dialog` + `Command` with `fuzzyScore`/`matchSegments`. |
| Autosave (1.5 s files, 800 ms sessions), blur/close flush, recovery, watcher (`state/autosave.rs`, `worker.rs`, `watcher.rs`) | Rust owns atomic writes, recovery, SHA-256 conflicts, `notify`. Flush via `getCurrentWindow().onFocusChanged` / `onCloseRequested` (and Rust `WindowEvent::CloseRequested`). |
| Focus mode, themes, fonts (`theme.rs`, `prefs.rs`) | CSS tokens (after `@layer ui-sdk;`) persisted in `~/.ghostless/editor-state.json`. |

### How `editor/AGENTS.md` invariants carry over

- **Ranges and eligibility:** Non-prose ranges, hunks, and path protection stay
  in Rust; preview anchor visibility and find targets share one TypeScript helper.
  Convert UTF-8 bytes and UTF-16 code units at one IPC boundary.
- **Focus return, IME, and caches:** Wrap UI SDK `Dialog`/`createPopup` dismissal
  and `createFocusRecovery` in one focus-restore helper targeting the active
  pane (`Write`, `Preview`, `Compare`). Use `@ui-sdk/core` `isComposing` (handles
  WebKit/Safari keyCode 229) in chrome inputs alongside CodeMirror IME handling.
  Key tab caches by `(voice_project, judge_epoch, section)` and `(generation, theme)`.
- **File protection and editability:** Reuse `is_protected_voice_path` and
  `is_contained_in` at both UI dispatch and Rust I/O (including Quick Switcher,
  session links, `--draft`, symlinks). Enforce `(Write | Preview | Compare) ×
  (editable | read-only | locked | voice-guide.md)` in state and Rust write
  handlers, never only via UI SDK `disabled` props.
- **Worker isolation and fail-safe lifecycle:** Keep saves/`Finish` on a
  serialized write lane separate from cancellable judge/search/watch lanes;
  drop stale `(doc_id, generation)` replies. Preserve dirty buffers on write
  failure with visible status-bar error and retry; fall back linked mirrors to
  the local session copy on containment or baseline SHA-256 divergence.
- **End-to-end tests:** Replace `rune::Runtime` suites with Playwright flows
  (`edit -> switch view -> open/dismiss`) covering frontmatter, hidden Markdown,
  emoji, and focus assertions, plus Rust I/O/protection/mirror tests.

### In-process IPC

Replace the bridge subprocess with `#[tauri::command]` handlers over
`ghostless-core`, keeping mtime-cached stats in `tauri::State`. Push watcher
batches and judge completions via Tauri events (`Emitter::emit`) and stream
folder search/updater progress via `tauri::ipc::Channel`. Keep `ghostless bridge`
in the CLI for scripts and the Step 1 transition.

## 7. Unified binary, CLI on PATH, updates

### CLI and GUI dispatch

Inspect `std::env::args()` **before** starting Tauri or plugins (so CLI commands
run freely while the Studio is open):

- Known subcommands (`init`, `build`, `judge`, `bridge`, `-V`/`--version`,
  `-h`/`--help`, ...) run on stdio and exit `0`/`1`/`2` with no WebView.
- Editor flags (`--gui`, `--folder`, `--draft`, `--session`, `--link-draft`)
  start the Studio; `--project` applies to whichever mode is selected.
  `ghostless edit` and `ghostless sessions --open` start or focus the Studio.
- **Bare zero-arg dispatch:** Bare `ghostless` on a TTY **or** with piped stdio
  (`ghostless </dev/null | cat`) must print help and exit `0`. Make desktop
  launches explicit: Linux `.desktop` files and Windows Start Menu shortcuts
  pass `--gui`. On macOS a bundle is always opened by LaunchServices, and there
  is no argument that tells a Finder launch apart from a terminal launch of the
  same executable. So the plan is two executables built from the same code in
  one bundle: `Contents/MacOS/Ghostless` (the app, opens the Studio when run
  with no arguments) and `Contents/MacOS/ghostless-cli` (the CLI, prints help).
  The names must differ by more than letter case, because the default macOS
  file system treats `Ghostless` and `ghostless` as the same file. The `PATH`
  symlink and the Homebrew cask point at `ghostless-cli`, installed on `PATH`
  as `ghostless`. Validate this in 2b.
- In GUI mode only, register [`tauri-plugin-single-instance`](https://v2.tauri.app/plugin/single-instance/)
  first in `tauri::Builder` so a second GUI launch forwards args and focuses the
  existing window. Test four cases per OS: bare TTY help, bare piped help,
  desktop launch opens Studio, and CLI subcommands run while Studio is open.

### CLI on PATH

| OS | Layout | Strategy |
| --- | --- | --- |
| macOS | `Ghostless.app/Contents/MacOS/Ghostless` (app) + `Contents/MacOS/ghostless-cli` (CLI) | Homebrew cask `binary` stanza pointing at `ghostless-cli`, in-app **Install Command Line Tool** symlink (`~/.local/bin` or `/usr/local/bin`), or `.pkg` postinstall. |
| Linux | `.deb`/`.rpm` install `/usr/bin/ghostless`; AppImage is portable | Packages land on `PATH`; AppImage offers a menu action to symlink into `~/.local/bin`. |
| Windows | GUI `ghostless-studio.exe` (`windows_subsystem = "windows"`) + console `ghostless.exe` in one bundle | Tauri's default NSIS/MSI installers do **not** edit `PATH`; add/remove `$INSTDIR` on user `PATH` via NSIS `installerHooks` ([Windows Installer docs](https://v2.tauri.app/distribute/windows-installer/)) and/or a WiX `<Environment>` fragment. |

On Windows, a GUI app's `main.rs` uses the standard Tauri template attribute
`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]` so launching
the Studio does not flash a console window. `AttachConsole(ATTACH_PARENT_PROCESS)`
is **not** viable for a CLI: `cmd.exe` returns to the prompt immediately without
waiting, drops real exit codes (`1` on failed `judge`/`eval`, `2` on errors), and
breaks redirected pipes. Ship a companion console-subsystem `ghostless.exe`
(linking `ghostless-core` or forwarding GUI flags to `ghostless-studio.exe`) in
the same installer bundle.

### Auto-update and signing

- **Linux `.deb`/`.rpm`/AppImage support:** `tauri-plugin-updater` supports
  `.deb` since **`v2.1.0`** (PR #1991) and `.rpm` plus all desktop bundle types
  since **`v2.10.0`** (PR #2624), alongside AppImage, NSIS/MSI, and macOS
  `.app.tar.gz` ([CHANGELOG](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/CHANGELOG.md),
  [`updater.rs`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs)).
  The [Tauri updater docs page](https://v2.tauri.app/plugin/updater/) still only
  lists AppImage in its Linux snippet and lags the code.
- **Bundler, signing, and manifest:** Set `bundle.createUpdaterArtifacts: true`
  (not `"v1Compatible"`; [`tauri-bundler/src/bundle.rs`](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle.rs)
  warns `.deb`/`.rpm` bundles require the v2 updater) and keep binary patching on
  (no `--no-binary-patching`) so `tauri-bundler` patches `__TAURI_BUNDLE_TYPE_VAR_UNK`
  with `__TAURI_BUNDLE_TYPE_VAR_DEB`, `..._RPM`, `..._APP`, `..._NSS`, `..._MSI`
  (and `..._PAC` for Pacman). [`tauri-cli/src/bundle.rs`](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-cli/src/bundle.rs)
  (`sign_updaters`) calls `updater_signature::sign_file(&secret_key, path, Some(settings.version_string()))`
  on all six updater targets, binding the app version into each Ed25519 minisign
  signature (a payload signed without it is rejected as `MissingSignedVersion`;
  `--app-version` is the corresponding `tauri signer sign` flag). Serve static
  `latest.json` on GitHub Releases with per-bundle keys `{os}-{arch}-{bundle_type}`
  (e.g., `linux-x86_64-deb`, `linux-x86_64-rpm`, `linux-x86_64-appimage`,
  `windows-x86_64-nsis`, `windows-x86_64-msi`, `darwin-aarch64-app`), which
  `Updater::get_urls` checks before `{os}-{arch}`
  ([`updater.rs`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs)).
  `Update::install` verifies signatures before writing (`v2.14.0+`).
- **Per-OS install mechanics & caveats:**
  - *Linux:* `install_inner` runs `dpkg -i` (`.deb`), `rpm -U` (`.rpm`), or
    AppImage swap. `.deb`/`.rpm` escalation tries `pkexec`, then `zenity`/
    `kdialog` password prompt + `sudo -S`, then terminal `sudo` (`try_install_with_privileges`
    in [`updater.rs`](https://github.com/tauri-apps/plugins-workspace/blob/v2/plugins/updater/src/updater.rs)):
    minimal desktops without polkit or GUI askpass fail headless `sudo`, and
    `dpkg -i`/`rpm -U` do not fetch new repo deps. **Pacman** (`.pkg.tar.*`,
    mapped to `None` in `installer_for_bundle_type`) and distro-repo/Flatpak
    installs are unsupported—show a manual release link on failure or unsupported formats.
  - *macOS:* Extracts `.app.tar.gz` and atomically swaps `.app` via APFS
    `renamex_np` (preserving the prior app on failure since `v2.13.2`), then relaunches.
  - *Windows:* Runs signed NSIS `-setup.exe` or `.msi` directly (v2 format,
    `passive` mode) via `ShellExecuteW` and **exits immediately** (`std::process::exit(0)`),
    so flush dirty tabs in `on_before_exit`. Both GUI and console binaries update together.
- **Signing identities:** (1) Apple `Developer ID Application` cert + Hardened
  Runtime, notarized via **`notarytool`** (`APPLE_API_KEY`/`APPLE_API_ISSUER`/
  `APPLE_API_KEY_PATH`) and stapled ([macOS Signing](https://v2.tauri.app/distribute/sign/macos/));
  (2) Windows Authenticode via Microsoft [Artifact Signing](https://learn.microsoft.com/en-us/azure/artifact-signing/overview)
  (formerly Azure Trusted Signing) or HSM-backed OV/EV cert via `signtool.exe` /
  `bundle.windows.signCommand` ([Windows Signing](https://v2.tauri.app/distribute/sign/windows/));
  (3) Tauri Ed25519 minisign keypair (`TAURI_SIGNING_PRIVATE_KEY` in CI + offline backup).

## 8. Data compatibility and privacy

### Files that must not change

Every path in `SCHEMA.md` stays compatible with no migration: `manifest.json`,
`voice-stats.json`, `voice-guide.md`, `voice-guide.paste.md`,
`edits-summary.{json,md}`, `rules.json`, `checks.json`, `STYLE.md`,
`AUDIENCE.md`, `gold/<slug>/meta.json`,
`sessions/<id>/{session.json,before.md,after.md,notes.md,receipt.json}`,
`stats/check-grades/<id>.json`, and `~/.ghostless/{config.json,editor-state.json}`.

Core invariants stay: `receipt.json` is the authority for a finished session and
validates `beforeSha256` before mutation; decisions rank `rejected > retired >
confirmed`; one tab owns each `(voice_project, session_id)` and writable `mirror_path`.

### What parity tests pin

- All seven file subschemas plus `BridgeRequest`, `BridgeResponse`, and each
  `<method>Result` in `fixtures/contracts/contracts.schema.json`, against
  `valid.json`, `invalid.json`, and `session-ids.json`.
- Corpus metrics, tier weights, `EDITED_MAX_SHARE = 0.25`, spoken-layer
  isolation, ban lists, structural tells, `goldVoiceMinimum`, `diff_texts`
  receipts, rule/check mining, check-grade fingerprints, `eval` output, session
  id generation (`YYYY-MM-DD[-section][-N]`), finish idempotence, and exit codes.

### Privacy promise

`README.md` says the only network call is the optional once-a-day release check,
sending no writing. Keep that literally true: preserve all four opt-outs
(`GHOSTLESS_NO_UPDATE=1`, `GHOSTLESS_UPDATE_CHECK=0`, home `config.json`
`updateCheck:false`, `manifest.json` `updateCheck:false`), check at most once a
day with no identifiers, require explicit consent before downloading an update,
use one update mechanism (not two), and ship zero telemetry or crash beacons.

## 9. Distribution: npm, PyPI, and skills

`v0.1.0` is unpublished on both registries, so no installed users need migration.

- **Primary:** signed GitHub Releases with Tauri bundles (macOS DMG + `.app.tar.gz`,
  Windows NSIS/MSI, Linux deb/rpm/AppImage), plus a Homebrew cask.
- **PyPI:** retire after Step 1 (no publish workflow today; wheel lacks skills).
- **npm:** retire by default to drop Node from the matrix, or ship only a thin
  native-binary wrapper for `npm i -g ghostless` discovery (never Python).
- **`install-skills`:** embed `skills/*/SKILL.md` as binary resources so no
  suite root (`paths._is_suite`: `package.json`, `bin/ghostless`, `skills/`),
  npm, or checkout is needed. Copy skills (never symlink into versioned app
  paths), keep `.ghostless-installed`, `~/.ghostless/installed.json`,
  `GHOSTLESS_SKILLS_DIR`, `reset`, `uninstall`, and `doctor`, and re-copy after updates.
- **Harnesses:** once `ghostless` is on `PATH`, Claude Code, Cursor, Codex,
  OpenCode, Pi, Gemini CLI, Hermes, and Muse work unchanged; `doctor` reports
  the binary path and detected harnesses.

## 10. Phased milestones

| Phase | Scope | Effort | Exit criteria |
| --- | --- | --- | --- |
| **1a** | Golden harness | S | Frozen Python oracle at cutover commit capturing stdout, stderr, exit code, and files for all commands and 14 bridge methods with documented normalization; runs in CI. |
| **1b** | Port to `ghostless-core` + `ghostless-cli` | L | All 22 functional modules (24 Python files) ported with clean DAG and atomic writes. Goldens and contract tests pass on macOS, Linux, Windows (incl. Unicode and diff ties). |
| **1c** | Rust CLI replaces Python | M | Unmodified Rune editor passes `tests/smoke_editor.py` against the Rust bridge; `install-skills` serves embedded skills; Node and Python no longer required. |
| **2a** | Tauri shell, UI SDK chrome, CodeMirror 6 parity | XL | Every `docs/EDITOR.md` feature works; `editor/AGENTS.md` invariants tested; UI SDK pinned behind `src/ui/` wrappers with CSP verified on all three WebViews; in-process IPC; Playwright + Rust suites pass on all OSes. |
| **2b** | Installers, signing, updater | M | CLI/GUI dispatch (incl. piped help, desktop launch, Windows console pipes/exit codes) and `PATH` install (NSIS hooks/WiX) verified per OS. `notarytool`, Artifact Signing/Authenticode, and signed `tauri-plugin-updater` tested end to end on `.app.tar.gz`, NSIS/MSI (`on_before_exit` flush), and Linux AppImage/`.deb`/`.rpm`. |
| **2c** | Retire Rune | S | Remove `editor/`, `wgpu-hal` patch, Rust pin, and Rune CI. Update `README.md`, `AGENTS.md`, `EDITOR.md`, `RELEASE.md`, and `CROSS_PLATFORM.md`. |

## 11. Risks and mitigations

| Risk | Impact | Mitigation |
| --- | --- | --- |
| Python-to-Rust drift | Scores, receipts, and `editRate` shift silently. | Freeze 1a first; port `SequenceMatcher`, half-to-even rounding, and MT19937 explicitly; gate 1b on exact parity. |
| Oracle rot | Parity measured against a moving target. | Record Python commit + locked venv/container; never edit Python during the port. |
| UI SDK beta churn & CSP | Breaking prereleases or blocked `@layer ui-sdk` runtime styles. | Pin exact version + lockfile, milestone-cadence upgrades, `src/ui/` wrapper boundary, verify `app.security.csp` on all WebViews in 2a. |
| Windows console behavior | GUI-subsystem exe drops `cmd.exe` wait, pipes, and exit codes. | Companion console-subsystem `ghostless.exe` on `PATH` in the same bundle; test pipes, redirects, and exit codes `0`/`1`/`2`. |
| Linux `.deb`/`.rpm` updater escalation | Missing polkit/askpass fails headless `sudo`; `dpkg -i`/`rpm -U` skip new repo deps; Pacman unsupported. | Test `.deb`/`.rpm`/AppImage upgrades on Ubuntu/Fedora in 2b; avoid adding distro deps; link GitHub Releases on failure or unsupported formats. |
| UTF-8 vs UTF-16 offsets | Underlines, finds, and reverts corrupt non-ASCII text. | One conversion boundary; Playwright + Rust tests for emoji, frontmatter, hidden Markdown. |
| WebView differences | Shortcut, IME, font, or scroll regressions. | Minimal CSS/DOM, `@ui-sdk/core` `isComposing` + CodeMirror IME tests, per-OS checks before 2b. |
| Signing delays or key loss | Gatekeeper/SmartScreen warnings or broken updates. | Provision accounts early; offline minisign backup; sign in CI from the first bundle. |
| Scope creep | UI redesign stalls the port. | 2a is strict parity; new features wait until 2c. |

## 12. Open decisions for Frank

Decided by Frank (2026-12-09): **UI framework** is UI SDK for the app chrome,
paired with CodeMirror 6 for the document surface.

Recommended, needs Frank's OK: **Windows CLI** as a companion console-subsystem
`ghostless.exe` in the same installer, because `cmd.exe` does not wait for a
GUI-subsystem binary and so loses exit codes.

1. **UI SDK adapter:** vanilla TS (`@ui-sdk/core` / `@ui-sdk/web`, zero framework
   runtime) or one framework adapter (`@ui-sdk/react` on React 19, `@ui-sdk/svelte`,
   or `@ui-sdk/vue` 3.5+)?
2. **npm:** retire entirely, or keep a thin native-binary wrapper for discovery?
3. **Signing:** Apple Developer ID (`notarytool`) and Windows Authenticode
   (Microsoft Artifact Signing vs. HSM-backed OV/EV cert) — confirm accounts and
   budget before 2b?
4. **Linux `.deb`/`.rpm` updates:** enable in-app `tauri-plugin-updater`
   (`pkexec`/askpass) alongside AppImage, or restrict auto-update to AppImage
   and leave `.deb`/`.rpm` to manual/repo upgrades?
5. **Seeded eval:** port MT19937 for identical splits, or accept one documented
   break in `eval` goldens?
6. **Retirement cadence:** delete `lib/ghostless/` at 1c and `editor/` at 2c, or
   keep one transition release?
7. **Update check:** keep the existing npm-gated release check, or replace it
   entirely with a single opt-in updater check?
8. **Minimum OS support:** which macOS, Windows, and Linux versions (WKWebView,
   WebView2, WebKitGTK floor), and is the WebView2 bootstrapper acceptable for
   older Windows?
