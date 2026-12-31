#!/usr/bin/env bash
# Runs a command only when the machine can afford it, and stops it if that changes.
#
#   harness/guard.sh [--mem-mb N] [--timeout S] [--wait S] [--gpu] [--gpu-mb N] [--label L] -- cmd...
#   harness/guard.sh [--label L] [--wait S] --hold PID    prints the slot it holds for PID
#   harness/guard.sh --release SLOT
#
# A series of jobs, as `harness/x check` runs its parts, holds one slot from the first to the
# last: `--hold` takes it through the queue for PID, the series' own shell, which exports what it
# prints as CELLIX_GUARD_HELD, and each guarded job under that shell then runs in it without
# queueing again, with its own time limit, budgets and memory and disk checks as ever. The slot
# goes at `--release`, or as soon as PID has ended, by a failed part or a kill. Each part queued
# again before, and other worktrees' jobs went in between: verify's 15 minutes of work took 40
# on 2026-12-23 (#140). guard.log says who holds it, and a job waiting for it says so too.
#
# One guarded job runs at a time across every worktree, or up to CELLIX_GUARD_SLOTS when
# the person says the machine has room; a job past the first is only admitted with 30%
# of memory free and the 1-minute load average under CELLIX_GUARD_SLOT_LOAD (1.5) times
# the cores, since other work here, such as a Linux VM, can take half the cores without
# using our memory, and tests beside it ran ten times slower. macOS has no cgroups and
# ignores `ulimit -v`, so memory is enforced by watching the whole process tree.
#
# Each job's line in guard.log has the load when it started and when it ended. A job stopped
# for its timeout leaves what each of its processes was doing, and a 3 s sample of each test
# binary, in timeouts/ beside guard.log, so a hang can be told from a slow machine.
#
# Once the job ends, what it left running is found and logged, never signalled
# (harness/reap.py): programs built in this worktree, started after the job began and still
# running a few seconds (CELLIX_GUARD_REAP_GRACE, 10) after it. Each line has its pid, when it
# started, its folder, what it ran, the test that started it where that's known, and the command
# that ends it, for a person or agent to run deliberately: a process can be told apart from one
# given its number since only up to the moment before a signal, and three rounds of reviews found
# ways a guard that signalled leftovers could end one not the job's. One tied to the job (in its
# process group while that is still the job's, naming the run's own folder, CELLIX_GUARD_OWN,
# which harness/x sets, or under one of those) or that can't be told fails the job; one built
# here that nothing ties to it, as a program a person started by hand, is logged and doesn't; one
# in a running peer job's group, or under it, is logged as that job's, with no command, as its
# job runs it still. A line gives no command for a process whose number may be another's now,
# and a command it gives signals only while the number is the process that started then. The
# job itself is still stopped for its timeout or budget, below. Where the guard's stdout or stderr
# isn't a terminal, the job's goes through a file of the guard's own, so a leftover holding it
# doesn't hold what reads the guard; a terminal stays the job's own.
#
# Exit codes: the command's own, or
#   70  it passed but left programs built here running, or may have: each is in guard.log with
#       the command that ends it, while it's the process that started then
#   75  never admitted: the machine stayed too busy for --wait seconds
#   124 killed: --timeout
#   137 killed: over the memory or GPU budget, or the system ran out of memory. The budgets count
#       all the job started; a stop ends its process group, and what it started apart from it,
#       in a session of its own, is listed, with what it holds and its command, after a stop
set -u

mem_mb=${CELLIX_GUARD_MEM_MB:-8192}
timeout_s=${CELLIX_GUARD_TIMEOUT:-1800}
wait_s=${CELLIX_GUARD_WAIT:-900}
slots=${CELLIX_GUARD_SLOTS:-1}
slot_load=${CELLIX_GUARD_SLOT_LOAD:-1.5}
gpu=0
gpu_mb=1024
label=""
hold=""
release=""

while [ $# -gt 0 ]; do
  case $1 in
    --mem-mb) mem_mb=$2; shift 2 ;;
    --timeout) timeout_s=$2; shift 2 ;;
    --wait) wait_s=$2; shift 2 ;;
    --gpu) gpu=1; shift ;;
    --gpu-mb) gpu_mb=$2; shift 2 ;;
    --label) label=$2; shift 2 ;;
    --hold) hold=$2; shift 2 ;;
    --release) release=$2; shift 2 ;;
    --) shift; break ;;
    *) echo "guard: unknown option $1" >&2; exit 2 ;;
  esac
