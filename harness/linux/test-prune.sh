#!/usr/bin/env bash
# harness/linux/prune.sh on a made-up target: what it removes, what it leaves, and when it
# prunes at all. Runs on the Mac and in the check's image alike.
set -euo pipefail
prune=$PWD/harness/linux/prune.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
t=$work/target
aged() { # seconds paths...: last written that long ago
  python3 -I -c 'import os, sys, time
t = time.time() - float(sys.argv[1])
for p in sys.argv[2:]: os.utime(p, (t, t))' "$@"
}
day=86400
make() {
  rm -rf "$t" "$work/outside"
  for p in debug desktop/debug; do
    mkdir -p "$t/$p/build/crate" "$t/$p/incremental/cellix-1"
    : > "$t/$p/.cargo-lock"
    # Stale: nothing in it written for a day.
    mkdir -p "$t/$p/build/crate/0123456789abcdef/out"
    : > "$t/$p/build/crate/0123456789abcdef/out/lib.rlib"
    aged $((2 * day)) "$t/$p/build/crate/0123456789abcdef/out/lib.rlib" \
      "$t/$p/build/crate/0123456789abcdef/out" "$t/$p/build/crate/0123456789abcdef"
    # Made two days ago, but a build wrote into it an hour ago: still in use.
    mkdir -p "$t/$p/build/crate/fedcba9876543210/out"
    : > "$t/$p/build/crate/fedcba9876543210/out/lib.rlib"
    aged 3600 "$t/$p/build/crate/fedcba9876543210/out/lib.rlib"
    aged $((2 * day)) "$t/$p/build/crate/fedcba9876543210"
    # A crate built once, two days ago, that every build since found fresh: still in use.
    mkdir -p "$t/$p/build/lonely/aaaaaaaaaaaaaaaa/out"
    aged $((2 * day)) "$t/$p/build/lonely/aaaaaaaaaaaaaaaa/out" "$t/$p/build/lonely/aaaaaaaaaaaaaaaa"
    # Sixteen characters but no hash, and the older layout's build/<crate>-<hash>/out.
    mkdir -p "$t/$p/build/crate/not-a-hash-name!" "$t/$p/build/crate-0123456789abcdef/out"
    aged $((2 * day)) "$t/$p/build/crate/not-a-hash-name!" "$t/$p/build/crate-0123456789abcdef/out"
    mkdir "$t/$p/incremental/cellix-1/s-old" "$t/$p/incremental/cellix-1/s-new"
    aged 7200 "$t/$p/incremental/cellix-1/s-old"
  done
  # Looks like a profile but cargo never built there (no .cargo-lock).
  mkdir -p "$t/tmp/debug/build/crate/0123456789abcdef"
  aged $((2 * day)) "$t/tmp/debug/build/crate/0123456789abcdef"
  mkdir -p "$t/tmp/debug/build/crate/fedcba9876543210"
  # A profile through a link, to somewhere outside the target.
  mkdir -p "$work/outside/debug/build/crate/0123456789abcdef"
  : > "$work/outside/debug/.cargo-lock"
  aged $((2 * day)) "$work/outside/debug/build/crate/0123456789abcdef"
  mkdir -p "$work/outside/debug/build/crate/fedcba9876543210"
  ln -s "$work/outside" "$t/linked"
}
fail() { echo "test-prune: $*" >&2; exit 1; }
there() { [ -e "$t/$1" ] || fail "removed $1, which should stay"; }
gone() { [ ! -e "$t/$1" ] || fail "left $1, which should go"; }
untouched() {
  for p in debug desktop/debug; do
    there "$p/build/crate/0123456789abcdef"
    there "$p/incremental/cellix-1/s-old"
    there "$p/build/lonely/aaaaaaaaaaaaaaaa"
  done
}

# Plenty free on the Mac and a small target: nothing goes.
make
said=$(CELLIX_CHECK_HOST_FREE_GB=100 bash "$prune" "$t")
case $said in "pruned 0:"*) ;; *) fail "pruned with room: $said" ;; esac
untouched

# A Mac whose disk can't be read, and a small target: nothing goes either.
said=$(CELLIX_CHECK_HOST_FREE_GB= bash "$prune" "$t")
case $said in "pruned 0:"*) ;; *) fail "pruned on an unread disk: $said" ;; esac
untouched

# The Mac under the guard's floor: the stale units and sessions go, in both profiles.
for why in "CELLIX_CHECK_HOST_FREE_GB=10" "CELLIX_CHECK_HOST_FREE_GB=100 CELLIX_CHECK_TARGET_GB=-1"; do
  make
  said=$(env $why bash "$prune" "$t")
  case $said in "pruned 4: 2 unit folders and 2 incremental sessions"*) ;; *) fail "$why: $said" ;; esac
  for p in debug desktop/debug; do
    gone "$p/build/crate/0123456789abcdef"
    gone "$p/incremental/cellix-1/s-old"
    there "$p/build/crate/fedcba9876543210/out/lib.rlib"
    there "$p/build/lonely/aaaaaaaaaaaaaaaa/out"
    there "$p/build/crate/not-a-hash-name!"
    there "$p/build/crate-0123456789abcdef/out"
    there "$p/incremental/cellix-1/s-new"
    there "$p/.cargo-lock"
  done
  there "tmp/debug/build/crate/0123456789abcdef"
  [ -e "$work/outside/debug/build/crate/0123456789abcdef" ] || fail "followed a link out of the target"
done
echo "test-prune: ok"
