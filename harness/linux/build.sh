#!/bin/bash
# Builds the Cellix CLI for Linux on this Mac, in OrbStack's Docker, into target/linux.
# Run through the guard: harness/guard.sh -- harness/linux/build.sh
# Downloads stay in a Docker volume between runs, so only the first one fetches the crates.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p "$root/target/linux"
exec docker run --rm --init \
  -v "$root:/src" -v cellix-linux-cargo:/usr/local/cargo/registry \
  -w /src -e CARGO_TARGET_DIR=/src/target/linux -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
  rust:1-bookworm cargo build --locked -q -p cellix
