#!/bin/bash
# The page-check proof through the terminal browser on Linux, on the process server and over SSH:
# headless Electron (the terminal-browser's own build) on Xvfb in a Docker container, with the
# Linux CLI built by harness/linux/build.sh. Run through the guard: harness/x browser-linux.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
here=$root/harness/linux
[ -x "$root/target/linux/debug/cellix" ] || { echo "build the Linux CLI first: harness/guard.sh -- harness/linux/build.sh" >&2; exit 2; }
image=cellix-linux-browser:$(shasum "$here/browser.Dockerfile" | cut -c1-12)
if ! docker image inspect "$image" >/dev/null 2>&1; then
    docker build --platform linux/arm64 -q -t "$image" -f "$here/browser.Dockerfile" "$here" >/dev/null
fi
exec docker run --rm --init -e ONLY_EMULATION="${ONLY_EMULATION:-}" -e PROBE="${PROBE:-}" --platform linux/arm64 -v "$root:/src:ro" "$image" bash /src/harness/linux/browser-inner.sh "${*:-process ssh}"
