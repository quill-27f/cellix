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
# A cache of the run's own, as harness/x gives it: a test keeps its sessions in a folder of its
# own only where the two are one. GitHub's Linux sets neither, its Mac sets TMPDIR alone, and a
# test that asks for its folder failed there (0.39.2). Under /tmp, as a socket's path is short.
if [[ -z ${XDG_CACHE_HOME:-} || $XDG_CACHE_HOME != "${TMPDIR:-}" ]]; then
    own=$(mktemp -d /tmp/cxc.XXXXXX)
    trap 'rm -rf "$own"' EXIT
    export XDG_CACHE_HOME=$own TMPDIR=$own CELLIX_GUARD_OWN=$own
fi
cargo fmt --manifest-path desktop/Cargo.toml --all --check
# Each step says its name first: the Linux check reads the log by them, and wants of each its own
# proof that it ran (harness/linux/check-inner.sh).
echo "== desktop: clippy"
cargo clippy --manifest-path desktop/Cargo.toml --locked --all-targets --features cli-smoke -- -D warnings
echo "== desktop: test"
cargo test --manifest-path desktop/Cargo.toml --locked --features cli-smoke
# Compiled once without cli-smoke too, as Windows and a plain `cargo test` build them: a test
# that calls a helper only cli-smoke builds breaks there, and nothing else would say so.
echo "== desktop: without cli-smoke"
cargo test --manifest-path desktop/Cargo.toml --locked --no-run
