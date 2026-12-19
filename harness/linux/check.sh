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

# The image with the check's packages in it, built once per version of image.sh. A build that
# fails (a mirror down) is tried again, and failing that the check installs them itself.
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
image=cellix-linux-check:$(shasum "$here/image.sh" | cut -c1-12)
if ! docker image inspect "$image" >/dev/null 2>&1; then
    for try in 1 2 3; do
        printf 'FROM rust:1-bookworm\nCOPY image.sh /image.sh\nRUN bash /image.sh\n' |
            docker build --platform linux/arm64 -q -t "$image" -f - "$here" >/dev/null && break
        echo "building $image failed (try $try)" >&2
        sleep 20
    done
fi
docker image inspect "$image" >/dev/null 2>&1 || image=rust:1-bookworm
echo "Linux image: $image"

# The guard closes stdin. Start the pipe inside the guarded process.
# Only the runner is bind-mounted, read-only. Return diagnostics even on
# failure and propagate a failed archive, container or extraction.
git archive "$tree" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS -e RUST_TEST_THREADS \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source=cellix-server-linux-target,target=/cache/target,volume-nocopy \
    -v "$here/check-inner.sh:/check.sh:ro" \
    -v "$here/image.sh:/image.sh:ro" \
    "$image" bash -c '
        bash /check.sh >&2
        result=$?
        tar -cf - -C /out fmt.log clippy.log test.log pty-inproc.log desktop-test.log desktop-clippy.log || exit 1
        exit "$result"
    ' | tar -xf - -C "$out"
