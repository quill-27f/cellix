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
touch /etc/cellix-check-image
