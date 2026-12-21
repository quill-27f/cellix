# A quiet machine for the guard's own tests

`test_guard_queue.py` and `test_guard_reap.py` put this folder first on the guard's `PATH`. The
guard then reads plenty of memory and disk free, normal pressure and no load, so the tests check
its queue and its reaper, not the state of the machine they run on. Any other call goes to the
real program.

- `memory_pressure` says 80% free.
- `sysctl` says pressure level 1 and a load of 0.10.
- `df -g .` says 500 GB available.

The disk stand-in came after 2026-12-20, when 19 GB was free on the real disk, under the
guard's 20 GB floor, and 12 of the 17 queue tests failed with "never started".
