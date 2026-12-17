#!/usr/bin/env bash
# Inside rust:1-bookworm. Set up as root, then unpack and test as dev.
set -euo pipefail
if [[ ${1:-} != --check ]]; then
    mkdir -p /out
    apt-get update -qq </dev/null
    DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
        git tmux python3 libgl1-mesa-dev libxkbcommon-dev libwayland-dev \
        libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libdbus-1-dev pkg-config \
        </dev/null >/dev/null
    rustup component add clippy rustfmt </dev/null
    useradd -m dev
    # Mount points start out owned by root. Never recursively chown a cache.
    mkdir /home/dev/src
    chown dev:dev /home/dev/src /cache/cargo /cache/target /out
    runuser -u dev -- tar -xf - -C /home/dev/src
    exec runuser -u dev -- env HOME=/home/dev PATH="$PATH" RUSTUP_HOME=/usr/local/rustup \
        CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target flock /cache/target/.cellix-check bash "$0" --check
fi

cd /home/dev/src
git init -q .
git add -A
git -c user.email=t@t -c user.name=t commit -qm tree
# Desktop's smoke tests look for the CLI in the workspace target.
ln -s "$CARGO_TARGET_DIR" target
echo "jobs=$CARGO_BUILD_JOBS test_threads=$RUST_TEST_THREADS"
df -T "$CARGO_HOME" "$CARGO_TARGET_DIR" /home/dev/src /out
status=0
check() {
    local file=/out/$1.log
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
check desktop-test cargo test --manifest-path desktop/Cargo.toml --locked
check desktop-clippy cargo clippy --manifest-path desktop/Cargo.toml --locked \
    --all-targets --features cli-smoke -- -D warnings
grep -h '^test result:' /out/{test,pty-inproc,desktop-test}.log | grep -v 'ok. 0 passed' || true
echo "linux check exit $status"
exit "$status"
