# TEST-ONLY Throwaway Minisign Keypair

**WARNING: TEST-ONLY MATERIAL — DO NOT USE FOR PRODUCTION OR RELEASE SIGNING.**

This directory contains an unencrypted, throwaway Ed25519 minisign keypair
generated solely for automated offline unit and integration tests of the Linux
tarball updater (`crates/core/src/updater.rs`, `crates/cli/src/harness.rs`, and
`crates/cli/tests/linux_tarball_update.rs`).

- `test-only.pub`: throwaway public key (key ID `E179FD29C0CE8C7C`)
- `test-only.key`: matching throwaway unencrypted secret key used only inside
  Rust test suites to generate signatures against ephemeral test tarballs

Production release binaries never embed this key; `EMBEDDED_UPDATER_PUBLIC_KEY`
remains an explicit `PLACEHOLDER` until a real offline release signing key is
provisioned.
