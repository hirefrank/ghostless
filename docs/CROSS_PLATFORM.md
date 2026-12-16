# Desktop distribution

Ghostless is distributed from [GitHub Releases](https://github.com/hirefrank/ghostless/releases): a notarized macOS `.dmg`, the matching `.app.tar.gz` updater archive, a Linux home-folder `.tar.gz`, and the shared `latest.json` update manifest. Homebrew is the planned package channel. There is no npm package and no Node runtime requirement; the retired `bin/ghostless.cjs` launcher is gone.

Checksums and signatures come from `latest.json`. Both `ghostless update` and `tauri-plugin-updater` refuse an artifact whose minisign trusted comment certifies a different version, and both refuse `PLACEHOLDER_UNSIGNED`, so an unsigned manifest can never be installed.

## Checkout launcher

`bin/ghostless` runs a native Rust `ghostless` binary. There is no interpreter fallback. Resolution order:

1. `GHOSTLESS_BIN` environment variable override
2. Checkout build at `target/release/ghostless`, then `target/debug/ghostless`

If none is found, the launcher prints a one-line error naming the build command and exits `1`. Prebuilt binaries ship for macOS and Linux; Windows is not a supported target.

## Skills and the stable launcher

`ghostless install-skills` links skills on macOS and Linux when it runs from a checkout. A standalone binary copies the `SKILL.md` files embedded in it, because a versioned app path would break a link. The installer leaves foreign skill paths alone unless `--force` is supplied. It also writes a stable launcher at `~/.local/bin/ghostless` on macOS and Linux, unless `--no-launcher` is set. That launcher reads `~/.ghostless/suite-root` and runs that suite's `bin/ghostless`; a macOS app bundle or Linux tarball does not write `suite-root`, so skill commands use the embedded copies. It will not replace a command it did not install. If the recorded suite is gone, it names that path and the reinstall command.

## Updating

`ghostless update` self-updates a Linux home-folder binary from the signed tarball, and prints package-manager guidance for Homebrew, `Ghostless.app`, and distro packages ([docs/RELEASE.md](RELEASE.md)). For a checkout, update Git and rerun `ghostless install-skills --force`. `ghostless reset` removes owned skill links/copies; `ghostless uninstall` also removes `~/.ghostless/`. Voice projects are separate and are not removed.

## Desktop Studio

The desktop Studio is the dual-mode `ghostless` binary built from a checkout: build `app/` and then `cargo build -p ghostless-app` (see [docs/EDITOR.md](EDITOR.md)). The `start`/`finish` session workflow and the Studio share the CLI's UTF-8, project-relative session files (see `SCHEMA.md`). `ghostless edit` and `ghostless sessions --open` open the Studio, which resolves the project the same way as the CLI.
