#!/usr/bin/env bash
# Inside the scenes image (harness/linux/scenes.sh): set up as root, then build and take each
# scene as the check's user, under the check's lock.
set -euo pipefail
if [[ ${1:-} != --take ]]; then
    mkdir -p /out
    id dev >/dev/null 2>&1 || useradd -m dev
    mkdir -p /home/dev/src
    chown dev:dev /home/dev/src /cache/cargo /cache/target /out
    runuser -u dev -- tar -xf - -C /home/dev/src
    exec runuser -u dev -- env HOME=/home/dev PATH="$PATH" RUSTUP_HOME=/usr/local/rustup \
        CARGO_HOME=/cache/cargo CARGO_TARGET_DIR=/cache/target CARGO_BUILD_JOBS="$CARGO_BUILD_JOBS" \
        flock /cache/target/.cellix-check bash "$0" --take "$@"
fi
shift
cd /home/dev/src
# Unpacked before the lock was had, the files would be older than what the run before built while
# this one waited, and cargo would take that run's artifacts as this tree's: an error that isn't
# in the tree, or a false green. From here on nothing else builds in this target.
find . -type f -exec touch {} +
git init -q . && git add -A && git -c user.email=t@t -c user.name=t commit -qm tree
# Desktop's scenes start the CLI from the workspace's target, as on the Mac.
ln -s "$CARGO_TARGET_DIR" target
if command -v sccache > /dev/null 2>&1; then
    export SCCACHE_DIR=/cache/cargo/sccache SCCACHE_CACHE_SIZE=3G RUSTC_WRAPPER=sccache
fi
cargo build --locked -q -p cellix
CARGO_TARGET_DIR=/cache/target/desktop cargo build --locked -q --manifest-path desktop/Cargo.toml \
    --features visual
desktop=/cache/target/desktop/debug/cellix-desktop
# A screen the size of a large one; the scale the Mac's pictures are taken at.
Xvfb :99 -screen 0 3840x2400x24 -nolisten tcp >/out/xvfb.log 2>&1 &
export DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 WINIT_X11_SCALE_FACTOR=${SCENE_SCALE:-2} WINIT_UNIX_BACKEND=x11
for _ in $(seq 50); do [ -e /tmp/.X11-unix/X99 ] && break; sleep 0.1; done
status=0
for asked in "$@"; do
    # SCENE+no-pyright: the scene with no Python language server on the PATH.
    scene=${asked%+no-pyright}
    path=/opt/pyright/bin:$PATH
    [ "$scene" = "$asked" ] || path=$PATH
    picture=desktop-${asked/+/-}
    capture=EFRAME_SCREENSHOT_TO
    case "$scene" in browser|browser-*|bar-hover-*|tree-header-hover-*|offer-hover-*|monitor*) capture=CELLIX_SCENE_CAPTURE ;; esac
    old=""
    case "$scene" in offer-*) old=CELLIX_VERSION_FOR_TEST=0.38.0 ;; esac
    machine=""
    box=""
    case "$scene" in
        monitor-over) machine=CELLIX_SCENE_MACHINE=over ;;
        # More workspaces than the window holds, for its end.
        monitor-end) machine=CELLIX_SCENE_MACHINE=many ;;
        # A Linux box, with the made-up ID the scene's Vitrine machine `orchard` answers.
        monitor-whole*)
            machine=CELLIX_SCENE_MACHINE=whole
            box=CELLIX_SCENE_BOX=orchard=00c0ffee-0000-4000-8000-000000000390 ;;
        monitor*) machine=CELLIX_SCENE_MACHINE=short ;;
    esac
    # The Machine page's CLI is looked for beside Desktop, which is built apart, then on the PATH.
    [ -z "$machine" ] || path=$PWD/target/debug:$path
    env PATH="$path" ${old:+"$old"} ${machine:+"$machine"} ${box:+"$box"} "$capture=/out/$picture.png" timeout 120 \
        python3 -I harness/live/scene_home.py "$desktop" --visual="$scene" \
        >"/out/$picture.log" 2>&1 || status=1
done
exit "$status"
