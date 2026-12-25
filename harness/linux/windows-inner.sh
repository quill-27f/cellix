#!/usr/bin/env bash
# Inside the Windows check's image (harness/linux/windows-check.sh): set up as root, then
# compile as the check's user, under the check's lock.
set -euo pipefail
if [[ ${1:-} != --check ]]; then
    mkdir -p /out
    id dev >/dev/null 2>&1 || useradd -m dev
    mkdir -p /home/dev/src
    chown dev:dev /home/dev/src /cache/cargo /cache/target /out
    runuser -u dev -- tar -xf - -C /home/dev/src
    exec runuser -u dev -- env HOME=/home/dev PATH="$PATH" RUSTUP_HOME=/usr/local/rustup \
        CARGO_HOME=/cache/cargo CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS" \
        flock /cache/target/.cellix-check bash "$0" --check
fi
cd /home/dev/src
# Unpacked before the lock was had, the files would be older than what the run before built while
# this one waited, and cargo would take that run's artifacts as this tree's: an error that isn't
# in the tree, or a false green. From here on nothing else builds in this target.
find . -type f -exec touch {} +
export CARGO_TARGET_DIR=/cache/target/windows
export CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc
export CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++
export AR_x86_64_pc_windows_gnu=x86_64-w64-mingw32-ar
if command -v sccache > /dev/null 2>&1; then
    export SCCACHE_DIR=/cache/cargo/sccache SCCACHE_CACHE_SIZE=3G RUSTC_WRAPPER=sccache
fi
status=0
check() {
    local name=$1
    shift
    if ! "$@" >"/out/$name.log" 2>&1; then
        status=1
        echo "$name failed"
        # Not its whole log: head ends the pipe early, which pipefail would take as a failure
        # and end the check before its next step.
        grep -E '^(error|warning: unused)' -A8 "/out/$name.log" | head -80 || true
    fi
}
target=x86_64-pc-windows-gnu
check workspace cargo check --locked --keep-going --workspace --all-targets --target "$target"
CARGO_TARGET_DIR=/cache/target/windows-desktop \
    check desktop cargo check --locked --keep-going --manifest-path desktop/Cargo.toml --all-targets --target "$target"
exit "$status"
