# Releasing ghostless

v0.1.0 is ready to publish and is not published. npm and PyPI both need the maintainer's credentials. Do not tag a release until you mean to ship it: a `v*` tag runs the npm publish workflow and the desktop release workflow ([`release.yml`](../.github/workflows/release.yml)).

## npm (supported install — thin native-binary wrapper)

The npm package ships a thin launcher under `bin/`, prebuilt Rust CLI (`ghostless-cmd`) binaries staged under `native/<os>-<arch>/ghostless` (`linux-x64`, `darwin-arm64`, `darwin-x64`), the transition Python engine under `lib/ghostless/`, and agent skills under `skills/`. At runtime `bin/ghostless.cjs` launches the packaged native binary on macOS and Linux with no Python required, falling back to `lib/ghostless/` on unsupported targets or when `GHOSTLESS_ENGINE=python` is set.

- `native/` is listed in `package.json` `"files"` and gitignored except `native/README.md`, so release binaries are never committed to Git.
- [`.github/workflows/native.yml`](../.github/workflows/native.yml) builds `ghostless-cmd` release binaries for `linux-x64` (`ubuntu-latest`), `darwin-arm64`, and `darwin-x64` (`macos-latest`), stages them into `native/<os>-<arch>/`, runs `npm pack`, and runs `tests/smoke_package.py --tarball ... --require-native` on Linux and macOS to verify the packaged launcher executes the native binary. It uploads artifacts only and does not publish.
- [`.github/workflows/package.yml`](../.github/workflows/package.yml) continues to smoke-test the default (unstaged) npm artifact on macOS, Windows, and Linux.
- The desktop editor in `editor/` is not in the tarball: `docs/EDITOR.md` builds it from a checkout ([#35](https://github.com/hirefrank/ghostless/issues/35)).

### Local native-package smoke test

Stage a locally built `ghostless-cmd` binary into `native/<os>-<arch>/ghostless`, run the package smoke test against the resulting tarball, and clean up the staged binary afterward:

```bash
./scripts/stage_native.sh --build
python3 tests/smoke_package.py
./scripts/stage_native.sh --clean
```

To smoke-test a pre-packed tarball (for example one downloaded from `.github/workflows/native.yml`) and require the native binary path:

```bash
python3 tests/smoke_package.py --tarball /path/to/ghostless-0.1.0.tgz --require-native
```

### Release steps

1. Bump the version together in `package.json`, `Cargo.toml` (`[workspace.package]`), `pyproject.toml`, `ghostless.__version__` (`lib/ghostless/__init__.py`), `editor/Cargo.toml`, `src-tauri/tauri.conf.json` (the Tauri bundle/updater version), and `metadata.version` in `skills/*/SKILL.md`. `npm test` fails when the versions it checks disagree, and the release workflow's `latest.json` builder rejects a signature whose trusted comment certifies a different version, so a stale `src-tauri/tauri.conf.json` version fails before upload.
2. Add a `CHANGELOG.md` section `## vX.Y.Z — YYYY-MM-DD` and move everything out of `## Unreleased` (`publish.yml` fails fast if `## Unreleased` still has bullet entries or if the `## vX.Y.Z` section is missing or empty).
3. Run `npm test`, `python3 tests/smoke_package.py`, and the local staged native smoke test above.
4. Tag and push when you want the workflow to run:

   ```bash
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

   [`.github/workflows/publish.yml`](../.github/workflows/publish.yml) checks that the tag matches `package.json`, reruns the tests, publishes `ghostless` with npm trusted publishing (OIDC, no `NPM_TOKEN`), and then opens the GitHub release from the changelog section. (Wiring the `native.yml` release binaries into `publish.yml` happens during release cutover in Step 2b; do not tag until that wiring is in place if you want prebuilt binaries in the published tarball.)

Trusted publishing has to be turned on once in the npmjs.com UI: package `ghostless`, GitHub user `hirefrank`, repository `ghostless`, workflow `publish.yml`, environment blank. Until that entry exists the publish job fails and nothing is uploaded.

Manual fallback, from a real terminal (after staging all target binaries into `native/<os>-<arch>/ghostless` if shipping the native wrapper):

```bash
npm pack --pack-destination /tmp/ghostless-pack
npm publish
```

The first publish of a new package cannot use a stage-only token.

## PyPI

`pyproject.toml` builds a wheel of the Python package (`pip install build && python -m build`). The wheel's console script runs the voice commands (`init`, `build`, `judge`, `learn`, `export`). `ghostless doctor` exits 0 on a wheel install and reports `Install: python-wheel`, while skill commands (`install-skills`, `routing`, `reset`) require the npm package or a Git checkout. The npm package includes skills and the supported installer. There is no PyPI publish workflow, so a tag cannot upload a package that was never claimed on PyPI. PyPI wheel distribution is slated for retirement after Step 1 ([docs/TAURI_PLAN.md](TAURI_PLAN.md) §9).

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

When `--signature` / `--signature-file` is omitted (no signing secrets configured), the script skips signing cleanly and records `PLACEHOLDER_UNSIGNED`. `ghostless update` verifies downloaded tarballs with `minisign-verify` against `EMBEDDED_UPDATER_PUBLIC_KEY` (requiring a matching `version:` in the minisign trusted comment) and atomically replaces the binary via sibling temp file + `rename(2)`; until a real minisign public key replaces the `PLACEHOLDER` constant in `crates/core/src/updater.rs`, tarball self-updates refuse safely before making any network request. Managed-package installs (Homebrew, `Ghostless.app`, AUR/distro packages, Cargo, npm) continue to print package-manager upgrade guidance.

## Desktop app release workflow (macOS + Linux)

[`.github/workflows/release.yml`](../.github/workflows/release.yml) builds the macOS `.app`/`.dmg` with the Tauri bundler and the Linux home-folder tarball, then publishes them with the shared `latest.json` manifest. It runs on a `v*` tag push or a manual **Release → Run workflow** dispatch (with an optional existing tag); it never runs on pull requests and it never creates tags.

- `prepare` verifies the tag matches `package.json` (`v<version>`).
- `macos` builds `app/` (`pnpm install --frozen-lockfile`, `pnpm run build`), runs `tauri build --bundles app,dmg`, and uploads `Ghostless_<version>_<arch>.dmg` plus the updater archive `Ghostless_<version>_<arch>.app.tar.gz` and its `.sig` when updater signing is on. Only `macos-latest` (Apple silicon, `darwin-aarch64`) is built today; a `darwin-x86_64` entry stays absent until an Intel runner is added.
- `linux` builds `ghostless-cmd` and packages `ghostless-<version>-linux-x86_64.tar.gz` with [`scripts/build_linux_tarball.sh`](../scripts/build_linux_tarball.sh), signing it with `tauri signer sign --app-version <version>` when the updater key is present.
- `publish` assembles `latest.json` with [`scripts/build_release_manifest.py`](../scripts/build_release_manifest.py) from the built artifacts (requiring a matching `.sig` when signing secrets are present; platform keys `darwin-aarch64`, `darwin-x86_64`, `linux-x86_64-tarball`, `linux-aarch64-tarball` where built), and uploads the assets to the GitHub release for the tag. The manifest refuses a signature whose trusted comment certifies a different version, so a tampered manifest cannot pair a new version with an older artifact.
- `latest.json` and the build artifacts are always retained on the workflow run, so an unsigned dry run can be inspected without publishing.

A `v*` tag also runs [`publish.yml`](../.github/workflows/publish.yml) for npm; both workflows reuse the `## v<version>` CHANGELOG section for the release notes and tolerate the release already existing (`release.yml` uploads with `--clobber`). They are independent: a failing npm publish does not block the desktop assets, and a failed desktop build does not block npm.

### Publish gate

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
