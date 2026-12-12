#!/usr/bin/env bash
# The desktop uses OpenGL and the host's X11 or Wayland session. The standalone
# CLI remains static on Linux and needs none of these libraries at runtime.
set -euo pipefail
sudo apt-get update
sudo apt-get install -y --no-install-recommends \
  libgl1-mesa-dev libxkbcommon-dev libwayland-dev libx11-dev libxcb-shape0-dev \
  libxcb-xfixes0-dev libdbus-1-dev pkg-config
