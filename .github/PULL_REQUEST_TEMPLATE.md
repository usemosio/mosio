## What and why

<!-- What does this change, and why? Link the issue it fixes (Fixes #123). -->

## How it was tested

<!-- Commands you ran and what you saw. Every fix gets a test that fails without it. -->

## Checklist

- [ ] `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --release --locked -- -D warnings` and `cargo test --workspace --locked` pass (for Rust changes)
- [ ] `npm run typecheck` and `npm test` pass (for TypeScript changes)
- [ ] Docs updated (`docs/CAPABILITIES.md`, `docs/TROUBLESHOOTING.md` for a new error code)
- [ ] `CHANGELOG.md` has an entry under `## [Unreleased]` if users will notice the change
- [ ] No secrets, generated outputs or logs are committed
- [ ] I have read [CONTRIBUTING.md](../CONTRIBUTING.md); my contribution is licensed `MIT OR Apache-2.0`
