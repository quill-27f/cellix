#!/usr/bin/env bash
# Called by harness/x windows-check under the guard: the workspace and Desktop compiled for
# Windows, tests included, in the Linux check's image with MinGW's GCC and Rust's
# x86_64-pc-windows-gnu target. It compiles only and runs nothing, and it's gnu, not the msvc
# that CI and the release build: a green says no more than that. Windows breaks showed only
# on GitHub, after a push: this Mac can't build zstd-sys's C for Windows.
#
#   harness/linux/windows-check.sh TREE
#
# It builds in the check's volumes, as the check's user and under its lock, so it never runs
# beside a Linux check, and its logs come back into target/windows-check-TREE.
set -euo pipefail
tree=$1
root=$(git rev-parse --show-toplevel)
here=$root/harness/linux
dir=$root/target/windows-check-$tree
mkdir -p "$dir"
out=$(mktemp -d "$dir/run.XXXXXX")
echo "Windows logs in $out"

base=cellix-linux-check:$(shasum "$here/image.sh" | cut -c1-12)
if ! docker image inspect "$base" >/dev/null 2>&1; then
    printf 'FROM rust:1-bookworm\nCOPY image.sh /image.sh\nRUN bash /image.sh\n' |
        docker build --platform linux/arm64 -q -t "$base" -f - "$here" >/dev/null
fi
windows='RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 >/dev/null && rustup target add x86_64-pc-windows-gnu'
image=cellix-windows-check:$(printf '%s\n%s\n' "$base" "$windows" | shasum | cut -c1-12)
if ! docker image inspect "$image" >/dev/null 2>&1; then
    printf 'FROM %s\n%s\n' "$base" "$windows" |
        docker build --platform linux/arm64 -q -t "$image" -f - "$here" >/dev/null
fi

status=0
git archive "$tree" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source=cellix-server-linux-target,target=/cache/target,volume-nocopy \
    -v "$here/windows-inner.sh:/windows.sh:ro" \
    "$image" bash -c 'bash /windows.sh >&2; result=$?; tar -cf - -C /out . || exit 1; exit "$result"' |
    tar -xf - -C "$out" || status=$?
for log in "$out"/*.log; do
    [ -f "$log" ] || continue
    errors=$(grep -c '^error' "$log" || true)
    echo "$(basename "$log"): $errors error lines"
done
echo "Compiled for x86_64-pc-windows-gnu only: nothing ran, and msvc wasn't built."
exit "$status"