done
case $hold in ''|*[!0-9]*) [ -z "$hold" ] || { echo "guard: --hold takes a pid" >&2; exit 2; } ;; esac
[ $# -gt 0 ] || [ -n "$hold$release" ] || { echo "guard: no command given" >&2; exit 2; }
[ $# -eq 0 ] || [ -z "$hold$release" ] || { echo "guard: --hold and --release run no command" >&2; exit 2; }

# CI runners are disposable and the probes below are macOS only.
if [ -n "${CI:-}" ] || [ "$(uname)" != Darwin ]; then
  [ -z "$hold$release" ] || exit 0
  exec "$@"
fi

# A job that runs tests, a test binary or an example never has the person's own home, cache,
# data or config folder (#166). Run outside harness/x, with only TMPDIR set, a PTY test reopened
# the person's recent folders, started debug brokers for them and took their routes, and wrote
# their ide.json, state.json, recent.json and slow-frames.log; a lib test rewrote the Claude
# Code plugin their Claude Code loads, and `harness/x snapshot`'s example added its workspace to
# their recent folders. Every test build stands in a home of its own before its main
# (crates/test_env.rs); this covers what starts without one, as an example or a doctest. A
# cache a job already has under /tmp, as harness/x gives one, is kept; Cargo's and rustup's
# homes, and Git's identity, stay the person's.
runs_tests() {
  case " $* " in *" test "*|*" nextest "*|*" --example "*|*" --examples "*) return 0 ;; esac
  # A test binary or example named anywhere in the command, as `sh -c` runs one.
  for word in "$@"; do
    case $word in *target/*/deps/*|*target/*/examples/*) return 0 ;; esac
  done
  return 1
}
under_tmp() { case $1 in /tmp/*|/private/tmp/*) return 0 ;; *) return 1 ;; esac; }
stand_in=""
stand_in_home() {
  if ! under_tmp "${XDG_CACHE_HOME:-}"; then
    stand_in=$(mktemp -d /tmp/cxg.XXXXXX) || { echo "guard: no cache of the job's own" >&2; exit 2; }
    export XDG_CACHE_HOME=$stand_in CELLIX_GUARD_OWN=$stand_in
  fi
  export TMPDIR=$XDG_CACHE_HOME
  if ! under_tmp "${HOME:-}"; then
    real=${HOME:-}
    [ -n "${CARGO_HOME:-}" ] || [ ! -d "$real/.cargo" ] || export CARGO_HOME=$real/.cargo
    [ -n "${RUSTUP_HOME:-}" ] || [ ! -d "$real/.rustup" ] || export RUSTUP_HOME=$real/.rustup
    [ -n "${GIT_CONFIG_GLOBAL:-}" ] || [ ! -f "$real/.gitconfig" ] || export GIT_CONFIG_GLOBAL=$real/.gitconfig
    export HOME=$XDG_CACHE_HOME/home
  fi
  export XDG_DATA_HOME=$HOME/.local/share XDG_CONFIG_HOME=$HOME/.config XDG_STATE_HOME=$HOME/.local/state
  mkdir -p "$XDG_DATA_HOME" "$XDG_CONFIG_HOME" "$XDG_STATE_HOME" || exit 2
  # What would reach the person's own running Cellix, agent or Claude Code.
  unset CELLIX_AGENT CELLIX_NAME CELLIX_HELD CELLIX_DESKTOP_PIXELS TERMINAL_BROWSER_TERMINAL_SOCKET \
    CLAUDE_CONFIG_DIR CODEX_HOME
}
if runs_tests "$@"; then stand_in_home; fi
# A stand-in the guard made goes once the job has ended and what it left has been looked for.
trap '[ -z "$stand_in" ] || rm -rf "$stand_in"' EXIT

# Lives in the common git dir so every worktree shares one lock.
state=$(git rev-parse --path-format=absolute --git-common-dir 2>/dev/null)/cellix-guard
mkdir -p "$state" || { echo "guard: cannot create $state" >&2; exit 2; }
lock=$state/lock
log=$state/guard.log

# Whether pid $1 runs as the process that started at $2, as `TZ=UTC LC_ALL=C ps -o lstart=` says.
runs_as() { [ -n "$1" ] && [ -n "$2" ] && [ "$(TZ=UTC LC_ALL=C ps -o lstart= -p "$1" 2>/dev/null)" = "$2" ]; }
# Whether pid $1 is this guard or one it runs under.
under() {
  local p=$$
  while [ "${p:-0}" -gt 1 ]; do
    [ "$p" != "$1" ] || return 0
    p=$(ps -o ppid= -p "$p" 2>/dev/null | tr -d ' ')
  done
  return 1
}
# Whether slot folder $1's guard, or the series that holds it, has gone: a number now another
# process's doesn't keep a held slot.
lock_gone() {
  local p
  p=$(cat "$1/pid" 2>/dev/null)
  [ -n "$p" ] || return 1
  kill -0 "$p" 2>/dev/null || return 0
  # Ended and not yet reaped by its parent, it still answers a signal 0.
  case $(ps -o stat= -p "$p" 2>/dev/null) in Z*) return 0 ;; esac
  [ -e "$1/start" ] || return 1
  ! runs_as "$p" "$(cat "$1/start" 2>/dev/null)"
}
# A slot's name in what the guard says.
slot_said() { case ${1##*/} in lock) echo "the first slot" ;; *) echo "slot ${1##*.}" ;; esac; }
# Slot folder $1 held for a series this guard runs under, as --hold left it.
held_here() {
  case ${1:-} in "$state"/lock|"$state"/lock.[0-9]*) ;; *) return 1 ;; esac
  [ -f "$1/held" ] && ! lock_gone "$1" && under "$(cat "$1/pid" 2>/dev/null)"
}
say() {
  printf '%s\t%s\t%s\t%s\n' "$(date '+%F %T')" "${label:-${1:-guard}}" "$(pwd -P | sed 's|.*/||')" "$2" >> "$log"
}

if [ -n "$release" ]; then
  [ -d "$release" ] || exit 0
  held_here "$release" || { echo "guard: $release isn't held for a series this runs under" >&2; exit 2; }
  label=${label:-$(cut -f1 "$release/held" 2>/dev/null)}
  say release "let $(slot_said "$release") go"
  rm -rf "$release"
  exit 0
fi
if [ -n "$hold" ] && ! under "$hold"; then
  echo "guard: --hold $hold: a series holds a slot for a process this runs under" >&2; exit 2
fi

# A job of a series that holds a slot runs in it, not queueing again.
borrowed=""
if [ -n "${CELLIX_GUARD_HELD:-}" ] && [ -z "$hold" ]; then
  if held_here "$CELLIX_GUARD_HELD"; then
    borrowed=1
    lock=$CELLIX_GUARD_HELD
  else
    echo "guard: $CELLIX_GUARD_HELD isn't held for a series this runs under now: queueing as usual" >&2
  fi
fi

free_pct() { memory_pressure -Q 2>/dev/null | awk '/free percentage/ { gsub("%", ""); print $NF }'; }
pressure() { sysctl -n kern.memorystatus_vm_pressure_level 2>/dev/null; } # 1 normal, 2 warn, 4 critical
disk_gb() { df -g . | awk 'NR == 2 { print $4 }'; }
load1() { sysctl -n vm.loadavg 2>/dev/null | awk '{ print $2 }'; } # "{ 1-min 5-min 15-min }"
# The load a job past the first may start under: the cores times the factor.
load_limit() { awk -v c="$(sysctl -n hw.ncpu 2>/dev/null)" -v f="$slot_load" 'BEGIN { print c * f }'; }
# Whether load $1 is at or over limit $2. Decimals, so awk compares them.
over() { awk -v l="${1:-0}" -v m="$2" 'BEGIN { exit !(l >= m) }'; }
gpu_stat() { ioreg -r -d 1 -w 0 -c IOAccelerator 2>/dev/null | grep -o "\"$1\"=[0-9]*" | head -1 | cut -d= -f2; }

# Prints "total_mb pid pid ..." for pid, every process in its group, and all their descendants, by
# their parents, in a session of their own or not: what the budgets count. The group counts whoever
# its parent is: sccache's server forks itself off and its parent exits, so it and every rustc it
# runs live on in the job's group under launchd, and counting by parents alone read none of it
# (claude-ports' #140). The cellix a PTY test drives, and what Cellix starts
# apart, as ACP agents and hooks, run outside the job's group, and a leak there is what a 137 is
# for (claude-review of fb7c9285). A stop ends only the group; what of this survives it is listed
# with what it holds (`apart`).
tree() {
  ps -A -o pid=,ppid=,pgid=,rss= | awk -v root="$1" '
    { ppid[$1] = $2; pgid[$1] = $3; rss[$1] = $4 }
    END {
      keep[root] = 1
      for (p in pgid) if (pgid[p] == root) keep[p] = 1
      do { grew = 0
        for (p in ppid) if (!(p in keep) && (ppid[p] in keep)) { keep[p] = 1; grew = 1 }
      } while (grew)
      for (p in keep) if (p in rss) { total += rss[p]; list = list " " p }
      print int(total / 1024) list
    }'
}

