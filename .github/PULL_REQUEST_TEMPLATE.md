## Linked issue / wave

<!-- Issue number and hardening or feature wave, if any. -->

## What changed

## Schema, bridge, and packaging impact

<!-- Call out SCHEMA.md, bridge methods, and release archive contents. Write "none" when nothing user-facing moved. -->

## Local checks

- [ ] `./scripts/check`
- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --exclude ghostless-app --all-targets --locked -- -D warnings`
- [ ] `cargo test --workspace --exclude ghostless-app --locked`
- [ ] `pnpm --dir app run typecheck` and `pnpm --dir app run test` (Studio changes)
- [ ] `python3 -m unittest tests.test_release_manifest tests.test_launcher`

## CHANGELOG

<!-- Required when the change is user-facing. Otherwise say "not user-facing". -->

- [ ] New guardrails/bugfixes were pushed as high up the determinism hierarchy as practical (code/types -> lint/CI -> verification tests -> prose only if non-deterministic).
