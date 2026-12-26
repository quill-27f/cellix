#!/usr/bin/env bash
# Exercise the host pipe without Docker, including an error after logs
# were written. Use an actual git tree and real tar on both ends.
set -euo pipefail
bash -n harness/linux/check-inner.sh
script=$PWD/harness/linux/check.sh
# The runner and image.sh are mounted from beside check.sh, wherever it's run from.
runner=$PWD/harness/linux/check-inner.sh
image_sh=$PWD/harness/linux/image.sh
prune_sh=$PWD/harness/linux/prune.sh
desktop_sh=$PWD/harness/desktop-test.sh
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
    # The trim after a prune, run on the Mac: recorded, and answered as the machine's fstrim
    # would, busybox's refusing -a with its usage.
    if [[ " $* " == *" --privileged "* ]]; then
        printf '%s\n' "$*" >> trimmed
        if [[ -n $busybox && " $* " == *" fstrim -av "* ]]; then
            echo "Usage: fstrim [-Vv] [-o OFS] [-l LEN] [-m MINLEN] MOUNTPOINT"
            return 1
        fi
        echo "/var/lib/docker: 2147483648 bytes trimmed"
        return 0
    fi
    local mounts=0
    while (( $# )); do
        case "$1" in
            -e) printf '%s\n' "$2" >> passed; shift ;;
            --mount) [[ $2 == type=volume,* ]] || return 2; mounts=$((mounts+1)); shift ;;
            -v) [[ $2 == "$runner:/check.sh:ro" || $2 == "$image_sh:/image.sh:ro" ||
                $2 == "$prune_sh:/prune.sh:ro" ]] || return 2; shift ;;
        esac
        shift
    done
    [[ $mounts == 2 ]] || return 2
    tar -xOf - sample > test.log || return 2
    echo "$pruned" > prune.log
    tar -cf - test.log prune.log || return 2
    return 17
}
busybox=
pruned="pruned 0: the Mac has 80 GB free and the target holds 22 GB"
result=0
( source "$script" "$tree" ) > paths || result=$?
test "$result" = 17
grep -qx CARGO_BUILD_JOBS passed
grep -qx RUST_TEST_THREADS passed
grep -qx CELLIX_CHECK_HOST_FREE_GB passed
grep -qx staged target/linux-check-"$tree"/run.*/test.log
test ! -e target/linux-check-"$tree"/src
# Nothing pruned, nothing to give back.
test ! -e trimmed

# When the container pruned, OrbStack's disk is trimmed on the Mac after, and the check's own
# result still stands.
pruned="pruned 3: 2 unit folders and 1 incremental sessions, as the Mac has 10 GB free, under 30"
result=0
( source "$script" "$tree" ) > paths || result=$?
test "$result" = 17
if [[ $(uname) == Darwin ]]; then
    grep -q -- '--privileged --pid=host .*--entrypoint nsenter .* -t 1 -m -- fstrim -av' trimmed
    test "$(wc -l < trimmed)" -eq 1
else
    test ! -e trimmed
fi

# OrbStack's machine has had busybox's fstrim, which takes one mount point and no -a: its usage
# came back and the disk image stayed as it was (claude-2, 2026-12-21). Docker's is trimmed.
if [[ $(uname) == Darwin ]]; then
    rm -rf trimmed target/linux-check-"$tree"
    busybox=1
    result=0
    ( source "$script" "$tree" ) > paths || result=$?
    test "$result" = 17
    grep -q -- ' -t 1 -m -- fstrim -av$' trimmed
    grep -q -- ' -t 1 -m -- fstrim -v /var/lib/docker$' trimmed
    grep -q '^/var/lib/docker: 2147483648 bytes trimmed$' target/linux-check-"$tree"/run.*/prune.log
    ! grep -q 'trim failed' target/linux-check-"$tree"/run.*/prune.log || exit 1
    busybox=
fi

