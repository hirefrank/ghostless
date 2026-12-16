# Desktop distribution

The supported npm install uses `bin/ghostless.cjs` (and checkouts also ship `bin/ghostless`), which runs a native Rust `ghostless` binary. There is no interpreter fallback. Resolution order:

1. `GHOSTLESS_BIN` environment override
2. Packaged native binary at `native/<os>-<arch>/ghostless` inside the package (`os` in `darwin|linux`, `arch` in `x64|arm64`)
3. Checkout build at `target/release/ghostless`, then `target/debug/ghostless`

If none is found, the launcher prints a one-line error naming the build command and exits `1`. Prebuilt binaries ship for macOS and Linux; Windows is not a supported target. `bin/ghostless.cjs` needs no Bash.

`ghostless install-skills` links skills on macOS and Linux. A one-off npx/pnpm package copies skills instead, because cache cleanup would break links into the temporary package, and the skills embedded in a standalone binary are always copied. The installer leaves foreign skill paths alone unless `--force` is supplied. It also writes a stable launcher at `~/.local/bin/ghostless` on macOS and Linux, unless `--no-launcher` is set or the run is a one-off npx/pnpm copy. That launcher reads `~/.ghostless/suite-root` and keeps `ghostless` available after a Node version change removes the version-scoped npm bin. It will not replace a command it did not install. If the recorded suite is gone, it names that path and the reinstall command.

`ghostless update` upgrades a global npm install and refreshes its skills, and a standalone Linux home-folder binary self-updates from the signed tarball ([docs/RELEASE.md](RELEASE.md)). For a checkout, update Git and rerun `ghostless install-skills --force`. For a one-off install, rerun `npx --yes ghostless@latest install-skills --force`. `ghostless reset` removes owned skill links/copies; `ghostless uninstall` also removes `~/.ghostless/`. Remove the global npm package separately with `npm uninstall -g ghostless`. Voice projects are separate and are not removed.

The npm artifact is packed, installed in a temporary prefix, and exercised by `tests/smoke_package.py` on macOS, Windows, and Linux in `.github/workflows/package.yml`. On macOS and Linux the smoke checks the installed launcher, skill installation, project initialization, build, learn, edit sessions, and judge. It runs from outside the checkout. On Windows it validates the tarball contents, because no Windows binary ships.

The desktop Studio is the dual-mode `ghostless` binary built from a checkout: build `app/` and then `cargo build -p ghostless-app` (see [docs/EDITOR.md](EDITOR.md)). It is not part of the npm package or the npm tarball. The `start`/`finish` session workflow and the Studio share the CLI's UTF-8, project-relative session files (see `SCHEMA.md`). `ghostless edit` and `ghostless sessions --open` open the Studio, which resolves the project the same way as the CLI. `tests/smoke_package.py` exercises `start`/`snapshot`/`finish` through the packed npm CLI. Signed macOS and Linux packages, plus updates, come from the desktop release workflow ([docs/RELEASE.md](RELEASE.md)); they are separate from npm publishing.