# Prints "pid<TAB>start" for each of the job's descendants outside its group, $1, with its start
# as `TZ=UTC LC_ALL=C ps -o lstart=` gives it: read before a stop, while their parents still
# tie them to the job.
apart() {
  for p in $(ps -A -o pid=,ppid=,pgid= | awk -v root="$1" '
    { ppid[$1] = $2; pgid[$1] = $3 }
    END {
      keep[root] = 1
      do { grew = 0
        for (p in ppid) if (!(p in keep) && (ppid[p] in keep)) { keep[p] = 1; grew = 1 }
      } while (grew)
      for (p in keep) if ((p in pgid) && pgid[p] != root) print p
    }'); do
    # Without the spaces ps pads it with.
    began=$(TZ=UTC LC_ALL=C ps -o lstart= -p "$p" 2>/dev/null | sed 's/ *$//') &&
      [ -n "$began" ] && printf '%s\t%s\n' "$p" "$began"
  done
}

# Says each of `apart`'s, $1, that still runs as that process once the job's group has been
# stopped, with what it holds and the command that ends it while it's that process: the guard
# doesn't, as nothing ties a number to a process by the time a signal reaches it.
said_apart() {
  [ -n "$1" ] || return 0
  printf '%s\n' "$1" | while IFS="$(printf '\t')" read -r pid began; do
    [ "$(TZ=UTC LC_ALL=C ps -o lstart= -p "$pid" 2>/dev/null | sed 's/ *$//')" = "$began" ] ||
      continue
    kb=$(ps -o rss= -p "$pid" 2>/dev/null | tr -d ' ')
    what=$(ps -o command= -p "$pid" 2>/dev/null)
    line="still running apart from the job's group: pid $pid started $began UTC, holding $(( ${kb:-0} / 1024 )) MB, which stopping the job's group doesn't reach: $what; end it with: $(ending "$pid" "$began")"
    printf '%s\t%s\t%s\t%s\n' "$(date '+%F %T')" "${label:-$job}" \
      "$(pwd -P | sed 's|.*/||')" "$line" >> "$log"
    echo "guard: $line" >&2
  done
}

# The command that ends pid $1 only while it's the process that started at $2, as
# `TZ=UTC LC_ALL=C ps -o lstart=` gives it: run from the log later, the number may be another's.
ending() {
  printf "LC_ALL=C TZ=UTC ps -o lstart= -p %s | grep -qx '%s *' && kill %s" "$1" "$2" "$1"
}

# Heavy runs (CELLIX_GUARD_SLOTS=1: verify, linux-check, tour, scenes) wait their turn in a
# queue. Locks alone weren't one: waiters retry every 2 s, and a job beside another moves into
# the first slot the moment it frees, so on 2026-12-17 a heavy run lost to every targeted job
# for over an hour. A heavy run takes a ticket, named by its arrival, and only the oldest live
# ticket may take the first slot. While any ticket waits, a job allowed beside another takes
# only a slot past the first and doesn't move up, so the first slot goes to the queue next.
queue=$state/queue
mkdir -p "$queue"
ticket=""
# Every job takes one now (2026-12-19): a job allowed two slots took none, so a verify run
# with CELLIX_GUARD_SLOTS=2 lost its turn to every later job for 90 minutes. The name carries
# how many slots the job may use, so a one-slot job waiting holds back only the first slot.
if [ -z "$borrowed" ]; then
  # Named by the moment it came, to the microsecond, so two in one second keep their order
  # whatever their pids; it holds its guard's start time, so a pid reused by a later
  # process can't keep a dead guard's place at the head of the queue.
  # Written whole under a name the scan skips, then renamed into place, so no other guard
  # ever reads it half made (Codex's batch 2 review, 12). TZ and LC_ALL keep ps's date the
  # same for every guard reading it, whatever its own zone (batch 3 review, 12).
  ticket=$queue/$(perl -MTime::HiRes=time -e 'printf "%017.6f", time')-s$slots-$(printf '%07d' $$)
  publish() { TZ=UTC LC_ALL=C ps -o lstart= -p $$ > "$queue/.new-$$" && mv -f "$queue/.new-$$" "$ticket"; }
  publish
fi
trap 'rm -f ${ticket:+"$ticket"}; [ -z "$stand_in" ] || rm -rf "$stand_in"' EXIT
# Prints the live tickets, oldest first, and drops those whose guard has gone.
tickets() {
  for t in "$queue"/*; do
    [ -e "$t" ] || continue
    p=${t##*-}; p=$((10#$p))
    held=$(cat "$t" 2>/dev/null)
    if [ -z "$held" ]; then
      # An empty ticket is an older guard's (worktrees that haven't merged this): it holds
      # its place while its pid runs.
      if kill -0 "$p" 2>/dev/null; then echo "$t"; else rm -f "$t"; fi
      continue
    fi
    # In UTC, as this guard writes it, or in the system's own zone, as guards before
    # 2026-12-18 08:00 wrote it, whatever TZ this guard runs with: reading those in UTC
    # alone dropped their live tickets (a heavy run lost its turn for 90 minutes).
    if [ "$(TZ=UTC LC_ALL=C ps -o lstart= -p "$p" 2>/dev/null)" = "$held" ] ||
      [ "$(env -u TZ LC_ALL=C ps -o lstart= -p "$p" 2>/dev/null)" = "$held" ]; then
      echo "$t"
    else
      rm -f "$t"
    fi
  done | sort
}
# Whether a ticket other than this job's own waits.
others_wait() { tickets | grep -qvxF "${ticket:-//}"; }
# Whether a ticket older than this job's own waits (every other one, for a job without one).
older_wait() {
  if [ -z "$ticket" ]; then others_wait; return; fi
  tickets | awk -v me="$ticket" '$0 == me { exit 1 } { found = 1; exit 0 } END { if (!found) exit 1 }'
}

# Takes the first free slot: `lock`, then `lock.2` and on, up to $slots. A guard from before
# slots takes only `lock`, so old and new copies in other worktrees still count each other.
slot=1
case $lock in */lock.*) slot=${lock##*.} ;; esac
waited_held=""
acquire() {
  [ -z "$borrowed" ] || return 0
  while :; do
    slot=1
    # A ticket that vanished while its guard waits (an older guard once dropped live ones)
    # goes back under its own name, so the job keeps its place in the queue.
    if [ -n "$ticket" ] && [ ! -e "$ticket" ]; then publish; fi
    if [ -n "$ticket" ]; then
      # Slot N goes to the oldest waiting job that may use it: start past every slot an older
      # waiting job may take (an older guard's ticket, named without its slots, used one).
      slot=$(( $(tickets | awk -v me="$ticket" '$0 == me { exit } { n = 1; if (match($0, /-s[0-9]+-[0-9]+$/)) { x = substr($0, RSTART + 2); sub(/-.*/, "", x); n = x + 0 } if (n > m) m = n } END { print m + 0 }') + 1 ))
    elif others_wait; then
      slot=2
    fi
    while [ "$slot" -le "$slots" ]; do
      try=$state/lock
      [ "$slot" -eq 1 ] || try=$state/lock.$slot
      if mkdir "$try" 2>/dev/null; then
        lock=$try
        echo $$ > "$lock/pid"
        echo "$top" > "$lock/top"
        return 0
      fi
      if lock_gone "$try"; then rm -rf "$try"; continue; fi
      # Once, in the shared log too, so a release build kept waiting can see by whom.
      if [ -z "$waited_held" ] && [ -f "$try/held" ]; then
        waited_held=1
        IFS="$(printf '\t')" read -r by where since < "$try/held"
        line="waiting: $(slot_said "$try") is held by $by in $where between its parts (pid $(cat "$try/pid" 2>/dev/null), since $since)"
        say "$1" "$line"
        echo "guard: $line" >&2
      fi
      slot=$((slot + 1))
    done
    [ "$SECONDS" -lt "$wait_s" ] || return 1
    sleep 2
  done
}

# A job waiting in a slot past the first moves to the first once it's free: alone there, the
# rules for a job beside another don't hold it back, and no later job takes the slot first.
to_first() {
  [ -z "$borrowed" ] || return 1
  [ "$slot" -gt 1 ] || return 1
  # Only an older waiting job comes first; later ones wait their turn behind this one.
  ! older_wait || return 1
  if lock_gone "$state/lock"; then rm -rf "$state/lock"; fi
  mkdir "$state/lock" 2>/dev/null || return 1
  echo $$ > "$state/lock/pid"
  echo "$top" > "$state/lock/top"
  rm -rf "$lock"
  lock=$state/lock
  slot=1
}

admit() {
  while :; do
    to_first
    # A job beside another needs more room, so the two can't take the machine down together,
    # and spare cores, or both crawl and the tests that wait on the clock lose to it.
    need=20
    [ "$slot" -eq 1 ] || need=30
    free=$(free_pct); level=$(pressure); disk=$(disk_gb)
    reason=""
    [ "${free:-0}" -ge "$need" ] || reason="memory free ${free:-?}%"
    if [ "$slot" -gt 1 ]; then
      load=$(load1); limit=$(load_limit)
      if over "$load" "$limit"; then reason="load ${load}, a second job waits for under ${limit}"; fi
    fi
    [ "${level:-1}" -lt 4 ] || reason="critical memory pressure"
    # Low on disk, first let go of this worktree's own incremental sessions that no build
    # has touched for 6 hours (they held 92 GB across worktrees on 2026-12-18), once a job.
    # Only the sessions directly under a profile's incremental folder, removed by find itself,
    # so no name is ever split or read back through the shell (Codex's batch 3 review, 6), and
    # nothing at all when the disk can't be read.
    case $disk in ''|*[!0-9]*) pruned=skipped ;; esac
    # Never while another guarded job runs in this worktree: its build may be reading or
    # writing the very files that look stale (Codex's batch 7 review, 1).
    if [ -z "${pruned:-}" ]; then
      for held in "$state"/lock "$state"/lock.*; do
        [ -d "$held" ] && [ "$held" != "${lock:-}" ] || continue
        [ "$(cat "$held/top" 2>/dev/null)" = "$top" ] || continue
        other=$(cat "$held/pid" 2>/dev/null)
        if [ -n "$other" ] && kill -0 "$other" 2>/dev/null; then pruned=busy; fi
      done
    fi
    # Under the mark, other worktrees' whole targets left alone for hours go, the oldest first,
    # until the disk is back over it (harness/prune_targets.py says which may): sccache gives
    # back only a target's third-party builds, and one target per worktree took 120 GB in an
    # evening (#140). Once a job, each named in the log.
    if [ -z "${targets_pruned:-}" ]; then
      targets_pruned=1
      mark=${CELLIX_GUARD_TARGETS_GB:-40}
      case $disk in ''|*[!0-9]*) ;; *)
        if [ "$disk" -lt "$mark" ]; then
          python3 -I "$(dirname "$0")/prune_targets.py" --state "$state" --own "$top" \
            --need-bytes "$(( (mark - disk) * 1073741824 ))" 2>/dev/null |
            while IFS= read -r line; do say "$1" "$line"; done
          disk=$(disk_gb)
        fi ;;
      esac
    fi
    # Every job, while no other job builds in this worktree, only the newest build of each
    # example and any used within the hour stay: every tour built the console example again,
    # and one worktree kept 865 builds of it, 3.8 GB (#140).
    if [ -z "${examples_pruned:-}" ] && [ "${pruned:-}" != busy ] && [ -d "$top/target" ] &&
      [ ! -L "$top/target" ]; then
      examples_pruned=0
      for ex in "$top"/target/debug/examples "$top"/target/release/examples; do
        [ -d "$ex" ] && [ ! -L "$ex" ] && [ ! -L "$(dirname "$ex")" ] || continue
        [ -e "$(dirname "$ex")/.cargo-lock" ] || continue
        n=$(python3 -I "$(dirname "$0")/prune_deps.py" "$ex" 60 --newest 2>/dev/null)
        case $n in ''|*[!0-9]*) n=0 ;; esac
        examples_pruned=$((examples_pruned + n))
      done
      [ "$examples_pruned" = 0 ] || say "$1" "pruned $examples_pruned older example builds"
    fi
    if [ -z "${pruned:-}" ] && [ "$disk" -lt "${CELLIX_GUARD_PRUNE_GB:-30}" ] && [ -d "$top/target" ]; then
      pruned=0
      # How long a session must have been left alone: an hour under 30 GB, ten minutes under
      # 22 GB, as near the 20 GB floor a cache costs less than every job stopping (the caches
      # regrew 27 GB in five hours across eight worktrees on 2026-12-18; 6 hours never caught up).
      age=60
      [ "$disk" -ge "${CELLIX_GUARD_PRUNE_ALL_GB:-22}" ] || age=10
      # Cargo's own profiles only (a target triple or air's folder may sit between), no link
      # anywhere on the way, and the root must resolve inside this worktree's target
      # (Codex's batch 4 review, 4). Each removal that succeeds prints one x, so a name
      # with a newline counts once and a failed removal not at all.
      target=$(cd "$top/target" 2>/dev/null && pwd -P)
      for root in "$top"/target/debug/incremental "$top"/target/release/incremental \
        "$top"/target/*/debug/incremental "$top"/target/*/release/incremental; do
        [ -n "$target" ] && [ -d "$root" ] || continue
        linked=""
        d=$root
        while [ "$d" != "$top" ]; do [ -L "$d" ] && linked=1; d=$(dirname "$d"); done
        [ -z "$linked" ] || continue
        case $(cd "$root" && pwd -P) in "$target"/*) ;; *) continue ;; esac
        # Cargo leaves .cargo-lock in every profile folder it builds into; a folder that only
        # looks like one isn't pruned.
        [ -e "$(dirname "$root")/.cargo-lock" ] || continue
        n=$(find -P "$root" -mindepth 2 -maxdepth 2 -type d -name 's-*' -mmin +"$age" \
          -exec sh -c 'for d; do rm -rf "$d" && printf x; done' sh {} + 2>/dev/null | wc -c)
        pruned=$((pruned + n))
        # A crate's builds in deps that a newer build of it replaced, left alone for 12 hours
        # (harness/prune_deps.py): they're under the day rule's reach for most of a day.
        if [ -d "$(dirname "$root")/deps" ] && [ ! -L "$(dirname "$root")/deps" ]; then
          n=$(python3 -I "$(dirname "$0")/prune_deps.py" "$(dirname "$root")/deps" 720 2>/dev/null)
          case $n in ''|*[!0-9]*) n=0 ;; esac
          pruned=$((pruned + n))
        fi
        # The same in build, where each unit has a folder of its own.
        if [ -d "$(dirname "$root")/build" ] && [ ! -L "$(dirname "$root")/build" ]; then
          n=$(python3 -I "$(dirname "$0")/prune_deps.py" "$(dirname "$root")/build" 720 --units 2>/dev/null)
          case $n in ''|*[!0-9]*) n=0 ;; esac
          pruned=$((pruned + n))
        fi
        # The same profile's artifacts no build has written for a day: each rebuild leaves the
        # last one's hashed files in deps, and they held 44 GB in one worktree.
        n=$(find -P "$(dirname "$root")/deps" -mindepth 1 -maxdepth 1 \
          -mtime +1 -exec sh -c 'for d; do rm -rf "$d" && printf x; done' sh {} + 2>/dev/null | wc -c)
        pruned=$((pruned + n))
      done
      printf '%s\t%s\t%s\tpruned %s stale incremental sessions and artifacts at %s GB free\n' "$(date '+%F %T')" \
        "${label:-$1}" "$(pwd -P | sed 's|.*/||')" "$pruned" "${disk:-?}" >> "$log"
      disk=$(disk_gb)
    fi
    [ "${disk:-0}" -ge 20 ] || reason="disk free ${disk:-?} GB"
    if [ "$gpu" = 1 ] && [ "$(gpu_stat 'Device Utilization %')" -ge 70 ] 2>/dev/null; then
      reason="GPU busy"
    fi
    [ -n "$reason" ] || return 0
    [ "$SECONDS" -lt "$wait_s" ] || { echo "guard: not admitted: $reason" >&2; return 1; }
    echo "guard: waiting: $reason" >&2
    # Once per reason in the shared log too, so a stall shows in `harness/x status`: every
    # job sat 90 minutes on 19 GB of disk with the reason only in its own output.
    if [ "${reason%% *}" != "${logged%% *}" ]; then
      printf '%s\t%s\t%s\twaiting: %s\n' "$(date '+%F %T')" "${label:-$1}" \
        "$(pwd -P | sed 's|.*/||')" "$reason" >> "$log"
      logged=$reason
    fi
    sleep 15
  done
}

