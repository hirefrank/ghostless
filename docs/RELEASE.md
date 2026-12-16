# Releasing ghostless

Ghostless ships from GitHub Releases: a notarized macOS `.dmg` with its `.app.tar.gz` updater archive, a Linux home-folder `.tar.gz`, and the shared `latest.json` update manifest. Homebrew is the planned package channel. npm and PyPI are retired: `v0.1.0` was never published to either, so no users need to migrate.

Do not tag a release until you mean to ship it: a `v*` tag runs [`release.yml`](../.github/workflows/release.yml), and only that workflow.

## Release steps

1. Bump the version together in `package.json`, `Cargo.toml` (`[workspace.package]`), `src-tauri/tauri.conf.json` (the Tauri bundle/updater version), and `metadata.version` in `skills/*/SKILL.md`. `crates/cli/tests/version_sync.rs` fails when they disagree, and the release workflow's `latest.json` builder rejects a signature whose trusted comment certifies a different version, so a stale `src-tauri/tauri.conf.json` version fails before upload. `package.json` stays as the version source even though nothing is published to npm: `paths.rs` reads it, `version_sync.rs` compares it, and `release.yml` resolves `v<version>` from it.
2. Add a `CHANGELOG.md` section `## vX.Y.Z — YYYY-MM-DD` and move everything out of `## Unreleased`. On a `v*` tag push the workflow's `prepare` job fails fast if `## Unreleased` still has bullet entries; a manual dispatch only warns about them, so an unsigned practice run can still build. Both fail if the `## vX.Y.Z` section is missing or empty.
3. Run the checks in `AGENTS.md` (under Verification) and `./scripts/check`.
4. Tag and push when you want the workflow to run:

   ```bash
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

## Desktop app release workflow (macOS + Linux)

[`.github/workflows/release.yml`](../.github/workflows/release.yml) builds the macOS `.app`/`.dmg` with the Tauri bundler and the Linux home-folder tarball, then publishes them with the shared `latest.json` manifest. It runs on a `v*` tag push or a manual **Release → Run workflow** dispatch (with an optional existing tag); it never runs on pull requests and it never creates tags.

- `prepare` verifies the tag matches `package.json` (`v<version>`) and that the CHANGELOG section for the tag exists.
- `macos` builds `app/` (`pnpm install --frozen-lockfile`, `pnpm run build`), runs `tauri build --bundles app,dmg`, and uploads `Ghostless_<version>_<arch>.dmg` plus the updater archive `Ghostless_<version>_<arch>.app.tar.gz` and its `.sig` when updater signing is on. Only `macos-latest` (Apple silicon, `darwin-aarch64`) is built today; a `darwin-x86_64` entry stays absent until an Intel runner is added.
- `linux` builds `ghostless-cmd` and packages `ghostless-<version>-linux-x86_64.tar.gz` with [`scripts/build_linux_tarball.sh`](../scripts/build_linux_tarball.sh), signing it with `tauri signer sign --app-version <version>` when the updater key is present.
- `publish` assembles `latest.json` with [`scripts/build_release_manifest.py`](../scripts/build_release_manifest.py) from the built artifacts (requiring a matching `.sig` when signing secrets are present; platform keys `darwin-aarch64`, `darwin-x86_64`, `linux-x86_64-tarball`, `linux-aarch64-tarball` where built), creates or updates the GitHub release for the tag from the `## v<version>` CHANGELOG section, and uploads the assets with `--clobber`.
- `latest.json` and the build artifacts are always retained on the workflow run, so an unsigned dry run can be inspected without publishing.

## Linux home-folder tarball and shared `latest.json`

For Linux home-folder installs (`~/.local/bin/ghostless`), `scripts/build_linux_tarball.sh` packages the standalone binary, agent skills, and `LICENSE` into `dist/ghostless-<version>-linux-x86_64.tar.gz` (`ghostless-<version>-linux-x86_64/{ghostless,LICENSE,skills/*/SKILL.md}`):

```bash
./scripts/build_linux_tarball.sh --build --target linux-x86_64
```

To emit or merge the shared `latest.json` manifest (compatible with both macOS `tauri-plugin-updater` and Linux `ghostless update`, storing `linux-x86_64-tarball` alongside `darwin-*` platform entries):

```bash
./scripts/build_linux_tarball.sh --manifest-only \
  --version 0.1.0 \
  --target linux-x86_64 \
  --manifest dist/latest.json \
  --signature-file dist/ghostless-0.1.0-linux-x86_64.tar.gz.sig
```

