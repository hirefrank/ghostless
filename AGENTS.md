# Repository Engineering Guardrails

## Determinism Hierarchy

Fix a bug at the highest level that can enforce it: the codebase, then static
analysis, then verification, then prose, then human review. A compiler check,
a lint, or a test replaces a sentence that only asks a reviewer to remember.
When a rule moves up, delete the prose that restated it. Leave prose for
judgment a compiler or a test cannot make.

## Map

- `crates/core/` is `ghostless-core`, the voice engine. It must never depend on
  `tauri` or `clap`; `crates/cli/tests/boundary.rs` enforces that.
- `crates/cli/` is `ghostless-cmd`: the `clap` CLI, formatters, and the
  `ghostless bridge` worker. Project layout and the bridge protocol live in
  `SCHEMA.md`.
- `crates/studio/` is `ghostless-studio`, the headless Studio backend.
  `src-tauri/` is the dual-mode `ghostless` binary and Tauri v2 shell; `app/` is
  its TypeScript frontend.
- `fixtures/golden/*.json` are frozen fixtures captured from the retired Python
  engine; `crates/cli/tests/golden.rs` compares the Rust CLI against them, and
  `crates/cli/tests/ported.txt` lists the cases that must match. They are never
  regenerated. `fixtures/contracts/` holds the machine-readable schemas
  described in `SCHEMA.md`.
- `skills/*/SKILL.md` are the agent skills and are embedded in the binary.
  `docs/RELEASE.md` is the release runbook. `docs/EDITOR.md` is the Writing
  Studio guide. `CONTRIBUTING.md` is the cold-loaded human checklist.

## Packaging

Ghostless ships from GitHub Releases: a notarized macOS `.dmg` with its
`.app.tar.gz` updater archive, a Linux home-folder `.tar.gz`, and the shared
`latest.json` manifest. Homebrew is the planned package channel. There is no npm
or PyPI package. `bin/ghostless` is the checkout launcher; a standalone binary
carries its skills embedded. The macOS build is the dual-mode binary, so it
carries the Studio; the Linux tarball is CLI only, and `docs/EDITOR.md` builds
the Studio from a checkout.

`package.json` survives only as a version and suite marker: `paths.rs`
`is_suite` requires it beside `bin/ghostless` and `skills/`, `paths.rs`
`version()` reads its version, `release.yml` resolves the tag from it, and
`crates/cli/tests/version_sync.rs` compares it. It lists no npm fields.

## Verification

Headless workspace (`.github/workflows/rust.yml`):

```bash
./scripts/check
cargo fmt --all -- --check
cargo clippy --workspace --exclude ghostless-app --all-targets --locked -- -D warnings
cargo test --workspace --exclude ghostless-app --locked
python3 -m unittest tests.test_release_manifest tests.test_launcher
```

Studio (`.github/workflows/app.yml`):

```bash
pnpm --dir app install --frozen-lockfile
pnpm --dir app run typecheck
pnpm --dir app run test
pnpm --dir app run build
cargo clippy -p ghostless-app --all-targets --locked -- -D warnings
cargo build -p ghostless-app --locked
```

Python 3 is needed only for release tooling: `scripts/build_release_manifest.py`,
`tests/test_release_manifest.py`, and `tests/test_launcher.py`. Python
subprocesses need `PYTHONUTF8=1`; read and write UTF-8 text with
`encoding="utf-8"`. The CLI and the Studio are Rust; the checkout launcher is
Bash.

## Change checklists

New CLI command: add the subparser and dispatch in `crates/cli/`, the README
command block, and any skill that should invoke it.

New schema field: update `crates/core/src/schema.rs`, the reader and writer, and
the matching section of `SCHEMA.md`.

New bridge method: add a `match` arm in `crates/cli/src/bridge.rs`, the result
type in `crates/core/src/schema.rs`, and the method list in `SCHEMA.md`. Wire
the Studio client only when the desktop UI calls it.

Version bump: change `package.json`, `Cargo.toml` (`[workspace.package]`),
`src-tauri/tauri.conf.json`, and `metadata.version` in `skills/*/SKILL.md`
together. `crates/cli/tests/version_sync.rs` compares them. Follow
`docs/RELEASE.md` for the changelog and the tag.

## State invariants

`receipt.json` is the authority for a finished session. Finish validates the
baseline and refuses a session that already has a receipt before it mutates
the session.

A decision's precedence is `rejected`, then `retired`, then `confirmed`. A
rejected rule or check stays rejected when a later edit or rebuild would
otherwise confirm it.

One open Studio tab owns a `(voice_project, session_id)` pair. Opening that
session again focuses the existing tab. One tab owns a writable `mirror_path`;
a linked file already open in another tab stays a session-local copy.

## Learned User Preferences

- When a pull request should close GitHub issues, attach those issues to the
  PR so merge closes them automatically.