record() { printf '%s\t%s\t%s\texit=%s\tpeak=%sMB\t%ss\tjobs=%s\tload_start=%s\tload_end=%s\t%s\tthreads=%s\tspawn=%sms\n' \
  "$(date '+%F %T')" "${label:-$1}" "$(pwd -P | sed 's|.*/||')" "$2" "$peak" "$SECONDS" "$jobs" \
  "${load_start:--}" "$(load1)" "$3" "${threads:--}" "${spawn:--}" >> "$log"; }

# Before a job is stopped for its timeout: what each of its processes was doing, with its state
# and what it waits on, and a 3 s sample of each test binary's threads, in a folder of their
# own in timeouts/ beside the log. A test stuck in a call shows where; one only slow shows
# that. Folders over a week old go. Prints the folder.
snapshot() {
  find "$state/timeouts" -mindepth 1 -maxdepth 1 -mtime +7 -exec rm -rf {} + 2>/dev/null
  name=$(printf '%s' "${label:-$1}" | tr -c 'A-Za-z0-9._-' '_')
  dir=$state/timeouts/$(date '+%Y%m%d-%H%M%S')-$name-$$
  pids=$(tree "$child" | cut -s -d' ' -f2-)
  [ -n "$pids" ] && mkdir -p "$dir" || return 1
  ps -o pid=,ppid=,stat=,wchan=,etime=,%cpu=,command= -p "$(echo $pids | tr ' ' ,)" \
    > "$dir/processes.txt" 2>&1
  samplers=""
  for p in $pids; do
    # By the program itself, not its arguments: rustc's name its output in target/*/deps.
    case $(ps -o comm= -p "$p" 2>/dev/null) in
      */target/*/deps/*) sample "$p" 3 -file "$dir/sample-$p.txt" > /dev/null 2>&1 &
        samplers="$samplers $!" ;;
    esac
  done
  # Only the samplers: a bare wait would wait for the job too.
  [ -z "$samplers" ] || wait $samplers
  # libtest names each test's thread after the test: the ones running while it was sampled.
  cat "$dir"/sample-*.txt 2>/dev/null | grep -oE 'Thread_[0-9]+: [A-Za-z_][A-Za-z_0-9:]*' |
    sed 's/^Thread_[0-9]*: //' | grep -v '^DispatchQueue' | sort -u > "$dir/running-tests.txt"
  echo "$dir"
}

# Stops the job by its process group, never by numbers read from a listing, which another
# process may have by the time a signal reaches them (Codex's c4ee578d review, 6). The group's
# leader is hold_group's, which waits out TERM, so the group has a member, and its number can't
# be another's, until KILL; what the job started apart from its group, in a session of its own,
# isn't stopped, and is said once the job has ended. Never `kill 0` or an empty number: that
# would signal the guard's own process group, including whatever launched it.
# With `now`, KILL alone: a job over memory isn't given time to grow further. Otherwise TERM
# first, and a few seconds for the job to end what it started, as a harness's cleanup does
# (#166: perf.py, stopped for its timeout, left a server and its hosts running for days).
# Signals as `kill` does, in words a stop can read. A test names a stand-in for it in
# CELLIX_GUARD_KILL_FOR_TEST, which answers as the system does for a group none of which this
# user may signal: no such group can be made without another user.
group_kill() {
  if [ -n "${CELLIX_GUARD_KILL_FOR_TEST:-}" ]; then
    "$CELLIX_GUARD_KILL_FOR_TEST" "$@"
  else
    LC_ALL=C kill "$@"
  fi
}

stop_tree() {
  [ -n "${child:-}" ] && [ "$child" -gt 1 ] && [ "$child" != $$ ] || return
  # The group still there, just before: while any of it runs its number is the job's, though
  # its leader may have ended since the job was last looked at (claude-review of fb7c9285, 1).
  # One there that none of may be signalled, every process left in it another user's, as a
  # setuid program that took on its owner's user is, is said, not passed over as gone (#188).
  local unsent
  if ! unsent=$(group_kill -0 -- "-$child" 2>&1); then
    case $unsent in
      *"not permitted"*)
        stop_said="its process group couldn't be signalled"
        echo "guard: process group $child is still there, but none of it can be signalled: what's left runs as another user, as a setuid program that took on its owner's does, and nothing was stopped; see it with: pgrep -l -g $child" >&2 ;;
    esac
    return
  fi
  # But once all of it has ended, and bash has taken the leader's exit, the number can be
  # another's, with a group of its own, as another worktree's guard makes for its job: a
  # leader there is the job's only if it started when the job's did (claude-2's 0.40 check).
  # One gone, with the group still there, leaves the rest of the job's.
  local now
  if kill -0 "$child" 2>/dev/null &&
    now=$(TZ=UTC LC_ALL=C ps -o lstart= -p "$child" 2>/dev/null | sed 's/ *$//') &&
    [ -n "$now" ] && [ "$now" != "$job_leader_lstart" ]; then
    echo "guard: process group $child is another process's now, started $now UTC: the job's had ended, and nothing was signalled" >&2
    return
  fi
  if [ "${1:-}" != now ]; then
    kill -TERM -- "-$child" 2>/dev/null
    waited=0
    # The leader waits out TERM for KILL (`hold_group`), so the group's own end isn't awaited:
    # its other members are.
    while [ "$waited" -lt 10 ] && [ -n "$(pgrep -g "$child" | grep -vx "$child")" ]; do
      sleep 0.5; waited=$((waited + 1))
    done
  fi
  kill -KILL -- "-$child" 2>/dev/null
}

# The job's output, where what reads the guard's isn't a terminal: into pipes of the guard's own,
# which this copies on to the guard's own output until the job has ended. A leftover that kept
# the job's output, as a program started with inherited stdio does, held a pipe the guard was
# read through, as verify's tee, open until it ended, and verify waited on it for good once the
# guard stopped ending leftovers (claude-review of 99f7baec, 1). Now it holds a pipe only this
# reads. Copies `out` to its stdout and `err` to its stderr, each where there is one: a stream
# that's a terminal stays the job's own, so cargo keeps its colours (the guard recheck, N3).
# Each pass copies what a pipe held as it began, so a writer faster than the guard is read can't
# keep one going, and the job's end unseen (the recheck, N1). Once `done` is in its folder it
# copies what the pipes held then, the last of the job's own, says `copied`, and reads on without
# copying until `reaped`: a leftover writing on isn't held up while the guard looks for it. Then
# it leaves, and one that writes after that is told its reader has gone, as by any pipe's, where
# a file would have grown, unseen, for as long as it ran (claude-2, on fb7c9285). It also leaves
# once the guard has gone. `done` and `reaped` come, and `copied` goes back, as lines on the
# pipes `ctl` and `ack`, made with the others before the job starts: files made for them then,
# on a full disk, weren't, and the guard and the relay waited on each other for good
# (claude-review of 2f523193, 1).
relay='
  use Fcntl;
  my ($dir) = @ARGV;
  my $parent = getppid();
  my ($moved, @streams, %said);
  sysopen(my $ctl, "$dir/ctl", O_RDONLY | O_NONBLOCK) or exit 1;
  sysopen(my $ack, "$dir/ack", O_WRONLY | O_NONBLOCK) or exit 1;
  # What the guard has said on `ctl`, by its lines.
  sub heard { my ($word) = @_; while (sysread($ctl, my $buf, 512)) { $said{$_} = 1 for split /\n/, $buf } $said{$word} }
  for (["out", *STDOUT], ["err", *STDERR]) {
    my ($name, $to) = @$_;
    next unless -e "$dir/$name";
    sysopen(my $from, "$dir/$name", O_RDONLY | O_NONBLOCK) or exit 1;
    push @streams, { from => $from, to => $to };
  }
  sub put { my ($fh, $data) = @_; while (length $data) { my $n = syswrite($fh, $data) // exit 0; substr($data, 0, $n) = "" } }
  # What a pipe holds now, as FIONREAD says on macOS (a test asks with another request). Where
  # it says nothing, reads of what is there, as far as more than a pipe holds: still a bound, and
  # no output lost (claude-review of 2f523193, 2).
  my $fionread = defined $ENV{CELLIX_GUARD_FIONREAD_FOR_TEST} ? $ENV{CELLIX_GUARD_FIONREAD_FOR_TEST} : 0x4004667f;
  sub held { map { my $n = "\0" x 4; ioctl($_->{from}, $fionread, $n) ? unpack("i", $n) : 1 << 20 } @streams }
  sub pass {
    my ($s, $most, $keep) = @_;
    while ($most > 0) {
      my $n = sysread($s->{from}, my $buf, $most < 65536 ? $most : 65536);
      last unless $n;
      put($s->{to}, $buf) if $keep;
      $most -= $n;
      $moved = 1;
    }
  }
  sub gone { getppid() != $parent }
  while (1) {
    my $done = heard("done") || gone();
    my @held = held();
    $moved = 0;
    pass($streams[$_], $held[$_], 1) for 0 .. $#streams;
    last if $done;
    select(undef, undef, undef, 0.05) unless $moved;
  }
  syswrite($ack, "copied\n");
  until (heard("reaped") || gone()) {
    my @held = held();
    $moved = 0;
    pass($streams[$_], $held[$_], 0) for 0 .. $#streams;
    select(undef, undef, undef, 0.05) unless $moved;
  }
'

# The job's process group's leader: runs the job as its child and exits as it does, but once
# asked to stop it waits, up to 30 s, for the guard's KILL, so the group isn't empty, and its
# number free for another, between the guard's TERM and KILL.
hold_group='
  use POSIX ();
  # A group of its own, made here rather than by bash: bash asked for one with `set -m`, and
  # now and then said "child setpgid ... Operation not permitted" into every log (claude-2).
  POSIX::setpgid(0, 0) or die "guard: setpgid: $!\n";
  $SIG{TERM} = $SIG{INT} = $SIG{HUP} = sub { $stopping = 1 };
  my $pid = fork() // die "guard: fork: $!\n";
  if (!$pid) {
    # As with job control on, where bash ignores neither in a job it starts apart.
    $SIG{TERM} = $SIG{INT} = $SIG{HUP} = $SIG{QUIT} = "DEFAULT";
    exec { $ARGV[0] } @ARGV;
    print STDERR "guard: $ARGV[0]: $!\n";
    exit 127;
  }
  1 while waitpid($pid, 0) != $pid && $!{EINTR};
  my $status = $?;
  my $until = time + 30;
  sleep 1 while $stopping && time < $until;
  exit($status & 127 ? 128 + ($status & 127) : $status >> 8);
'

# Finds what the job left running and logs each, with the command that ends it; signals
# nothing. Prints how many count against the job, or "failed" when the reaper couldn't look.
reap() {
  [ "${CELLIX_GUARD_REAP:-1}" = 1 ] || { echo 0; return; }
  # Even while another job runs in this worktree: what's this job's is told by its own group
  # and folder, which a peer's aren't, and a peer's programs are said as not this job's. Not
  # looking let a leak pass in either (claude-review of 99f7baec, 5).
  # Whose each is: its process group, or what names the run's own folder (harness/x's), as a
  # host started apart does. Built here is in the worktree's target folders, resolved, or where
  # the job's cargo was told to build (CARGO_TARGET_DIR, as the job has it).
  found=$(python3 -I "$(dirname "$0")/reap.py" sweep --top "$top" --start "$job_start" \
    --end "${job_end:-$(date +%s)}" --grace "${CELLIX_GUARD_REAP_GRACE:-10}" --group "$job_group" \
    --leader-start "$job_leader_start" --own "${CELLIX_GUARD_OWN:-}" --state "$state" \
    --own-start "${own_start:-}" --target-dir "${CARGO_TARGET_DIR:-}" --lock "$lock")
  reaped=$?
  # A reaper that failed found nothing it could say: not the same as nothing left running.
  if [ "$reaped" != 0 ]; then
    printf '%s\t%s\t%s\treaper failed (exit %s): what the job left running is unknown\n' \
      "$(date '+%F %T')" "${label:-$job}" "$(pwd -P | sed 's|.*/||')" "$reaped" >> "$log"
    echo "guard: the reaper failed (exit $reaped), so what the job left running is unknown" >&2
    echo failed
    return
  fi
  [ -n "$found" ] || { echo 0; return; }
  printf '%s\n' "$found" | while IFS="$(printf '\t')" read -r what pid began cwd end command; do
    case $what in
      left) said="left running" ;;
      unsure) said="left running, or may be: whose it is couldn't be told" ;;
      unread) said="running, unread, and nothing ties it to this job" ;;
      peer) said="running, another guarded job's" ;;
      *) said="running, not this job's" ;;
    esac
    # The command last, as it holds parentheses of its own.
    if [ "$what" = peer ]; then
      how="that job runs it still, so it isn't this job's to end"
    elif [ "$end" = - ]; then
      how="its number may be another's now, so check it's this one before ending it"
    else
      how="end it with: $end"
    fi
    line="$said: pid $pid started $began in $cwd: $command; $how"
    printf '%s\t%s\t%s\t%s\n' "$(date '+%F %T')" "${label:-$job}" \
      "$(pwd -P | sed 's|.*/||')" "$line" >> "$log"
    echo "guard: $line" >&2
  done
  # What the job left counts, or may have; what nothing ties to it doesn't, read or not.
  printf '%s\n' "$found" | grep -c -v -e '^unowned' -e '^peer' -e '^unread' | tr -d ' '
}

