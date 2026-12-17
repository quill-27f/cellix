#!/usr/bin/env bash
# Called by harness/x linux-check under the guard. Keep the tree ID fixed
# while waiting for the slot. Neither checkout nor build touches the host.
set -euo pipefail
: "$CARGO_BUILD_JOBS" "$RUST_TEST_THREADS"
tree=$1
dir="$PWD/target/linux-check-$tree"
mkdir -p "$dir"
out=$(mktemp -d "$dir/run.XXXXXX")
echo "Linux logs in $out"

# The guard closes stdin. Start the pipe inside the guarded process.
# Only the runner is bind-mounted, read-only. Return diagnostics even on
# failure and propagate a failed archive, container or extraction.
git archive "$tree" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS -e RUST_TEST_THREADS \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source=cellix-server-linux-target,target=/cache/target,volume-nocopy \
    -v "$PWD/harness/linux/check-inner.sh:/check.sh:ro" \
    rust:1-bookworm bash -c '
        bash /check.sh >&2
        result=$?
        tar -cf - -C /out fmt.log clippy.log test.log pty-inproc.log desktop-test.log desktop-clippy.log || exit 1
        exit "$result"
    ' | tar -xf - -C "$out"
