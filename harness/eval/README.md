# The harness prompt eval

Real Claude Code sessions run on the words Cellix's harness tells its agents, before and
after a change, on the same small tasks, scored against checks the agents never see.

```sh
EVAL_SCRATCH=/some/scratch/folder python3 -I harness/eval/run.py --all --condition after
EVAL_SCRATCH=… python3 -I harness/eval/run.py --summary
```

- `prompts/before`: the words of 13 to 17 December 2026; `prompts/current`: today's, kept
  equal to what the code tells agents by `the_eval_prompts_are_what_agents_are_told`
  (`CELLIX_EVAL_WRITE=1` writes them). `assigned.md` is the note Cellix types in when the
  person assigns a to-do.
- `tasks/ledger` is the task where review matters: importing a bank's CSV into a ledger of
  money, in a repo whose `dates.from_bank` reads 03/04/2026 as 4 March, though its docstring
  says day first and its one test has a day over 12. The hidden checks look there, at
  thousands separators inside quoted amounts, and at a bad row leaving the ledger unchanged.
- `tasks/notes` is one where the bug shows only by reasoning about order, as those an
  independent review of 0.39.0's batches found: two-way sync of notes with a server whose
  docstring says it delivers changes at least once and in any order, while `Store.merge`
  takes any revision that differs from its own, so a late or repeated change replaces a newer
  one. The visible tests deliver in order. A correct change passes the hidden checks; one that
  leaves `merge` as it is fails the one with a replica delivering newest first, twice.
- `EVAL_MODEL=opus` runs on Opus, its results in `results/opus/`; every model's runs count
  against the one budget.
- `tasks/<name>`: a repo the agent works in, `task.json` (the to-do and its criteria) and
  `hidden/` (the checks, copied in only to score, into a copy the agent never sees).
- `standin.py`: the `cellix` the agents run, which logs every call and answers as the real one
  does; a message for another agent is answered by the runner starting or resuming it. A
  command the stand-in doesn't know is refused with exit 2 and listed in the results, and the
  real commands the words name are proven by the App and PTY tests.
- Each agent runs in Claude Code's sandbox with none of the person's settings, hooks, plugins,
  MCP servers, skills, CLAUDE.md or memory, and no CELLIX_* or TERMINAL_BROWSER_* variable but
  its own name; the first run of a batch stops if its init event says otherwise. Runs stop at
  `EVAL_BUDGET_USD` (40) spent, counting runs set aside in `results/superseded`.
- It costs the person's own usage: ask before running it.