peak=0
jobs=0
job=${1:-}
top=$(git rev-parse --show-toplevel 2>/dev/null || pwd -P)
acquire "${label:-${1:-hold}}" || { echo "guard: another guarded job held the lock for ${wait_s}s" >&2; exit 75; }
if [ -n "$hold" ]; then
  # The series' now: its pid and start, so a number given to another process since holds nothing.
  began=$(TZ=UTC LC_ALL=C ps -o lstart= -p "$hold" 2>/dev/null)
  [ -n "$began" ] || { rm -rf "$lock"; echo "guard: --hold $hold: no such process" >&2; exit 2; }
  printf '%s\n' "$began" > "$lock/start"
  printf '%s\t%s\t%s\n' "${label:-series}" "$(pwd -P | sed 's|.*/||')" "$(date '+%F %T')" > "$lock/held"
  echo "$hold" > "$lock/pid"
  rm -f ${ticket:+"$ticket"}
  say hold "holding $(slot_said "$lock") between its parts for pid $hold, until it lets go or ends"
  echo "$lock"
  exit 0
fi
gpu_lock=""
# A held slot stays the series': the job leaves it as it found it.
if [ -n "$borrowed" ]; then
  trap 'rm -f "$lock/group"; rm -rf ${gpu_lock:+"$gpu_lock"} ${ticket:+"$ticket"} ${relay_dir:+"$relay_dir"} ${stand_in:+"$stand_in"}' EXIT
