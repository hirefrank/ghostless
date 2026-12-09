# Releasing ghostless

v0.1.0 is ready to publish and is not published. npm and PyPI both need the maintainer's credentials. Do not tag a release until you mean to ship it: a `v*` tag runs the npm publish workflow.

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

1. Bump the version together in `package.json`, `Cargo.toml` (`[workspace.package]`), `pyproject.toml`, `ghostless.__version__` (`lib/ghostless/__init__.py`), `editor/Cargo.toml`, and `metadata.version` in `skills/*/SKILL.md`. `npm test` fails when they disagree.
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

## What the release check looks at

Installed copies call `https://api.github.com/repos/hirefrank/ghostless/releases/latest` at most once a day. They compare `tag_name` to the local version. No corpus is sent. Until the first GitHub release exists, that request 404s and the CLI continues.
