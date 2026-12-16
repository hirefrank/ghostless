# Changelog

## Unreleased

- Retired the Python engine (`lib/ghostless/`), its PyPI wheel, tests, and gates. `bin/ghostless` runs the native Rust binary only and prints a clear error when none is installed.
- Retired the npm install path. Ghostless was never published to npm, so `bin/ghostless.cjs`, `native/`, `.npmignore`, `scripts/stage_native.sh`, the `native`, `package`, and `publish` workflows, and the npm package smoke test are removed, and Node is no longer needed to install or run Ghostless. Install from GitHub Releases (macOS DMG / app tarball, Linux tarball) or build from a checkout; a Homebrew cask is planned. `package.json` stays as the version and suite marker that the CLI, the version-sync test, and the release workflow read.
- Retired the Rune editor and its CI workflow. The Tauri-based Writing Studio is the desktop editor, built from a checkout.
- Writing Studio opens folders with a sidebar, styled Markdown canvas, reference split, and live Voice Inspector. A nested `voice/` project attaches automatically.
- Workspace drafts can auto-save, track edit sessions in place, and show external changes with Compare or conflict resolution without discarding unsaved edits.
- Finish & Learn previews edits, flags placeholders, captures notes and optional checks, and can rebuild the guide or promote an AI-first final.
- Rules & Checks brings voice review into the editor. The Command Palette opens with Cmd/Ctrl+Shift+P.
- Python 3 is now needed only for release tooling (`scripts/build_release_manifest.py` and its tests); the CLI and Studio are Rust, and the checkout launcher is Bash.

## v0.1.0 — 2026-11-23

- The README leads with a checkout install while v0.1 is unpublished. `install-skills` writes a version-independent `ghostless` launcher that names a missing suite after a Node upgrade and will not replace a command it did not install.
- `ghostless edit DRAFT` starts a session and opens the desktop editor. `ghostless start` only captures the session. `ghostless sessions --open ID` reopens one.
- For draft and session launches, the desktop editor resolves the voice project like the CLI (`--project`, `GHOSTLESS_PROJECT`, the current directory, `defaultProject`). Workspace launches search the folder and its ancestors, or use an explicit `--project`.
- `ghostless doctor` reports the stable launcher, a version-scoped Node install, and whether the editor is built.
- `init`, `build`, `judge`, `learn`, `export`, `install-skills`, and `update`.
- Weighted corpus: gold 3, silver 1, bronze 0.5, with bronze becoming format-only once gold reaches a configurable count.
- Spoken transcripts count only toward sentence length, contractions, first-person I, and And/But/So openers.
- `learn` stores a before/after pair as gold or edited by provenance and records what the edit changed, with sequence-aware token alignment, structural changes, and cached diff summaries (`diffVersion` + SHA-256).
- Thin skills for drafting, editing, and capturing edits, installed into detected harnesses with ownership tracking and cross-platform Windows/POSIX support.
- Once-a-day release check that sends no writing. Off with `GHOSTLESS_NO_UPDATE=1` or `updateCheck: false`.
- npm package name is the unscoped `ghostless`. The GitHub repo stays `hirefrank/ghostless`.
- Tightened npm tarball and Python wheel packaging boundaries (`tests/` excluded from npm; wheel installs report status cleanly in `ghostless doctor`).
- A yes/no check saved from an edit, for a judgment the mechanical score cannot see. It stays inactive until `ghostless checks confirm`, and a rejected check is not brought back by a later edit. `ghostless eval` grades confirmed checks as passes over checks when the draft skill or the voice guide changes, in a fresh grade session, and leaves the mechanical score as it is.
- `ghostless eval` supports leave-one-out cross-validation (`--cv`, automatic for 3–30 pairs) and uncontaminated `holdouts/` scoring.
- Optional `STYLE.md` and `AUDIENCE.md` files state what a piece must prove and who reads it; `build` folds both into the guide (and the paste export) without measuring them.
- `ghostless save --style/--audience` appends a dated editorial rule to the right file; saving the same rule on the same day is a no-op.
- `ghostless start`/`finish`/`sessions`/`snapshot` capture an immutable draft, a recoverable working copy, optional notes, and an edit receipt in `sessions/<id>/`. Finish learns the pair into `gold/` once and is idempotent; the id follows the `learn` slug (`YYYY-MM-DD[-section][-N]`).
- A native Rune desktop editor in `editor/` shows the original beside the working copy, a word-level diff, and notes over the same session format, with non-blocking autosave/finish, dynamic working-pane sizing, and unsaved close flushing.
- The voice directory is a voice-data Git repository: `init` writes ignore rules that track selected writing, finished edit pairs, sessions, and holdouts while ignoring generated guides, stats, drafts, temp files, and raw media, then creates local history with no remote and no commit.
- `ghostless migrate` upgrades a v0.1 voice directory (old "do not commit" ignore block) and stages nothing, so writing that was previously outside Git is reviewed before it is committed.
- Local storage and an optional private remote are documented separately. ghostless never adds a remote or pushes.
- Strict manifest validation (weights, overrides, placeholder tokens) with default `[WRITER: ...]` case-insensitive detection and preserved measured targets alongside pinned overrides.
- Recurring cuts, additions, and structural patterns (`struct:` punctuation and paragraph changes) in edit receipts become rule candidates only after `rules.minimumSupport` distinct pieces (default 3), and stay hypotheses until `ghostless rules confirm` (or `reject`/`retire`). Decisions live in tracked `rules.json`, survive rebuilds, and are traced to their receipts; confirmed `cut:` rules are enforced by `ghostless judge` within their section scope.
- `ghostless judge` and `ghostless export` warn on `stderr` (and `judge --json` sets `"stale": true`) when `voice-stats.json` is older than corpus, note, rule, check, or manifest changes without rewriting files on read.