else
  trap 'rm -rf "$lock" ${gpu_lock:+"$gpu_lock"} ${ticket:+"$ticket"} ${relay_dir:+"$relay_dir"} ${stand_in:+"$stand_in"}' EXIT
fi
# One job with windows at a time, whatever the slots. Both would take focus.
if [ "$gpu" = 1 ]; then
  until mkdir "$state/gpu.lock" 2>/dev/null; do
    holder=$(cat "$state/gpu.lock/pid" 2>/dev/null)
    if [ -n "$holder" ] && ! kill -0 "$holder" 2>/dev/null; then rm -rf "$state/gpu.lock"; continue; fi
    [ "$SECONDS" -lt "$wait_s" ] || { echo "guard: another job held the windows for ${wait_s}s" >&2; exit 75; }
    sleep 2
  done
  gpu_lock=$state/gpu.lock
  echo $$ > "$gpu_lock/pid"
fi
trap '[ -n "${child:-}" ] && stop_tree; exit 130' INT TERM
admit "$1" || { record "$1" 75 "not admitted"; exit 75; }
# Admitted, the job leaves the queue. Until now its ticket held its place, so a job waiting in a
# later slot on the load rule kept its turn for the first slot (claude-review, 2026-12-19).
rm -f ${ticket:+"$ticket"}; ticket=""
load_start=$(load1)

