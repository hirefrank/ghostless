# Staged Native CLI Binaries

This directory holds staged prebuilt `ghostless` (`ghostless-cmd`) release
binaries for the thin native-binary npm wrapper (`package.json` `"files"`):

- `native/linux-x64/ghostless`
- `native/darwin-arm64/ghostless`
- `native/darwin-x64/ghostless`

Binaries are excluded from git via `.gitignore` (only this `README.md` is
tracked). Populate this directory locally for package smoke tests with:

```bash
./scripts/stage_native.sh --build
python3 tests/smoke_package.py
./scripts/stage_native.sh --clean
```

In CI, [`.github/workflows/native.yml`](../.github/workflows/native.yml) builds
all three targets, stages them here, runs `npm pack`, and smoke-tests the
packed tarball on Linux and macOS.

At runtime, `bin/ghostless.cjs` and `bin/ghostless` check
`native/<os>-<arch>/ghostless` automatically before falling back to a local
Cargo checkout build. There is no interpreter fallback: with no binary they
print a one-line error and exit `1`.
