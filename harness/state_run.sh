#!/usr/bin/env bash
# The App suite on the state route (#115 step 5), in parts.
#
#   harness/state_run.sh <out> [filter...]
#
# CELLIX_APP_ROUTE=state puts each test's App on the state route (server/state_harness.rs); an
# App a server holds still draws frames. Many tests wait for the screen to show something the
# state window doesn't draw yet, and sleep out their whole wait, 20 s to two minutes, before
# failing. So the tests go in parts of PART tests (each a job the guard limits on its own) on
# STATE_THREADS threads, more than the cores, since the waits sleep.
# STATE_RUN, if set, is the command each part runs under: harness/x gives the guard.
# Until step 6 what fails is step 5's to-do list: the exit says whether all passed, and
# <out>/gaps.md lists what failed either way.
set -u
out=$1
shift
rm -rf "$out"
mkdir -p "$out"
export CELLIX_APP_ROUTE=state
run() { ${STATE_RUN:-} "$@"; }
run cargo test -p cellix --lib -- --list --format terse "$@" > "$out/list.txt" || exit $?
python3 -I harness/state_gaps.py shard "$out/list.txt" "$out" "${PART:-250}" || exit $?
code=0
for part in "$out"/part-*.txt; do
  # Names have no spaces; each runs exactly.
  # shellcheck disable=SC2046
  run cargo test -p cellix --lib -- --exact --test-threads="${STATE_THREADS:-16}" $(cat "$part") \
    2>&1 | tee -a "$out/test.log"
  [ "${PIPESTATUS[0]}" = 0 ] || code=1
done
python3 -I harness/state_gaps.py "$out/test.log" "$out/gaps.md" || exit $?
exit "$code"