# Inside: a Desktop step that never checked Desktop proved nothing. In the check's image an
# unchanged desktop tree was taken as fresh, so clippy and the tests ran on nothing and passed
# (claude-dstate). With a cargo that prints nothing, the check fails, naming the step; where each
# step says its own it passes, and Desktop's main.rs was touched first, so cargo can't take it as
# fresh. No step's word stands for another's: each is left out in turn below.
inner() {
    local said=$1 src=$work/inner-src out=$work/inner-out bin=$work/inner-bin
    rm -rf "$src" "$out" "$bin"
    mkdir -p "$src/desktop/src" "$src/crates/one/src" "$src/harness" "$out" "$bin" "$work/inner-target"
    echo 'fn main() {}' > "$src/desktop/src/main.rs"
    cp "$desktop_sh" "$src/harness/"
    echo 'pub fn one() {}' > "$src/crates/one/src/lib.rs"
    touch -t 200001010000 "$src/desktop/src/main.rs" "$src/crates/one/src/lib.rs"
    # The first call of all notes a file older than this test, as cargo would take it as fresh.
    rm -f "$work/called" "$work/stale"
    cat > "$bin/cargo" <<EOF
#!/bin/sh
if [ ! -e "$work/called" ]; then
    echo "\$*" > "$work/called"
    find "$src/crates" "$src/desktop" -type f ! -newer "$work/passed" > "$work/stale"
fi
EOF
    printf '%s\n' "$said" >> "$bin/cargo"
    printf '#!/bin/sh\n' > "$bin/df"
    chmod +x "$bin/cargo" "$bin/df"
    CELLIX_CHECK_SRC=$src CELLIX_CHECK_OUT=$out CARGO_TARGET_DIR=$work/inner-target \
        CELLIX_CHECK_PRUNE=$prune_sh CELLIX_CHECK_HOST_FREE_GB=80 \
        CARGO_BUILD_JOBS=1 RUST_TEST_THREADS=1 PATH="$bin:$PATH" \
        bash "$runner" --check > "$work/inner.txt" 2>&1
}
# A cargo that says what's named of: checking (Clippy; built, where it built build.rs too), compiling and ran (the tests), plain (the
# build without cli-smoke compiling).
says() {
    echo "said=' $* '"
    cat <<'EOF'
case "$*" in *desktop/Cargo.toml*) ;; *) exit 0 ;; esac
say() { case "$said" in *" $1 "*) echo "$2" ;; esac; }
case "$*" in
    clippy*) say checking '    Checking cellix-desktop v0.0.0 (/src/desktop)' >&2
        say built '   Compiling cellix-desktop v0.0.0 (/src/desktop)' >&2 ;;
    test*--no-run*) say plain '   Compiling cellix-desktop v0.0.0 (/src/desktop)' >&2 ;;
    test*)
        say compiling '   Compiling cellix-desktop v0.0.0 (/src/desktop)' >&2
        say long "$(seq -f 'test a_test_of_many_%g ... ok' 20000)"
        say ran 'test terminal::desktop_pixels_render_resize_and_copy_the_file_opened_by_mouse ... ok'
        say failed 'test terminal::desktop_pixels_render_resize_and_copy_the_file_opened_by_mouse ... FAILED' ;;
esac
EOF
}
# What's wrong with a run that says only this: the steps the check names, or nothing.
unproved() {
    local result=0
    inner "$(says "$@")" || result=$?
    grep -oE "^desktop (clippy|test) never said '[^']*(Compiling|_mouse)" "$work/inner.txt" |
        sed -E "s/^desktop ([a-z]+) .*(Compiling|_mouse)$/\1 \2/" | paste -sd, - || true
    if grep -q '^desktop .* never said' "$work/inner.txt"; then test "$result" != 0; else test "$result" = 0; fi
}
wants() {
    local want=$1 got
    shift
    got=$(unproved "$@")
    [[ $got == "$want" ]] || { echo "said '$*': wanted '$want', got '$got'"; cat "$work/inner.txt"; exit 1; }
}
wants 'clippy Compiling,test Compiling,test _mouse'
wants 'test Compiling,test _mouse' checking
wants 'test Compiling,test _mouse' built plain
wants 'clippy Compiling' compiling ran
wants 'clippy Compiling,test Compiling,test _mouse' plain
wants 'test Compiling' checking ran plain
wants 'test _mouse' checking compiling plain
wants 'test _mouse' checking compiling failed plain
wants '' checking compiling ran plain
wants '' built compiling ran plain
# A long log is read to its end: a look that stopped at its first match broke the pipe before it,
# and a good run failed (codex-review on #342).
wants '' checking compiling long ran plain
test "$(find "$work/inner-src/desktop/src/main.rs" -newer "$work/passed")" != ""
# And the target was pruned first, under the check's lock, before any build.
grep -q '^pruned 0: the Mac has 80 GB free' "$work/inner-out/prune.log"
grep -q '^pruned 0:' "$work/inner.txt"

# A tree is unpacked before the lock on the target is had, so what the run before built meanwhile
# is newer than its files and passed for theirs: 24 errors that weren't in the tree (2026-12-26).
# Every file is touched once the lock is held, before the first build.
test -s "$work/called"
if [[ -s $work/stale ]]; then echo "older than what a run before may have built:"; cat "$work/stale"; exit 1; fi
# The two others build only in their images: the line stands in them, before any build.
for other in windows scenes; do
    awk '/^find \. -type f -exec touch \{\} \+$/ { touched = 1 }
        /^ *(check .*)?cargo (build|check) / && !touched { exit 1 }
        END { if (!touched) exit 1 }' "$(dirname "$runner")/$other-inner.sh" ||
        { echo "$other-inner.sh builds files it hasn't touched under the lock"; exit 1; }
done
