# Working on Cellix

Cellix is a terminal-native, mouse-first editor for reviewing and correcting agent
work. Read `docs/DESIGN.md` for what it is and why. This file says how to work here.

## Start of a session

1. `harness/x status`: machine state and progress.
2. Read the last entry of `docs/PROGRESS.md`.
3. `harness/x next`: the next feature. Work on one at a time, in order.

## Rules

**Never run `cargo build`, `test`, `check`, `clippy` or `run` directly.** Use
`harness/x`, or `harness/guard.sh -- <command>` for anything else that is heavy. This
machine is shared with other work and is often under memory pressure. A hook refuses
direct runs. The guard runs one job at a time, across all worktrees, and may wait for
memory. `CELLIX_GUARD_SLOTS=2` lets a second job run beside it when the person says the
machine has room; that job waits for 30% of memory free and for the 1-minute load average
to be under 1.5 times the cores (`CELLIX_GUARD_SLOT_LOAD`), since tests beside other work
on a busy machine ran ten times slower, and the limits that stop a job stay the same. Exit 75
means it was never admitted, 137 that it was killed for memory or GPU use, and 124 that it
timed out; a job that timed out leaves what each of its processes was doing, and a sample of
each test binary, in `.git/cellix-guard/timeouts`, named in its line of `guard.log`. The budgets count all the job
started; a stop ends its process group, and what it started apart from it, in a session of its
own as the cellix a PTY test drives is, the stop can't reach: each still running is listed with
what it holds and the command that ends it. A program the job left that writes after the guard has
left usually ends then, of a broken pipe, once it has been reported. Exit 70
means the job passed but left a program built here running: `guard.log` lists each with the test
that started it, where that's known, and the command that ends it, which checks it's still the
process that started then, or, where its number may be another's now, says to check it first.
Another guarded job's programs are listed as that job's, with no command. The guard never signals
one: fix the test where it leaks, then run that command yourself. Treat
137 as a bug to find. Do not raise budgets to get past it.

**Tests never reach the person's own Cellix.** Every test binary includes `crates/test_env.rs`,
which gives its whole process a home, cache, data and config folder of its own under /tmp before
`main`, so whatever a test starts inherits them; `every_test_build_stands_in_a_home_of_its_own`
fails on one that leaves it out, and a test build that would write a plugin, settings or the
sessions folder outside /tmp fails loudly. The guard does the same for a job that runs tests,
a test binary or an example. A harness script ends the hosts of every cache it gives a scene
(`harness/live/leftovers.py`), on a TERM too.

**Nothing GPU runs by default.** Cellix has no GPU code. Windows opened for real-terminal
checks, as in `harness/visual.sh` and `harness/live/scroll.sh`, go through
`harness/guard.sh --gpu`. They take focus, so anything the user types lands in them.

**A feature is done when a test proves it.** Set `"passes": true` in
`harness/features.json` only when the test named there exists and passes, and that
test drives real behaviour. `harness/x verify` fails if the test is missing. Never
weaken, skip or delete a test to pass. If a feature's test is wrong, fix it and say so
in `docs/PROGRESS.md`.

**Test through the outside when you can.** Prefer, in order:
- `App` tests: send input events and assert on the rendered `Grid`.
- PTY tests in `crates/cellix/tests`: the real binary, driven by keys and mouse.
- `harness/x mux`: the real binary inside tmux and Zellij.

To see the interface, run `harness/x snapshot` and read the PNG. It needs no terminal or
window. `harness/visual.sh` opens real windows, so use it only to check terminal behaviour.

**Look at every surface a UI change can reach before calling it done.** `harness/x tour`
drives the real binary through a headless terminal and writes a PNG of each surface to
`target/tour`, going through the tile cache and smooth scrolling as a real terminal does.
Beside each PNG is the screen's text, and `manifest.json` says which commit each picture is
of. A scene waits for words its surface shows, and one that never gets there fails rather
than leave a picture of the wrong screen: read the failures before the pictures. A step
names the place it presses by the words the screen has there (`["click", ["Words"]]`, in
`harness/live/term.py`), so it still lands when the layout moves. Take the
scenes the change can reach, with `TOUR_ONLY=a,b`. The whole tour is over two hundred scenes
and most of an hour: it's for a change to what every surface shares, such as the theme, the
measures, the grid or the fonts. Then have the `ui-expert` agent review those pictures, and
fix what it finds. Tests have repeatedly passed on things that looked wrong.

**A feature's test exists on Linux and macOS alike.** CI's Linux check and the Mac's verify
each want every passing feature's test named in their log. A test for one system is a
wrapper built everywhere, `#[cfg_attr(not(target_os = "macos"), ignore = "why")]`, that
calls the body under `#[cfg(target_os = "macos")]`. `every_feature_test_is_built_on_linux_and_macos`
fails on one that isn't.

**Before a release, run the hand checks.** `harness/x hand` drives a real Ghostty and the
packaged Desktop through what a person checked by hand: Force Quit and Cmd+Q with an agent
running, the terminal-browser socket with two windows, Desktop's Keep Running and reopening,
and a divider drag. It opens windows, so it runs only when asked, needs the screen unlocked,
and writes `target/hand/report.txt`. `harness/x scenes` pictures Desktop's own surfaces, each
in a window of its own, so it needs the person's yes. `harness/x scenes-linux SCENE...` takes
them in the Linux container on a virtual screen instead, with no window here and no yes: the
index's tree, or `CELLIX_SCENES_TREE`'s, as `target/desktop-scenes/desktop-<scene>-linux.png`,
then the air check. Compare them with Linux pictures only: Desktop draws its own window buttons there.
`harness/x windows-check [revision]` compiles the workspace and Desktop, tests included, for
Windows in the Linux container, since this Mac can't, and Windows breaks otherwise show only on
GitHub after a push. Run it on the final tree and on the release's. It compiles only and runs
nothing, and it builds for `x86_64-pc-windows-gnu`, not msvc as CI and the release do: a green
there is no more than that.

**The air rule is measured.** The tour, and `harness/x scenes`, end with `harness/x air`, which
finds words and icons closer than 8 px to a line or edge and fails on any that is new or
tighter against `harness/air-baseline.json`, marking them in red beside the pictures. Fix
what it finds; accept a reviewed change with `AIR_ACCEPT=1 harness/x air <pictures>`.

**Every feature must work on the cell tier.** All UI draws to the `Grid`. Backends only
present it, so a feature never talks to a backend directly.

## Finishing a change

1. `harness/x verify` passes. It runs `check`, then `desktop` (Desktop's fmt, Clippy and tests with
   `cli-smoke`, against the CLI it has just built), then proves each passing feature's test.
2. Commit one feature per commit, with a plain message saying what changed and why.
3. Add a short entry to `docs/PROGRESS.md`: what was done, what is unverified, what is next.

If a design decision changes, update `docs/DESIGN.md` in the same commit.

## Map

| Path | Holds |
|---|---|
| `crates/` | The workspace; `docs/DESIGN.md` lists each crate's role |
| `crates/cellix/integrations` | The Claude Code, Codex and Gemini CLI plugins, built into the binary |
| `harness/x` | Task runner |
| `harness/guard.sh` | Resource guard |
| `harness/features.json` | Feature ledger, the source of truth for progress |
| `spikes/pixel-budget` | Rendering spike; its numbers are in the design doc |
