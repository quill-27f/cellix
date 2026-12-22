#!/usr/bin/env bash
# Desktop's fmt, Clippy and tests, as harness/x desktop runs them and CI's desktop job does on
# Linux and macOS: one script, so the two can't drift. 0.39.0's CI ran Desktop's tests without
# cli-smoke, where eight feature tests aren't built at all, while verify ran them with it, and
# a test Windows couldn't compile went unseen until CI.
#
# The guest tests run the CLI at target/debug/cellix, which has to be the version Desktop is:
# build it first (`cargo build -p cellix --bin cellix`).
set -euo pipefail
cd "$(dirname "$0")/.."
cargo fmt --manifest-path desktop/Cargo.toml --all --check
cargo clippy --manifest-path desktop/Cargo.toml --locked --all-targets --features cli-smoke -- -D warnings
cargo test --manifest-path desktop/Cargo.toml --locked --features cli-smoke
# Compiled once without cli-smoke too, as Windows and a plain `cargo test` build them: a test
# that calls a helper only cli-smoke builds breaks there, and nothing else would say so.
cargo test --manifest-path desktop/Cargo.toml --locked --no-run
