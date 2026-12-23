#!/bin/sh
# 0.39.2's window checks, one script that ends by itself. Windows take focus and typing lands in
# them, so it runs for real only when the person has said so (AGENTS.md).
#
#   windows_0392.sh --trial   no window, key or click: builds, then every key the checks send is
#                             checked against drive's table, helpers and the Desktop and Cellix
#                             are looked for, a scratch home and local servers come up and go down
#   windows_0392.sh           the checks. It takes both guard slots first, so nobody else waits
#                             behind it, then shows a 5 s notice, then runs, in this order:
#     1  the store button on a page of its own on 127.0.0.1 (about 20 s), window behind
#        everything, takes no pointer, never key
#     2  the same on the real Chrome Web Store (about 15-60 s, needs the network)
#     3  the half-loaded page and the empty tab, pictures of the app's own window (about 25 s)
#     4  the extension link box, last: it takes the keyboard and the clipboard, which comes back
#        (about 40 s)
# Steps 3 and 4 stop, sending nothing, when the app under test isn't in front before a key.
# The Desktop under test is this tree's own build (with the visual feature), never
# /Applications/Cellix.app. Pictures are only of the app's own window.
self=$(cd "$(dirname "$0")" && pwd)/$(basename "$0")
cd "$(dirname "$0")/../.." || exit 1
root=$(pwd)
export HAND_DESKTOP=$root/desktop/target/debug/cellix-desktop
cli=$root/target/debug/cellix
hand() { python3 -I harness/live/hand.py "$cli" "$HAND_DESKTOP" "$root/target/hand" "$@"; }
store() { python3 -I harness/live/scene_home.py python3 -I harness/live/browser_store_button.py "$@"; }

if [ "${1:-}" = --inside ]; then
  msg="Cellix test windows open in 5 s and type for about two minutes. Keep your hands off the keyboard."
  echo "windows_0392: $msg"
  osascript -e "display notification \"$msg\" with title \"Cellix checks\"" >/dev/null 2>&1
  sleep 5
  status=0
  step() {
    name=$1; shift
    start=$(date +%s)
    "$@"; code=$?
    echo "windows_0392: $name exit $code in $(( $(date +%s) - start )) s"
    [ "$code" = 0 ] || status=1
  }
  step store-local store --local
  step store-real store
  step loading-line hand desktop-loading-line
  step extension-link hand desktop-extension-link
  echo "pictures and report: $root/target/hand"
  exit $status
fi

harness/guard.sh -- cargo build -q -p cellix || exit $?
harness/guard.sh -- cargo build -q --manifest-path desktop/Cargo.toml --locked --features visual || exit $?
if [ "${1:-}" = --trial ]; then
  status=0
  store --trial || status=1
  hand --trial || status=1
  cat "$root/target/hand/report.txt"
  echo "windows_0392: trial $([ $status = 0 ] && echo ok || echo FAILED); no window was opened"
  exit $status
fi

# Both slots before anything shows: one job holds the second, the checks run inside the first.
hold=$(mktemp -d /tmp/cxw.XXXXXX)
trap 'touch "$hold/done"; wait; rm -rf "$hold"' EXIT
harness/guard.sh --label windows-hold --timeout 1500 -- sh -c \
  "touch '$hold/second'; while [ ! -e '$hold/done' ]; do sleep 1; done" &
while [ ! -e "$hold/second" ]; do sleep 1; done
harness/guard.sh --gpu --label windows --timeout 900 -- sh "$self" --inside
