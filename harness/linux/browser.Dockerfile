# The Linux fixture for the terminal browser: its own Electron build, Xvfb for a display it can
# paint on, and an SSH server so a session can come in the way a remote one does. Built by
# harness/linux/browser.sh. The terminal-browser tarball is the one its installer fetches, at the
# version and checksum pinned below, so the image is the same each time.
FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates curl python3 xvfb xauth openssh-server openssh-client \
      libnss3 libgtk-3-0 libasound2 libgbm1 libxss1 libxtst6 libdrm2 procps \
    && rm -rf /var/lib/apt/lists/*
ARG TB_URL=https://terminal-browser.sh/install/dl/stable/v0.19.0/terminal-browser-linux-arm64.tar.gz
ARG TB_SHA=3788d15c0c80c9db25e0acc4532a7f250b0c692079a8c9aaa517c4bf2d2d644f
RUN curl -fL --retry 3 -o /tmp/tb.tgz "$TB_URL" \
    && echo "$TB_SHA  /tmp/tb.tgz" | sha256sum -c - \
    && mkdir /opt/terminal-browser \
    && tar -xzf /tmp/tb.tgz -C /opt/terminal-browser --strip-components 1 \
    && rm /tmp/tb.tgz \
    && printf '#!/bin/sh\nexec /opt/terminal-browser/bin/terminal-browser "$@"\n' > /usr/local/bin/terminal-browser \
    && chmod +x /usr/local/bin/terminal-browser
# A user who is not root, as the harness expects (Electron's sandbox is off for it already).
RUN useradd -m -s /bin/bash tester && mkdir -p /run/sshd
