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

# What the Mac has free, for prune.sh to decide by inside (nothing when it can't be read).
CELLIX_CHECK_HOST_FREE_GB=$(df -g . 2>/dev/null | awk 'NR == 2 { print $4 }') || true
export CELLIX_CHECK_HOST_FREE_GB

# The guard closes stdin. Start the pipe inside the guarded process.
# Only the scripts are bind-mounted, read-only. Return diagnostics even on
# failure and propagate a failed archive, container or extraction.
status=0
git archive "$tree" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS -e RUST_TEST_THREADS \
    -e CELLIX_CHECK_HOST_FREE_GB -e CELLIX_GUARD_PRUNE_GB -e CELLIX_CHECK_TARGET_GB \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source=cellix-server-linux-target,target=/cache/target,volume-nocopy \
    -v "$here/check-inner.sh:/check.sh:ro" \
    -v "$here/prune.sh:/prune.sh:ro" \
    -v "$here/image.sh:/image.sh:ro" \
    "$image" bash -c '
        bash /check.sh >&2
        result=$?
        tar -cf - -C /out prune.log fmt.log clippy.log test.log pty-inproc.log desktop-test.log desktop-clippy.log || exit 1
        exit "$result"
    ' | tar -xf - -C "$out" || status=$?

# What prune.sh removed is free in OrbStack's machine, but its disk image on the Mac keeps the
# space until the machine's filesystem is trimmed: through its init's mount namespace, as
# claude-2 did on 2026-12-20, when 864 GiB trimmed gave the Mac 45 GB back in seconds. Every
# filesystem where the machine's fstrim is util-linux's; where it's busybox's, which takes one
# mount point and no -a, as it has been since OrbStack restarted on 2026-12-21, Docker's: the
# machine's disk is one btrfs filesystem, which a trim of any of its mounts trims whole, and its
# root is an overlay that refuses one (925 GB trimmed that way on 2026-12-21).
trim() {
    docker run --rm --privileged --pid=host --platform linux/arm64 --entrypoint nsenter "$image" \
        -t 1 -m -- fstrim "$@" >>"$out/prune.log" 2>&1
}
if [[ $(uname) == Darwin ]] && grep -q '^pruned [1-9]' "$out/prune.log" 2>/dev/null; then
    trim -av || trim -v /var/lib/docker || echo "trim failed (exit $?)" >>"$out/prune.log"
    tail -1 "$out/prune.log"
fi
exit "$status"