# Fewer parallel rustc processes when memory is tighter; each can peak near 1 GB.
if [ "$free" -ge 40 ]; then jobs=4; else jobs=2; fi
# Fewer tests at once when every core is already busy: tests that wait on the clock lose to a
# loaded machine, and four more starting programs only load it further.
threads=$jobs
if over "$load_start" "$(sysctl -n hw.ncpu 2>/dev/null || echo 8)"; then threads=2; fi
# How long starting a program takes now. Tests start thousands; on 11 December it was slow
# enough that the whole check ran eight times its usual length with the load average at 3,
# and nothing said why. Usually a few milliseconds.
spawn=$(perl -MTime::HiRes=time -e '$t = time; system("/usr/bin/true") for 1..20;
  printf "%.0f", (time - $t) * 50' 2>/dev/null)
if [ "${spawn:-0}" -ge 25 ] 2>/dev/null; then
  echo "guard: starting a program takes ${spawn} ms here now, where a few is usual: tests that start many will be slow" >&2
fi
gpu_meter=$(dirname "$0")/gpu.py
gpu_peak=0
gpu_mode=
recov_base=$(gpu_stat recoveryCount)
SECONDS=0
job_start=$(date +%s)

relay_dir=""
if [ ! -t 1 ] || [ ! -t 2 ]; then
  relay_dir=$(mktemp -d "$state/out.XXXXXX") || exit 2
  # A terminal stays the job's own; what isn't one goes through a file. Reopened, /dev/stdout
  # is the guard's own stdout, as /dev/fd/1 is on macOS.
  out_to=/dev/stdout err_to=/dev/stderr one=""
  if [ ! -t 1 ]; then out_to=$relay_dir/out; mkfifo "$out_to" || exit 2; fi
  if [ ! -t 2 ]; then
    # One file when the two are one, so what's said keeps its order.
    # By its exit, not its output, which $( ) would take for its own.
    if [ ! -t 1 ] &&
      perl -e 'exit(join(":", (stat STDOUT)[0, 1]) eq join(":", (stat STDERR)[0, 1]) ? 0 : 1)'; then
      one=1
    else
      err_to=$relay_dir/err; mkfifo "$err_to" || exit 2
    fi
  fi
  # Held both ways by the guard, so neither end's open waits on the other's.
  mkfifo "$relay_dir/ctl" "$relay_dir/ack" || exit 2
  exec 7<> "$relay_dir/ctl" 8<> "$relay_dir/ack" || exit 2
  perl -e "$relay" "$relay_dir" 7>&- 8>&- &
  relay_pid=$!
fi
# Once the job has ended: what it wrote is copied on, and nothing it left holds the guard's
# output after the guard.
relayed() {
  [ -n "$relay_dir" ] || return 0
  echo done >&7
  # A trap run within the timed read is cut off when the read's second is up: a stop here once
  # ran `stop_tree`, whose wait outlasted it, and never stopped the job or ended the guard,
  # which waited on for good (claude-5's 0.40 check). `child` is cleared before this, so the
  # trap here only exits.
  local said=""
  until [ "$said" = copied ]; do
    read -r -t 1 -u 8 said && continue
    kill -0 "$relay_pid" 2>/dev/null || return 0
  done
}
# Once what the job left has been looked for: the job's pipes are let go.
released() {
  [ -n "$relay_dir" ] || return 0
  echo reaped >&7
  wait "$relay_pid" 2>/dev/null
}

# One compile cache for every worktree (to-do #140): a job's rustc goes through sccache when it is
# installed, its disk cache beside guard.log in the common git dir (3 GB), so a crate built in one
# worktree is not built again in the next (a cold build took about 740 s of CPU, and about 400
# with the cache warm). Cargo's own incremental builds stay on and stay local: sccache skips them,
# and they make an edit's rebuild about 10 s of CPU where without them it is about 65. The server
# is the job's own (harness/sccache-job.sh): on a port of its own, in the job's process group, so
# the memory budget counts the compiles it runs and a stop ends them (a server started here would
# run them outside the job, and its budget would read low). CELLIX_SCCACHE=off, or a RUSTC_WRAPPER
# of the person's own, leaves a job as it was; without sccache the guard says so once.
compiles=no
case "$*" in *cargo*|*rustc*|*nextest-run*) compiles=yes ;; esac
if [ "$compiles" = yes ] && [ "${CELLIX_SCCACHE:-on}" != off ] && [ -z "${RUSTC_WRAPPER:-}" ]; then
  if command -v sccache > /dev/null 2>&1; then
    export SCCACHE_DIR=${SCCACHE_DIR:-$state/sccache}
    export SCCACHE_CACHE_SIZE=${SCCACHE_CACHE_SIZE:-${CELLIX_SCCACHE_SIZE:-3G}}
    export RUSTC_WRAPPER=sccache
    label=${label:-$1} # the log names the command, not the wrapper
    set -- "$(dirname "$0")/sccache-job.sh" "$@"
  elif [ ! -e "$state/sccache-said" ]; then
    : > "$state/sccache-said"
    echo "guard: no shared compile cache: sccache isn't installed (brew install sccache); jobs build as before" >&2
  fi
