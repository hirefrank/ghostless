# Ghostless Writing Studio

Ghostless Writing Studio is the desktop editor for Ghostless. It ships inside the
dual-mode `ghostless` binary: a Tauri v2 shell (`src-tauri/`), a headless Rust
backend (`crates/studio/`), and a TypeScript frontend (`app/`). It uses the same
[edit-session files](../SCHEMA.md#edit-sessions) as the terminal workflow.

The macOS build ships the Studio inside `Ghostless.app`. The Linux tarball and a
checkout build of `ghostless-cmd` are CLI only, so building the Studio yourself
starts from a Git checkout.

## Build and launch

Requirements: the Rust toolchain pinned in `rust-toolchain.toml`, Node 24 with
pnpm 12.23, and on Linux the WebKitGTK 4.1 and GTK 3 development packages. A
voice project is optional; create one with `ghostless init /path/to/writing/voice`.

```bash
pnpm --dir app install --frozen-lockfile
pnpm --dir app build
cargo build -p ghostless-app --release
target/release/ghostless
target/release/ghostless --folder /path/to/writing
```

The binary is dual-mode: any subcommand or flag runs headlessly on stdio and
exits before GTK/WebView initialization. No arguments opens the Studio. These
also open it:

```bash
ghostless edit draft.md
ghostless sessions --open <id>
target/release/ghostless --draft /path/to/draft.md
target/release/ghostless --session <id>
```

A workspace can be any writing folder. The Studio searches it and its ancestors
for `manifest.json` or `voice/manifest.json` and attaches the first voice project
it finds. `--project` attaches a specific project. For `--draft` and `--session`,
project resolution checks `--project`, `GHOSTLESS_PROJECT`, the current
directory, then the default set by `ghostless use`. `--link-draft` links a
standalone draft into the workspace. Preferences, workspace links, and recovery
copies live under `GHOSTLESS_HOME` or `~/.ghostless/`.

## Write and review

- **Sidebar** shows the folder tree, open edit sessions, and voice files. The
  quick switcher opens a file or session, and workspace search finds text across
  files.
- **Write** edits styled Markdown source. **Preview** renders it through a strict
  sanitizer. **Reference Split** can hold another file or the session original
  beside the draft. **Compare** shows a session's changes in Split or Unified
  layout, with individual hunk reverts for editable sessions.
- **Voice Inspector** shows a live mechanical score, tells, checks, notes,
  references, and outline. **Voice Lens** underlines flagged passages in Write.
  The inspector and the placeholder shortcut jump to the source. `STYLE.md` and
  `AUDIENCE.md` hold editorial guidance and reader context.

Autosave runs in Rust: workspace files after about 1.5 seconds, session edits
and notes after about 800 milliseconds. Switching tabs, losing window focus, or
closing flushes pending saves. Save Now flushes immediately, and **Auto-save
files** in View Settings turns workspace autosave off. Each tab keeps its own
undo history. Protected corpus, learned examples, immutable session metadata, and
generated guides open read-only.

The Studio watches the workspace and the attached voice project. External changes
refresh the tree and voice data. A clean open file reloads and offers
**Compare**. A dirty file offers **Keep Mine**, **Reload from Disk**, or
**Compare**. Keep Mine acknowledges the observed change so the next save can
replace that copy. Reload from Disk takes the external version. Compare leaves
both versions available for review.

## Edit sessions

Start a session with `ghostless edit draft.md` (or `ghostless start` to capture it
without a window). The Studio opens the session, freezes the original as
`before.md`, and mirrors saves to `sessions/<id>/after.md`. When the linked file
changes externally or moves out of reach, the Studio keeps saving into the local
session copy while you resolve the link.

**Finish** saves pending work, then opens **Finish & Learn**. Review the edit
summary, jump to any remaining `[WRITER: ...]` placeholders, edit session notes,
and optionally enter a yes/no check that quotes a changed phrase. A writer-first
final lands in gold. An AI-first final lands in the edited tier unless you choose
**Promote to gold**. Finishing writes a receipt and archives the session as
read-only. Use the Sessions sidebar or `ghostless sessions --open <id>` to reopen
one; the Studio offers recovery from its local copy if a prior quit left changes
unsaved.

## Voice rules and checks

Open **Rules & Checks** from the Voice section in the sidebar. Its badge counts
rule hypotheses and pending checks. Review supporting edits, choose a section or
**All sections**, and confirm, reject, or retire items. Rebuild the voice guide
after a decision to apply it. Decisions stay in the project's tracked `rules.json`
and `checks.json` files, with `rejected` taking precedence over `retired`, then
`confirmed`.

## Keyboard shortcuts

Use Cmd on macOS and Ctrl on Linux. Open **View Settings (`Aa`)** or the
**Command Palette** for the theme (`System`, `Light`, `Dark`, `Paper`), prose
font, font size, column width, Auto-save, Spellcheck, Show all files, and Focus
Mode.

| Shortcut | Action |
| --- | --- |
| Cmd/Ctrl+S | Save Now |
| Cmd/Ctrl+Shift+B | Toggle sidebar |
| Cmd/Ctrl+J | Toggle Voice Inspector |
| Cmd/Ctrl+\ | Toggle Reference Split |
| Cmd/Ctrl+Shift+V | Toggle Markdown Preview |
| Cmd/Ctrl+D | Toggle Compare |
| Cmd/Ctrl+L | Toggle Voice Lens |
| F8 or Cmd/Ctrl+Shift+. | Jump to the next placeholder |
| Cmd/Ctrl+F | Find in the active document |
| Cmd/Ctrl+H | Find and replace |
| Cmd/Ctrl+Shift+F | Search in Workspace |
| Cmd/Ctrl+P | Quick switcher |
| Cmd/Ctrl+Shift+P | Command Palette |
| F11 or Cmd/Ctrl+Shift+Enter | Toggle Focus Mode |
| Cmd/Ctrl+B / Cmd/Ctrl+I / Cmd/Ctrl+K | Bold / italic / insert link in Write |
| Cmd/Ctrl+= / Cmd/Ctrl+- / Cmd/Ctrl+0 | Increase / decrease / reset font size |

Text, settings, and edit evidence stay on the local filesystem. The Studio links
the Rust voice core in-process; it does not spawn a separate bridge process or
make release-check requests.

## Remaining Studio work

The Tauri migration is tracked in
[docs/TAURI_PLAN.md](TAURI_PLAN.md) and
[docs/TAURI_PROGRESS.md](TAURI_PROGRESS.md). Remaining work:

- Welcome screen and native file/folder dialogs (Open Folder, Open File, New
  File, rename/delete, recent workspaces).
- In-app session tracking from an open draft, plus **Save Final Copy As…** for
  standalone sessions.
- Tab-navigation shortcuts and full tab/link restoration.
- Single-instance launch forwarding.
- Live WebView CSP verification and a Playwright end-to-end suite.
- Signed macOS and Linux distribution packages and the in-app updater.
