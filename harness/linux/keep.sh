#!/bin/bash
# Keep Running on Linux under a real systemd. In an OrbStack machine (Debian, systemd as its
# init), a person logs in over SSH, runs Cellix on a folder and holds a program in its side
# pane, then the login ends as an SSH logout does, and the held program is looked for. Three
# ways a machine can be set up, each with what Cellix's design says happens (apart.rs):
#
#   linger on,  KillUserProcesses=yes   kept: the host runs in a scope under the person's
#                                       own systemd, which outlives their logins
#   linger off, KillUserProcesses=no    kept: a session of its own, which logind leaves
#   linger off, KillUserProcesses=yes   ended: nothing a person starts outlives the login
#                                       (Cellix offers to turn lingering on)
#
# Where it's kept, a new login's Cellix on the folder lists it again. The logout is the SSH
# connection dropping, as when the laptop closes or the terminal quits.
#
#   harness/linux/keep.sh [out folder]      (needs harness/linux/build.sh's target/linux first)
#
# The machine is CELLIX_LINUX_MACHINE (cellix-systemd), made if missing, and the person logging
# in is a user of the check's own there, cxcheck: OrbStack turns lingering back on for its own
# user whenever it runs a command as them. logind's setting is put back after.
# Exit 0 when every case did what the design says.
set -u
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$root/target/linux-keep}
machine=${CELLIX_LINUX_MACHINE:-cellix-systemd}
built=$root/target/linux/debug/cellix
mkdir -p "$out"
[ -x "$built" ] || { echo "keep: no Linux build at $built; run harness/linux/build.sh through the guard"; exit 2; }

if ! orb list 2>/dev/null | grep -q "^$machine "; then
  orb create debian:bookworm "$machine" || exit 2
fi
asroot() { orb -m "$machine" -u root "$@"; }
asroot sh -c 'command -v python3 >/dev/null && command -v sshd >/dev/null ||
  { apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq python3 openssh-server procps; }' > /dev/null 2>&1
asroot systemctl enable --now ssh > /dev/null 2>&1
# The CLI and the window script are copied where the check's person can read them, and they
# log in over SSH with root's key, through PAM and logind as a person does.
user=cxcheck
asroot sh -c "id $user >/dev/null 2>&1 || useradd -m -s /bin/bash $user
  test -f /root/.ssh/id_ed25519 || ssh-keygen -q -t ed25519 -N '' -f /root/.ssh/id_ed25519
  mkdir -p /home/$user/.ssh && cp /root/.ssh/id_ed25519.pub /home/$user/.ssh/authorized_keys
  chown -R $user: /home/$user/.ssh && chmod 700 /home/$user/.ssh && chmod 600 /home/$user/.ssh/authorized_keys
  mkdir -p /opt/cellix-check && cp '$built' '$root/harness/linux/window.py' /opt/cellix-check/
  chmod 755 /opt/cellix-check /opt/cellix-check/*"
cellix=/opt/cellix-check/cellix
window=/opt/cellix-check/window.py
login() { asroot ssh -o StrictHostKeyChecking=no -o BatchMode=yes "$@"; }
echo "keep: $(asroot "$cellix" --version) in $machine ($(asroot sh -c '. /etc/os-release; echo $PRETTY_NAME'), systemd $(asroot sh -c 'systemctl --version | head -1 | cut -d" " -f2'))"

status=0
check() { # name linger kill expected
  name=$1 linger=$2 kill=$3 expected=$4
  asroot sh -c "mkdir -p /etc/systemd/logind.conf.d &&
    printf '[Login]\nKillUserProcesses=$kill\n' > /etc/systemd/logind.conf.d/cellix-check.conf &&
    systemctl restart systemd-logind"
  if [ "$linger" = on ]; then asroot loginctl enable-linger "$user"; else asroot loginctl disable-linger "$user"; fi
  # Lingering off stops the person's systemd at their last logout: none is left from before.
  [ "$linger" = on ] || { asroot systemctl stop "user@$(asroot id -u $user).service" 2>/dev/null; sleep 1; }
  folder=$(asroot su $user -c 'mktemp -d /tmp/cxl.XXXXXX')
  asroot su $user -c "echo hello > $folder/hello.txt"
  mark=$((70000 + RANDOM % 9999))
  before=$(asroot loginctl list-sessions --no-legend | awk '{ print $1 }' | sort)
  # The login, over SSH, kept open in the background as a person's terminal would be.
  login -tt "$user@localhost" "XDG_CACHE_HOME=$folder/.cache python3 $window $cellix $folder $mark" \
    > "$out/$name.window" 2>&1 &
  ssh_pid=$!
  for _ in $(seq 120); do grep -q '"held"' "$out/$name.window" 2>/dev/null && break; sleep 0.5; done
  said=$(grep -o '{"run".*}' "$out/$name.window" | tail -1)
  session=$(comm -13 <(echo "$before") <(asroot loginctl list-sessions --no-legend | awk '{ print $1 }' | sort) | head -1)
  held=$(asroot pgrep -u $user -f "^sleep $mark\$" | head -1)
  if [ -z "$held" ] || [ -z "$session" ]; then
    echo "FAILED  $name: nothing held (session ${session:-none}): $(tail -c 400 "$out/$name.window")"
    status=1
  else
    # The logout: the SSH connection goes, as when a laptop closes or the terminal quits.
    # sshd hangs up the login and PAM closes its session, and logind, with KillUserProcesses,
    # ends every process left in it (`loginctl terminate-session` would end them all however
    # logind is set). With lingering off the person's own systemd stops UserStopDelaySec
    # (10 s) after their last login.
    since=$(asroot date '+%F %T')
    asroot pkill -f "^ssh .* $mark\$"
    sleep 15
    if asroot kill -0 "$held" 2>/dev/null; then outcome=kept; else outcome=ended; fi
    # What systemd and logind did, to read when a case goes otherwise.
    asroot journalctl --since "$since" --no-pager -o short-precise > "$out/$name.journal" 2>&1
    listed=""
    if [ "$outcome" = kept ]; then
      listed=$(login -tt "$user@localhost" \
        "XDG_CACHE_HOME=$folder/.cache python3 $window $cellix $folder $mark attach" 2>&1 |
        grep -o '"listed": [a-z]*')
    fi
    line="$name: held program $outcome after the logout${listed:+, next login $listed}; at start $said"
    if [ "$outcome" = "$expected" ] && { [ "$outcome" = ended ] || [ "$listed" = '"listed": true' ]; }; then
      echo "ok      $line"
    else
      echo "FAILED  $line (expected $expected)"
      status=1
    fi
  fi
  kill "$ssh_pid" 2>/dev/null
  asroot pkill -u $user -f "sleep $mark\$"
  asroot pkill -u $user -f "$folder"
  asroot rm -rf "$folder"
}

check linger-on-kill-on on yes kept
check linger-off-kill-off off no kept
check linger-off-kill-on off yes ended

# Back as the machine was made: logind's own default, the check's person not lingering.
asroot rm -f /etc/systemd/logind.conf.d/cellix-check.conf
asroot systemctl restart systemd-logind
asroot loginctl disable-linger "$user"
exit $status
