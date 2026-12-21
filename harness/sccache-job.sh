#!/bin/sh
# Runs a job's command with an sccache server of its own (to-do #140), in the job's process
# group, so the guard's budget counts what the server compiles, a stop ends it, and nothing
# outlives the job. Only the disk cache (SCCACHE_DIR) is shared, by every worktree. Started by
# harness/guard.sh, never by hand.
#
#   harness/sccache-job.sh cmd...
#
# The server takes a free port of its own. With SCCACHE_NO_DAEMON the client forks it off and
# exits, and the server keeps this group (without it, or with SCCACHE_START_SERVER, it makes a
# group of its own, where nothing would stop it). That its own client has exited says nothing
# of whether the server is up, and --show-stats answers with no server at all, so what's looked
# at is a listener on the port, in this group: one in another group is another job's, whose
# port was taken between the pick and the bind, and the job tries a new port. It never idles
# out where the guard starts it (its end stops it); a compile that finds no server starts a
# daemon, and that one idles out at the default.
wait_tenths=$(( ${CELLIX_SCCACHE_WAIT:-10} * 10 ))
group=$(ps -o pgid= -p $$ | tr -d ' ')
pick() {
  python3 -I -c 'import socket
s = socket.socket()
s.bind(("127.0.0.1", 0))
print(s.getsockname()[1])' 2>/dev/null
}
listener() { lsof -nP -iTCP:"$1" -sTCP:LISTEN -t 2>/dev/null | head -1; }

up=no
attempt=0
while [ "$up" = no ] && [ "$attempt" -lt 3 ]; do
  attempt=$((attempt + 1))
  port=$(pick)
  [ -n "$port" ] || break
  export SCCACHE_SERVER_PORT=$port
  SCCACHE_NO_DAEMON=1 SCCACHE_IDLE_TIMEOUT=0 sccache --start-server > /dev/null 2>&1 < /dev/null &
  tries=0
  taken=no
  while [ "$tries" -lt "$wait_tenths" ]; do
    pid=$(listener "$port")
    if [ -n "$pid" ]; then
      if [ "$(ps -o pgid= -p "$pid" 2> /dev/null | tr -d ' ')" = "$group" ]; then up=yes; else taken=yes; fi
      break
    fi
    tries=$((tries + 1))
    sleep 0.1
  done
  # Nothing came up in the time: the job builds without a cache rather than wait on it again.
  [ "$up" = yes ] || [ "$taken" = yes ] || break
done
if [ "$up" = no ]; then
  unset RUSTC_WRAPPER SCCACHE_SERVER_PORT
  exec "$@"
fi
"$@"
code=$?
sccache --stop-server > /dev/null 2>&1
wait 2> /dev/null
left=$(listener "$port")
if [ -n "$left" ]; then
  echo "guard: sccache server still listening on port $port after the job (pid $left); end it with: kill $left" >&2
fi
exit "$code"
