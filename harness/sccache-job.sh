#!/bin/sh
# Runs a job's command with an sccache server of its own (to-do #140), inside the job's process
# group, so the guard's budget counts what the server compiles, a stop ends it, and nothing
# outlives the job. Only the disk cache (SCCACHE_DIR) is shared, by every worktree. Started by
# harness/guard.sh, never by hand.
#
#   harness/sccache-job.sh cmd...
#
# The server takes a free port of its own, never idles out (the job's end stops it), and stays in
# the foreground of this group (SCCACHE_NO_DAEMON), so it isn't a daemon the reaper would list.
port=$(python3 -I -c 'import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])' 2>/dev/null)
if [ -z "$port" ]; then
  exec "$@"
fi
export SCCACHE_SERVER_PORT=$port SCCACHE_IDLE_TIMEOUT=0
SCCACHE_NO_DAEMON=1 sccache --start-server > /dev/null 2>&1 < /dev/null &
server=$!
# Up in a few seconds; if not, the job builds without a cache rather than wait on it.
tries=0
until sccache --show-stats > /dev/null 2>&1; do
  tries=$((tries + 1))
  if [ "$tries" -gt 100 ] || ! kill -0 "$server" 2> /dev/null; then
    kill "$server" 2> /dev/null
    unset RUSTC_WRAPPER
    exec "$@"
  fi
  sleep 0.1
done
"$@"
code=$?
sccache --stop-server > /dev/null 2>&1
wait "$server" 2> /dev/null
exit "$code"
