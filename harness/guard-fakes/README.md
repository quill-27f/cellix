# A quiet machine for the guard's own tests

`test_guard_queue.py` and `test_guard_reap.py` put this folder first on the guard's `PATH`. The
guard then reads plenty of memory and disk free, normal pressure and no load, so the tests check
its queue and its reaper, not the state of the machine they run on. Any other call goes to the
real program.

- `memory_pressure` says 80% free.
- `sysctl` says pressure level 1 and a load of 0.10.
- `df -g .` says 500 GB available.
- `rss/ps`, put first on the `PATH` by the one test that wants it, says the process whose
  command ends with `CELLIX_FAKE_RSS_MARK` is resident at `CELLIX_FAKE_RSS_KB`, in both the
  ways the guard reads a size: its job's tree (`ps -A -o pid=,ppid=,pgid=,rss=`, and the guard's older `pid=,ppid=,rss=`) and one process
  (`ps -o rss= -p PID`). Any other process, and every call without the mark, is the real `ps`.

The disk stand-in came after 2026-12-20, when 19 GB was free on the real disk, under the
guard's 20 GB floor, and 12 of the 17 queue tests failed with "never started".

The `ps` stand-in came after 2026-12-21, when a setsid child really holding 400 MB read as 10 MB
resident on a machine whose swap was nearly full, its pages compressed or swapped out, and
the memory test's job was never stopped. The test checks the guard's counting, not the paging.
