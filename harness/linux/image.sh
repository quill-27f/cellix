#!/usr/bin/env bash
# What the Linux check needs on top of rust:1-bookworm. Built once into an image named after
# this file's hash (harness/linux/check.sh), so a check doesn't reach Debian's mirrors each run:
# twice on 2026-12-18 a mirror's dropped connection or mid-sync index failed a check.
set -euo pipefail
apt-get update -qq </dev/null
DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    git tmux python3 libgl1-mesa-dev libxkbcommon-dev libwayland-dev \
    libx11-dev libxcb-shape0-dev libxcb-xfixes0-dev libdbus-1-dev pkg-config \
    </dev/null >/dev/null
rustup component add clippy rustfmt </dev/null
# The tools the Mac's guard uses (to-do #140), at the versions the Mac has: a compile cache and
# a test runner that prints each test by name. Built here once, into the image, so a check
# neither builds them nor reaches for them; the cache itself is in the check's volume.
CARGO_HOME=/usr/local/cargo cargo install --locked sccache@0.22.0 cargo-nextest@0.9.154 </dev/null
touch /etc/cellix-check-image
