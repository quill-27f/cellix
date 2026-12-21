#!/bin/bash
# The fixture for Desktop's live restart test (#109): Linux in Docker over SSH, where this
# build's Cellix is installed as `cellix`, as Desktop installs its own, and an older release
# serves ~/work, as a server started before an update does.
#   harness/live/old-server.sh up <folder> [version]   # starts it; the test's CELLIX_RESTART_SSH
#   harness/live/old-server.sh down                     # ends it
# Needs this build for Linux at target/linux/debug/cellix (harness/linux/build.sh), and the
# image the ports tests use (cellix-ports-ssh). The release is fetched with gh.
set -eu
root=$(cd "$(dirname "$0")/../.." && pwd)
name=cellix-restart-ssh
case "${1:-}" in
  down) docker rm -f "$name" > /dev/null; exit 0 ;;
  up) ;;
  *) echo "usage: $0 up <folder> [version] | down" >&2; exit 2 ;;
esac
fixture=$2
version=${3:-0.38.0}
mkdir -p "$fixture"
fixture=$(cd "$fixture" && pwd)
[ -f "$fixture/id" ] || ssh-keygen -q -t ed25519 -N '' -C cellix-restart-test -f "$fixture/id"
case "$(docker info --format '{{.Architecture}}')" in
  aarch64|arm64) target=aarch64-unknown-linux-musl ;;
  *) target=x86_64-unknown-linux-musl ;;
esac
release=$fixture/release-$version
if [ ! -x "$release/cellix" ]; then
  mkdir -p "$release"
  gh release download "v$version" -R quill-27f/cellix -p "cellix-$target.tar.gz" -D "$release" --clobber
  tar -xzf "$release/cellix-$target.tar.gz" -C "$release"
  found=$(find "$release" -type f -name cellix -perm -u+x | head -1)
  [ "$found" = "$release/cellix" ] || mv "$found" "$release/cellix"
fi
docker rm -f "$name" > /dev/null 2>&1 || true
docker run -d --name "$name" -p 127.0.0.1::22 cellix-ports-ssh:latest > /dev/null
docker cp "$fixture/id.pub" "$name:/home/dev/.ssh/authorized_keys"
docker cp "$root/target/linux/debug/cellix" "$name:/usr/local/bin/cellix"
docker exec "$name" sh -c 'mkdir -p /opt/old && chown -R dev:dev /home/dev/.ssh && chmod 600 /home/dev/.ssh/authorized_keys'
docker cp "$release/cellix" "$name:/opt/old/cellix"
docker port "$name" 22/tcp | head -1 | sed 's/.*://' > "$fixture/port"
port=$(cat "$fixture/port")
for _ in $(seq 50); do
  ssh-keyscan -p "$port" 127.0.0.1 2>/dev/null > "$fixture/known" && [ -s "$fixture/known" ] && break
  sleep 0.2
done
ssh=(ssh -F /dev/null -i "$fixture/id" -o IdentitiesOnly=yes -o BatchMode=yes
     -o UserKnownHostsFile="$fixture/known" -p "$port" dev@127.0.0.1)
"${ssh[@]}" 'mkdir -p ~/work && printf "the far notes\n" > ~/work/notes.txt'
# The release's server, started as a person's is: its own window opens the folder, in a
# terminal, and stays open, as a window left open on the machine does. Started alone, a server
# waits for the window that started it, and ends; and it ends with its last window.
"${ssh[@]}" '(cd ~ && TERM=xterm-256color setsid script -qfc "/opt/old/cellix $HOME/work" /dev/null) < /dev/null > /dev/null 2>&1 &'
for _ in $(seq 100); do
  "${ssh[@]}" 'pgrep -f "/opt/old/cellix [s]erve" > /dev/null' && break
  sleep 0.2
done
sleep 3
# The brackets keep the pattern from matching the shell that runs it.
"${ssh[@]}" 'pgrep -af "/opt/old/cellix [s]erve"' || { echo "the release's server didn't start" >&2; exit 1; }
"${ssh[@]}" '/opt/old/cellix --version; cellix --version'
echo "CELLIX_RESTART_SSH=$fixture"
