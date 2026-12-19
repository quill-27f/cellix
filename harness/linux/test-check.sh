#!/usr/bin/env bash
# Exercise the host pipe without Docker, including an error after logs
# were written. Use an actual git tree and real tar on both ends.
set -euo pipefail
bash -n harness/linux/check-inner.sh
script=$PWD/harness/linux/check.sh
# The runner and image.sh are mounted from beside check.sh, wherever it's run from.
runner=$PWD/harness/linux/check-inner.sh
image_sh=$PWD/harness/linux/image.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_COMMON_DIR
git init --template= -q
echo staged > sample
git add sample
tree=$(git write-tree)
echo unstaged > sample
export CARGO_BUILD_JOBS=2 RUST_TEST_THREADS=1
docker() {
    # The check's image is there already, so the run goes straight to it.
    [[ $1 == image ]] && return 0
    local mounts=0
    while (( $# )); do
        case "$1" in
            -e) printf '%s\n' "$2" >> passed; shift ;;
            --mount) [[ $2 == type=volume,* ]] || return 2; mounts=$((mounts+1)); shift ;;
            -v) [[ $2 == "$runner:/check.sh:ro" || $2 == "$image_sh:/image.sh:ro" ]] || return 2; shift ;;
        esac
        shift
    done
    [[ $mounts == 2 ]] || return 2
    tar -xOf - sample > test.log || return 2
    tar -cf - test.log || return 2
    return 17
}
result=0
( source "$script" "$tree" ) > paths || result=$?
test "$result" = 17
grep -qx CARGO_BUILD_JOBS passed
grep -qx RUST_TEST_THREADS passed
grep -qx staged target/linux-check-"$tree"/run.*/test.log
test ! -e target/linux-check-"$tree"/src