fi

# The job's leader makes a process group of its own (`hold_group`), so ^C reaches the guard
# first.
if [ -z "$relay_dir" ]; then
  CARGO_BUILD_JOBS=$jobs RUST_TEST_THREADS=$threads CELLIX_GPU=$gpu \
    nice -n 10 taskpolicy -c utility perl -e "$hold_group" -- "$@" < /dev/null &
elif [ -n "$one" ]; then
  CARGO_BUILD_JOBS=$jobs RUST_TEST_THREADS=$threads CELLIX_GPU=$gpu \
    nice -n 10 taskpolicy -c utility perl -e "$hold_group" -- "$@" < /dev/null > "$out_to" 2>&1 7>&- 8>&- &
else
  CARGO_BUILD_JOBS=$jobs RUST_TEST_THREADS=$threads CELLIX_GPU=$gpu \
    nice -n 10 taskpolicy -c utility perl -e "$hold_group" -- "$@" < /dev/null > "$out_to" 2> "$err_to" 7>&- 8>&- &
fi
child=$!
job_group=$child
# Its group made before it's named anywhere, or signalled by it.
while ! kill -0 -- "-$child" 2>/dev/null && kill -0 "$child" 2>/dev/null; do sleep 0.01; done
# Beside its lock, so a peer's look says what's in this group as this job's, with no command
# for its reader to end it by.
echo "$child" > "$lock/group"
# Its start as `ps` says it, which the stop compares with the leader's then (`stop_tree`).
job_leader_lstart=$(TZ=UTC LC_ALL=C ps -o lstart= -p "$child" 2>/dev/null | sed 's/ *$//')
# Its start to the microsecond, which its number can't share with a process given it later:
# what was the job's is told by it once the job has ended (harness/reap.py).
job_leader_start=$(python3 -I "$(dirname "$0")/reap.py" started "$child" 2>/dev/null)
# The run's own folder as the job starts, as well as once it has ended: one the job takes away
# before then still names what it started there (harness/reap.py's `own`).
own_start=$(python3 -I "$(dirname "$0")/reap.py" own "${CELLIX_GUARD_OWN:-}" 2>/dev/null)

killed=""
tick=0
while kill -0 "$child" 2>/dev/null; do
  sleep 0.5
  tick=$((tick + 1))
  sample=$(tree "$child"); mb=${sample%% *}
  [ "${mb:-0}" -le "$peak" ] || peak=$mb
  if [ "${mb:-0}" -gt "$mem_mb" ]; then killed="over memory budget: ${mb} MB > ${mem_mb} MB"
  elif [ "$SECONDS" -ge "$timeout_s" ]; then killed="timeout after ${timeout_s}s"
  elif [ $((tick % 6)) = 0 ]; then
    free=$(free_pct); level=$(pressure)
    if [ "${level:-1}" -ge 4 ] || [ "${free:-100}" -lt 10 ]; then
      killed="system low on memory: free ${free:-?}%, pressure ${level:-?}"
    fi
  fi
  if [ -z "$killed" ] && [ "$gpu" = 1 ] && [ $((tick % 2)) = 0 ]; then
    recov=$(gpu_stat recoveryCount)
    # Use the same descendant snapshot as the RSS check. A locked Mac can
    # add over a GiB of GPU allocations at the minute tick with no job at all.
    # shellcheck disable=SC2086
    reading=$(python3 -I "$gpu_meter" "$gpu_mb" $gpu_mode $(printf '%s\n' "$sample" | cut -s -d' ' -f2-))
    measured=$?
    # After a footprint timeout, keep sampling at the usual cadence with
    # the stricter charge instead of waiting three seconds on every tick.
    case "$reading" in *" via libproc"*) gpu_mode=--libproc ;; esac
    if [ "${recov:-0}" -gt "${recov_base:-0}" ]; then killed="GPU reset detected: $reading"
    elif [ "$measured" -eq 1 ]; then killed="over GPU budget: $reading"
    elif [ "$measured" -ne 0 ]; then killed="GPU measurement failed: $reading"
    elif [ -n "$reading" ] && [ "${reading%% *}" -gt "$gpu_peak" ]; then
      gpu_peak=${reading%% *}
    fi
  fi
  if [ -n "$killed" ]; then
    case $killed in
      timeout*)
        if where=$(snapshot "$1"); then
          killed="$killed; what it was doing: $where"
          running=$(head -5 "$where/running-tests.txt" 2>/dev/null | paste -sd, - | sed 's/,/, /g')
          [ -z "$running" ] || killed="$killed; tests running then: $running"
        fi ;;
    esac
    echo "guard: stopping job: $killed" >&2
    # Read while their parents still tie them to the job: the stop ends those.
    away=$(apart "$child")
    case $killed in timeout*) stop_tree ;; *) stop_tree now ;; esac
    wait "$child" 2>/dev/null
    relayed
    job_end=$(python3 -I -c 'import time; print(time.time())')
    code=137; case $killed in timeout*) code=124 ;; esac
    record "$1" "$code" "$killed${stop_said:+; $stop_said}"
    said_apart "$away"
    reap > /dev/null
    released
    exit "$code"
  fi
done
wait "$child"
code=$?
# Ended: a stop of the guard from here on signals nothing, as its leftovers are listed, not
# signalled. While it was still set, a stop as the output was copied on ended what the job
# left in its group, whose number could be another's by then (claude-2's 0.40 check).
child=""
relayed
job_end=$(python3 -I -c 'import time; print(time.time())')
if [ "$gpu" = 1 ]; then
  record "$1" "$code" "peak GPU: $gpu_peak bytes${gpu_mode:+ (libproc)}"
else
  record "$1" "$code" ok
fi
left=$(reap)
released
if [ "$left" = failed ]; then
  # Not a count: what's running is unknown.
  if [ "$code" = 0 ]; then
    echo "guard: the job passed, but what it left running couldn't be looked for: failing it" >&2
    code=70
  fi
elif [ "${left:-0}" -gt 0 ] && [ "$code" = 0 ]; then
  echo "guard: the job passed but left $left program(s) built here running, listed in $log with the command that ends each; nothing was signalled: a test that leaves one running is a bug, fixed where it starts" >&2
  code=70
fi
exit "$code"
