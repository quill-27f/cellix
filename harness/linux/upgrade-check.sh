#!/usr/bin/env bash
# An upgrade as a person's Linux machine has one: a released Cellix serves a folder, with an
# edit not yet saved and a stand-in agent running in its side pane, its window left open; the
# package manager puts this build in its place on disk; then a window of this build opens the
# folder, reaching the old server, as a window does whatever version its server is; then
# `cellix server restart`, as that window or Desktop offers, has this build's server take the
# folder. The old server steps down, and the edit and the agent are still there, in the new
# server (claude-1 on #107's Linux check, batch 13). Run before a release:
#   harness/guard.sh --label upgrade-check --timeout 3600 -- harness/linux/upgrade-check.sh [version] [revision]
# version is the release to upgrade from (0.39.2), fetched with gh and checked against the
# release's checksums.txt; revision the tree to build (HEAD). What each window showed is in
# target/upgrade-check/run.*, and the last line says PASS or FAIL. The Linux build is kept in
# the Docker volume CELLIX_UPGRADE_TARGET (cellix-upgrade-target).
set -euo pipefail
version=${1:-0.39.2}
rev=${2:-HEAD}
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
here=$root/harness/linux
dir=$root/target/upgrade-check
mkdir -p "$dir"
out=$(mktemp -d "$dir/run.XXXXXX")
echo "logs in $out"

target=aarch64-unknown-linux-musl
release=$dir/release-$version
archive=cellix-$target.tar.gz
if [[ ! -x $release/cellix ]]; then
    rm -rf "$release"
    mkdir -p "$release/files"
    gh release download "v$version" -R quill-27f/cellix -p "$archive" -p checksums.txt \
        -D "$release" --clobber
    # The archive as released, or nothing: a download that differs is never run.
    want=$(awk -v name="$archive" '$2 == name || $2 == "*" name { print $1 }' "$release/checksums.txt")
    got=$(shasum -a 256 "$release/$archive" | cut -d' ' -f1)
    if [[ -z $want || $want != "$got" ]]; then
        echo "FAIL: $archive's checksum is $got, checksums.txt says '${want}'" >&2
        exit 1
    fi
    echo "checksum ok: $got"
    tar -xzf "$release/$archive" -C "$release/files"
    found=$(find "$release/files" -type f -name cellix -perm -u+x | head -1)
    [[ -n $found ]] || { echo "FAIL: no cellix in $archive" >&2; exit 1; }
    mv "$found" "$release/cellix"
fi

image=cellix-linux-check:$(shasum "$here/image.sh" | cut -c1-12)
docker image inspect "$image" >/dev/null 2>&1 || image=rust:1-bookworm
echo "image $image, revision $(git -C "$root" rev-parse --short "$rev"), from $version"
status=0
git -C "$root" archive "$rev" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source="${CELLIX_UPGRADE_TARGET:-cellix-upgrade-target}",target=/cache/target \
    -v "$release/cellix:/old/cellix:ro" \
    -v "$here/upgrade-inner.py:/upgrade.py:ro" \
    -v "$here/image.sh:/image.sh:ro" \
    "$image" bash -c '
        set -uo pipefail
        mkdir -p /out
        [[ -e /etc/cellix-check-image ]] || bash /image.sh >&2
        useradd -m dev
        mkdir /home/dev/src
        chown dev:dev /home/dev/src /cache/target /out
        runuser -u dev -- tar -xf - -C /home/dev/src
        runuser -u dev -- env HOME=/home/dev PATH="$PATH" RUSTUP_HOME=/usr/local/rustup \
            CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target \
            bash -c "cd /home/dev/src && cargo build -q --locked -p cellix --bin cellix" >&2 ||
            { echo "FAIL: the build" >&2; exit 1; }
        runuser -u dev -- env HOME=/home/dev PATH=/home/dev/bin:/usr/bin:/bin TERM=xterm-256color \
            python3 -I /upgrade.py /old/cellix /cache/target/debug/cellix /out >&2
        result=$?
        tar -cf - -C /out . || exit 1
        exit "$result"
    ' | tar -xf - -C "$out" || status=$?
if [[ $status -eq 0 ]]; then
    echo "PASS: $version → this build, the old server stepped down, the edit and the agent kept"
else
    echo "FAIL (exit $status): see $out"
fi
exit "$status"
