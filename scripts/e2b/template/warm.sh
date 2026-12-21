#!/usr/bin/env bash
# Pre-warm the cargo registry and the dependency artifacts in /work/mosio/target, the directory that
# `scripts/e2b.sh push` fills. The workspace's own crates' artifacts are removed again, so nothing from
# the template's snapshot of the sources can be mistaken for a fresh build: only third-party crates stay.
# Profiles warmed: release, dev/test (debug), release tests, and clippy (the `lint` stage of scripts/ci.sh).
#
#   warm.sh <src>   # <src> holds Cargo.toml, Cargo.lock, rust-toolchain.toml, crates/ and schemas/ (include_str!)
set -euo pipefail
SRC="${1:?usage: warm.sh <dir with Cargo.toml, Cargo.lock and crates/>}"
DEST="${REMOTE_DIR:-/work/mosio}"
. /etc/profile.d/mosio-ci.sh

mkdir -p "$DEST"
cp -a "$SRC/Cargo.toml" "$SRC/Cargo.lock" "$SRC/rust-toolchain.toml" "$SRC/crates" "$SRC/schemas" "$DEST/"
cd "$DEST"
cargo fetch --locked
cargo build --workspace --release --locked
cargo test --workspace --locked --no-run
cargo test --workspace --release --locked --no-run
# the `lint` stage of scripts/ci.sh; warnings must not fail the template build
cargo clippy --workspace --all-targets --release --locked -- -D warnings || echo "warm: clippy reported findings (cache is warm anyway)"
# drop the workspace crates (sources and artifacts); keep registry + third-party dependency artifacts
members=$(cargo metadata --no-deps --format-version 1 --locked | jq -r '.packages[].name')
for m in $members; do for p in "" "--release"; do cargo clean -p "$m" $p; done; done
rm -rf "$DEST/Cargo.toml" "$DEST/Cargo.lock" "$DEST/rust-toolchain.toml" "$DEST/crates" "$DEST/schemas" "$SRC"
du -sh "$DEST/target" "$CARGO_HOME/registry" >&2
