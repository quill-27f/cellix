#!/bin/bash
# Runs inside the cellix-linux-browser image, as root, started by harness/linux/browser.sh: an SSH
# server for the "ssh" run, then the terminal browser's input and emulation proofs as a user who
# is not root, on an Xvfb display.
set -eu
install -m 755 /src/target/linux/debug/cellix /usr/local/bin/cellix
install -d -m 700 -o tester -g tester /home/tester/.ssh
su tester -c 'ssh-keygen -q -t ed25519 -N "" -f /home/tester/.ssh/id && cp /home/tester/.ssh/id.pub /home/tester/.ssh/authorized_keys && chmod 600 /home/tester/.ssh/authorized_keys'
/usr/sbin/sshd -e -o AllowTcpForwarding=yes
for _ in $(seq 20); do (echo > /dev/tcp/127.0.0.1/22) 2>/dev/null && break; sleep 0.25; done
modes=${1:-"process ssh"}
exec su tester -c "export CELLIX_SSH_KEY=/home/tester/.ssh/id ONLY_EMULATION=${ONLY_EMULATION:-} PROBE=${PROBE:-}; cd /tmp && xvfb-run -a -s '-screen 0 1280x800x24' python3 -I /src/harness/live/terminal_input.py /usr/local/bin/cellix $modes"
