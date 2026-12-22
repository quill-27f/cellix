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
export CARGO_TARGET_DIR=/cache/target/desktop
# A Desktop step proves something only if cargo checked Desktop: in this image an unchanged
# desktop tree was taken as fresh even in a new target folder, and clippy and the tests passed
# on nothing (claude-dstate). Its main.rs touched first, cargo takes it as changed, and a step
# whose log never says it checked or compiled cellix-desktop fails.
desktop() {
    local name=$1
    touch desktop/src/main.rs
    check "$@"
    if ! grep -Eq '^ *(Checking|Compiling) cellix-desktop ' "$out/$name.log"; then
        status=1
        echo "$name never checked cellix-desktop: $out/$name.log"
    fi
}
desktop desktop-test cargo test --manifest-path desktop/Cargo.toml --locked
desktop desktop-clippy cargo clippy --manifest-path desktop/Cargo.toml --locked \
    --all-targets --features cli-smoke -- -D warnings
grep -h '^test result:' "$out"/{test,pty-inproc,desktop-test}.log | grep -v 'ok. 0 passed' || true
if [[ -n ${RUSTC_WRAPPER:-} ]]; then
    sccache --show-stats 2>&1 | grep -E 'Compile requests|Cache hits  |Cache misses' || true
    sccache --stop-server > /dev/null 2>&1 || true
fi
echo "linux check exit $status"
exit "$status"
