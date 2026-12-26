#!/usr/bin/env bash
# Inside rust:1-bookworm. Set up as root, then unpack and test as dev.
set -euo pipefail
if [[ ${1:-} != --check ]]; then
    mkdir -p /out
    # The check's image has these already (harness/linux/image.sh); a plain rust image gets
    # them here.
    [[ -e /etc/cellix-check-image ]] || bash /image.sh
    useradd -m dev
    # Mount points start out owned by root. Never recursively chown a cache.
    mkdir /home/dev/src
    chown dev:dev /home/dev/src /cache/cargo /cache/target /out
    runuser -u dev -- tar -xf - -C /home/dev/src
    exec runuser -u dev -- env HOME=/home/dev PATH="$PATH" RUSTUP_HOME=/usr/local/rustup \
        CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target flock /cache/target/.cellix-check bash "$0" --check
fi

# Where the tree is and the logs go: the container's, or a test's (test-check.sh).
src=${CELLIX_CHECK_SRC:-/home/dev/src}
out=${CELLIX_CHECK_OUT:-/out}
cd "$src"
# Unpacked before the lock was had, the files would be older than what the run before built while
# this one waited, and cargo would take that run's artifacts as this tree's: an error that isn't
# in the tree, or a false green. From here on nothing else builds in this target.
find . -type f -exec touch {} +
git init -q .
git add -A
git -c user.email=t@t -c user.name=t commit -qm tree
# Desktop's smoke tests look for the CLI in the workspace target.
ln -s "$CARGO_TARGET_DIR" target
echo "jobs=$CARGO_BUILD_JOBS test_threads=$RUST_TEST_THREADS"
df -T "${CARGO_HOME:-$HOME/.cargo}" "$CARGO_TARGET_DIR" "$src" "$out"
# Stale units and incremental sessions out of the target first, under the check's lock, so
# no build is reading them (prune.sh). It held 68 GB on 2026-12-20, with nothing pruning it.
bash "${CELLIX_CHECK_PRUNE:-/prune.sh}" "$CARGO_TARGET_DIR" >"$out/prune.log" 2>&1 ||
    echo "prune failed (exit $?)" >>"$out/prune.log"
cat "$out/prune.log"
# One compile cache in the check's volume, inside cargo's (to-do #140): sccache
# is in the image at the Mac's version. A plain rust image has none, and builds as before.
if command -v sccache > /dev/null 2>&1; then
    export SCCACHE_DIR=${SCCACHE_DIR:-/cache/cargo/sccache} SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-3G}
    export RUSTC_WRAPPER=sccache
fi
status=0
check() {
    local file=$out/$1.log
    shift
    if ! "$@" >"$file" 2>&1; then
        status=1
        echo "$file failed"
        tail -30 "$file"
    fi
}
check fmt cargo fmt --all --check
check clippy cargo clippy --locked --workspace --all-targets -- -D warnings
check test cargo test --locked --workspace --no-fail-fast
check pty-inproc env CELLIX_SERVER=inproc cargo test --locked -p cellix --test pty
# Desktop's tests run this tree's CLI, at target/debug/cellix.
check cli cargo build --locked -p cellix --bin cellix
export CARGO_TARGET_DIR=/cache/target/desktop
# A Desktop step proves something only if cargo checked Desktop: in this image an unchanged
# desktop tree was taken as fresh even in a new target folder, and clippy and the tests passed
# on nothing (claude-dstate). Its main.rs touched first, cargo takes it as changed, and each step
# has to show its own proof in its own part of the log: Clippy that it took cellix-desktop up, which
# cargo says as Compiling where its build.rs is built too, as it names a package once; the
# tests that they compiled it and ran one that only cli-smoke builds. One look over the whole log
# let either stand for the other, and the last step's compile for both (codex-review on #342).
desktop() {
    touch desktop/src/main.rs
    check desktop-test bash harness/desktop-test.sh
    proved clippy '^ *(Checking|Compiling) cellix-desktop '
    proved test '^ *Compiling cellix-desktop '
    proved test '^test (.*::)?desktop_pixels_render_resize_and_copy_the_file_opened_by_mouse \.\.\. ok$'
}
# grep reads to the end, without -q: stopping at a match breaks awk's pipe, which pipefail takes
# for a failure.
proved() {
    if ! awk -v part="== desktop: $1" '/^== desktop: / { on = $0 == part; next } on' \
        "$out/desktop-test.log" | grep -E "$2" >/dev/null; then
        status=1
        echo "desktop $1 never said '$2': $out/desktop-test.log"
    fi
}
# By the script CI and harness/x desktop run, fmt and Clippy in it. This ran the tests without
# cli-smoke, where the ones that drive the CLI aren't built, so 0.41.3's red on GitHub's Linux
# was never seen here (to-do #342). harness/ci_parity.py keeps the three together.
desktop
grep -h '^test result:' "$out"/{test,pty-inproc,desktop-test}.log | grep -v 'ok. 0 passed' || true
if [[ -n ${RUSTC_WRAPPER:-} ]]; then
    sccache --show-stats 2>&1 | grep -E 'Compile requests|Cache hits  |Cache misses' || true
    sccache --stop-server > /dev/null 2>&1 || true
fi
echo "linux check exit $status"
exit "$status"
