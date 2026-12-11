# A false "needs you" from an agent's own command

Reported by the person on 11 December 2026, with two pictures; to be fixed by Codex. Read
`AGENTS.md` first and follow it exactly. Small and self-contained: do this before
`docs/plans/layouts.md`.

## What they saw

- Workspace `sem_search` on the bar said **needs you**, while its Claude Code was idle at its
  prompt with background tasks running (a paper revision: tectonic builds, persona reviews).
  Nothing was asking the person anything.
- The Notifications page's NEEDS YOU row was a red ⊗ and a raw shell command:
  `S=~/scratch/sem_search/main_pbrev3.eUGmz1; cd artifacts/paper/B && tectonic -X compile
  --keep-intermediates --outdir build main.tex > $S/build.log 2>&1; echo build=$?; grep -o
  "newlabel{paper:contentend}…" build/main.aux; cd…`. In their words: "Even though there is no
  action, Cellix tells me that needs you" and "this message is not really actionable by me".

## The cause (found by reading; confirm with a failing test first)

1. `cellix_agent::hook::is_test_command` (`crates/cellix-agent/src/hook.rs`, `TEST_COMMANDS`)
   counts a command as a test run when its **whole text contains** any of 13 strings anywhere
   (`pytest`, `jest`, `go test`, `cargo test`, `make test`, `harness/x`…). A compound command, a
   path or a word that happens to hold one (`digest`, `algo test`, a script's name) counts.
2. A test run that exits non-zero becomes `inbox::Kind::TestFailed`
   (`App::note_test` in `crates/cellix/src/app.rs`), and `Kind::needs_you` is true for every
   kind but `Finished`, so the workspace says needs you. A compound command's exit is its last
   part's: `grep` finding nothing is 1.
3. `test_summary` titles it `"{command} failed"` when cargo's "N passed; M failed" lines aren't
   in its output, so the row is the raw command.

## What to build

- **Recognise a test run by its program, not its text.** Split the command into its parts
  (`;`, `&&`, `||`, `|`, newlines), skip leading `VAR=value` assignments, `cd …` and `env`, and
  count it only when a part *starts with* a test command (`cargo test`, `pytest`, `npm test`,
  `go test`, `harness/x test|check|verify`…), word by word. Keep the list; tests for the cases
  above, including the person's exact command (not a test run) and `cd x && cargo test` (one).
- **A failed run the agent is still working on isn't the person's.** While the agent's turn is
  running (or its background tasks are), a failed run is shown on its tab and Task view as today
  but doesn't make the workspace "needs you". If the agent's turn ends with its last test run
  failed, that is news, filed with Finished ("Claude Code finished; 3 of 120 tests failed"), not
  under NEEDS YOU. Check `docs/DESIGN.md` (Inbox / Notifications, "What waits for the person")
  and change it there in the same commit; the person's rule is that a list shows only what a
  press acts on, and "needs you" means the agent is waiting on them (a permission, a question, a
  plan, a reply).
- **Say it in words, never the raw command.** A row's title is what happened ("Tests failed:
  3 of 120", or "A test run failed" with the program's name, e.g. "cargo test failed"); a long
  command goes in the detail, cut to its test part with an ellipsis. Its button opens what shows
  the failures (as `See Failures` does today).
- Clear any "needs you" already raised this way when the next run passes or the turn ends, as
  `drop_kind` does today.

## Proven by

- Unit tests for the new matching in `hook.rs` (the person's command, compound commands, a path
  containing "test", `harness/x verify`).
- `App` tests: an agent's background command that exits 1 and isn't a test run raises nothing;
  a failing `cargo test` while the turn runs doesn't make the workspace needs you; a turn ending
  with a failed run files it with Finished in words; the Notifications page row reads in words.
  Use the stand-ins the inbox tests use (search for `TestFailed`, `note_test`, `above_tests.rs`);
  never a real agent.
- `harness/features.json` entries; the Notifications tour scenes
  (`TOUR_ONLY=… harness/x tour`, search `harness/live/tour.py` for "Notifications") looked at,
  and the `ui-expert` agent's review if the rows' look changed.

## Gate rules

As in `docs/plans/layouts.md`, "Gate rules that have bitten recently": cargo only through
`harness/x`; run the gate with `CELLIX_HELD`, `CELLIX_NAME`, `CELLIX_AGENT` unset; stage, then
verify, then commit; no index loops (CI's clippy is newer); never depend on git's default branch
or the bar's leftover columns. Commit on a branch of your own; don't push or release. Add a
`docs/PROGRESS.md` entry.