When `--signature` / `--signature-file` is omitted (no signing secrets configured), the script skips signing cleanly and records `PLACEHOLDER_UNSIGNED`. `ghostless update` verifies downloaded tarballs with `minisign-verify` against `EMBEDDED_UPDATER_PUBLIC_KEY` (requiring a matching `version:` in the minisign trusted comment) and atomically replaces the binary via sibling temp file + `rename(2)`; until a real minisign public key replaces the `PLACEHOLDER` constant in `crates/core/src/updater.rs`, tarball self-updates refuse safely before making any network request. Managed-package installs (Homebrew, `Ghostless.app`, AUR/distro packages, Cargo) continue to print package-manager upgrade guidance.

### Local tarball smoke test

Build the tarball, unpack it somewhere outside the checkout, and run the CLI from the unpacked directory (no `package.json` there, so `--version` reports the Cargo version):

```bash
./scripts/build_linux_tarball.sh --build --version 0.1.0 --out-dir dist
work="$(mktemp -d)"
tar -xzf dist/ghostless-0.1.0-linux-x86_64.tar.gz -C "$work"
GHOSTLESS_NO_UPDATE=1 "$work/ghostless-0.1.0-linux-x86_64/ghostless" --version
```

## Publish gate

The workflow creates or updates the GitHub release only when **all** signing secrets below are present. Otherwise the signing steps skip cleanly, the macOS bundle is unsigned and unnotarized, the Linux tarball is unsigned, `latest.json` records `PLACEHOLDER_UNSIGNED` for any artifact without a signature (and has no macOS updater entry, since the bundler produces no updater archive without a key), everything is uploaded to the workflow run, and nothing is published. Both `ghostless update` and `tauri-plugin-updater` reject `PLACEHOLDER_UNSIGNED`, so an unsigned manifest can never be installed.

macOS signing and notarization run through the Tauri bundler: when the Apple secrets are present, Tauri imports `APPLE_CERTIFICATE` into a temporary keychain, signs with `APPLE_SIGNING_IDENTITY`, and notarizes with `notarytool` using `APPLE_ID` / `APPLE_PASSWORD` / `APPLE_TEAM_ID`; a guarded verification step then runs `codesign --verify`, checks the `Developer ID Application` authority, runs `xcrun stapler validate`, and verifies the DMG with `hdiutil verify`.

### Secrets Frank must create

Create these as repository Actions secrets (Settings → Secrets and variables → Actions). None of them belong in the tree.

| Secret | What it unlocks |
| --- | --- |
| `APPLE_CERTIFICATE` | Base64 of the `Developer ID Application` `.p12` certificate; enables macOS code signing. |
| `APPLE_CERTIFICATE_PASSWORD` | Password for that `.p12`; needed to import it into the CI keychain. |
| `APPLE_SIGNING_IDENTITY` | The `Developer ID Application: … (TEAMID)` identity Tauri passes to `codesign`. |
| `APPLE_ID` | Apple ID email that `notarytool` submits with. |
| `APPLE_PASSWORD` | Apple app-specific password for that Apple ID; authorizes notarization. |
| `APPLE_TEAM_ID` | Apple Developer team ID; scopes the notarization submission. |
| `TAURI_SIGNING_PRIVATE_KEY` | Base64 minisign private key from `pnpm exec tauri signer generate`; signs the macOS updater archive and the Linux tarball, and is required for `ghostless update` and macOS auto-updates. |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | Password for that minisign key, if it was generated with one. |

Apple credentials (`APPLE_*`) unlock a Gatekeeper-clean, notarized `.app`/`.dmg`; `TAURI_SIGNING_PRIVATE_KEY` unlocks signed update artifacts. Both groups are required to publish because an unsigned or unnotarized macOS build must never become the updater target.

The matching **public** keys are not secrets, so they are committed: replace the `pubkey` placeholder in `src-tauri/tauri.conf.json` (`plugins.updater.pubkey`) and `EMBEDDED_UPDATER_PUBLIC_KEY` in `crates/core/src/updater.rs` with the same `tauri signer generate` public key. The workflow refuses to sign while `plugins.updater.pubkey` still starts with `PLACEHOLDER`.

`tauri.conf.json` also sets `bundle.createUpdaterArtifacts: true` and `plugins.updater.requireSignedVersion: true`, with the endpoint `https://github.com/hirefrank/ghostless/releases/latest/download/latest.json` (the same URL `ghostless update` reads). The updater plugin is not yet initialized by `src-tauri`/the frontend; that wiring, plus the in-app update prompt, lands with the remaining Stage 2b work.

## What the release check looks at

Installed copies call `https://api.github.com/repos/hirefrank/ghostless/releases/latest` at most once a day. They compare `tag_name` to the local version. No corpus is sent. Until the first GitHub release exists, that request 404s and the CLI continues.
