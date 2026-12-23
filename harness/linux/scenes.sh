#!/usr/bin/env bash
# Desktop's scenes in the Linux container, on a virtual screen: Xvfb, with Mesa's software GL
# drawing what Desktop's glow renderer asks, so no window opens on the person's Mac (taking
# them here needed the person's yes each time). Called by harness/x scenes-linux under the guard.
#
#   harness/linux/scenes.sh TREE SCENE...
#
# The tree is built in the Linux check's image and volumes, as the check's own user and under
# its lock, so it never builds beside a check. Each scene's PNG, with its log, comes back into
# target/desktop-scenes as desktop-<scene>-linux.png: Desktop draws its own window buttons on
# Linux, which moves the page down, so the air check keeps Linux pictures apart from the Mac's.
set -euo pipefail
tree=$1
shift
[ "$#" -gt 0 ] || { echo "usage: harness/linux/scenes.sh TREE SCENE..." >&2; exit 2; }
root=$(git rev-parse --show-toplevel)
here=$root/harness/linux
out=$root/target/desktop-scenes
mkdir -p "$out"

# The check's image, with a virtual screen and Mesa's software GL on top, built once per
# version of both.
base=cellix-linux-check:$(shasum "$here/image.sh" | cut -c1-12)
if ! docker image inspect "$base" >/dev/null 2>&1; then
    printf 'FROM rust:1-bookworm\nCOPY image.sh /image.sh\nRUN bash /image.sh\n' |
        docker build --platform linux/arm64 -q -t "$base" -f - "$here" >/dev/null
fi
# pyright too, in a folder of its own, as the Mac whose pictures these stand beside has it:
# without it Desktop offers to install Python's language server, a card over the scene. A
# scene named SCENE+no-pyright is taken without it, as a Mac without pyright shows it.
screen='RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends xvfb xauth libgl1-mesa-dri libegl1 libgl1 libxcursor1 libxrandr2 libxi6 libxkbcommon-x11-0 nodejs npm >/dev/null && npm install -g --silent --prefix /opt/pyright pyright@1 >/dev/null'
image=cellix-linux-scenes:$(printf '%s\n%s\n' "$base" "$screen" | shasum | cut -c1-12)
if ! docker image inspect "$image" >/dev/null 2>&1; then
    printf 'FROM %s\n%s\n' "$base" "$screen" |
        docker build --platform linux/arm64 -q -t "$image" -f - "$here" >/dev/null
fi

took=$(mktemp -d "${TMPDIR:-/tmp}/scenes.XXXXXX")
trap 'rm -rf "$took"' EXIT
status=0
git archive "$tree" | docker run --rm --init -i --platform linux/arm64 \
    -e CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}" \
    --mount type=volume,source=cellix-server-linux-home,target=/cache/cargo,volume-nocopy \
    --mount type=volume,source=cellix-server-linux-target,target=/cache/target,volume-nocopy \
    -v "$here/scenes-inner.sh:/scenes.sh:ro" \
    "$image" bash -c 'bash /scenes.sh "$@" >&2; result=$?; tar -cf - -C /out . || exit 1; exit "$result"' \
    scenes "$@" | tar -xf - -C "$took" || status=$?
for scene in "$@"; do
    name=desktop-${scene/+/-}-linux
    rm -f "$out/$name.png" "$out/$name.scale" "$out/$name.log"
    for kind in png log scale; do
        [ ! -f "$took/desktop-${scene/+/-}.$kind" ] || cp "$took/desktop-${scene/+/-}.$kind" "$out/$name.$kind"
    done
    if [ -f "$out/$name.png" ]; then
        echo "$name"
    else
        echo "FAILED $name"
        [ ! -f "$out/$name.log" ] || tail -10 "$out/$name.log"
        status=1
    fi
done
exit "$status"
