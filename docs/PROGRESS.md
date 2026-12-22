# Progress

Newest entry last. Each entry says what changed, what is unverified, and what is next.
Feature status lives in `harness/features.json`.

Entries older than 2026-12-01 are in [docs/progress](progress/). Each entry is headed `## YYYY-MM-DD · Title`.

## 2026-12-01 · Cellix ends at once when its terminal closes, broker or not

- 0.21.1's CI failed on macOS in `a_stop_as_the_terminal_closes_still_ends_cellix`, as the no-agents pass had: still running 6 s after a stop with its terminal closed. Not load: run 8 at a time it failed 8 of 16 with the broker and 0 of 16 with `CELLIX_NO_BROKER=1`. A probe found the stuck Cellix in the kernel's exit (`ps` state `E`), with the watchdog never reached: its own code had ended at once. Two causes, each proved by removing it:
  - `broker::launch` kept a thread in `child.wait()` on the broker, and on macOS a thread waiting on a child holds up its process's end until the child ends, two seconds and more later. Without it, 0 of 16 failed and Cellix ended in 50–200 ms, as with no broker. The broker is now started through a child that forks it and ends at once, reaped there and then, so the broker is no child of the window's and nothing waits on it.
  - Run with the whole suite it still failed every time: the test's `forkpty` master isn't close-on-exec, so other tests' windows inherited it, and the brokers they started held it for seconds, so closing it didn't hang the terminal up. A broker now closes every descriptor but its three nulls before it runs, as it would otherwise hold any terminal its window inherited, as the SSH session's. The suite then passed 3 of 3.
- Test: `a_stop_as_the_terminal_closes_still_ends_cellix`, unchanged, which failed every whole-suite run before and passes now.
- Not done: session hosts are started the old way and inherit what the window has open too; the Linux-only `a_bibtex_that_fails_says_why` failure in the same CI run is the stand-in scripts' "text file busy" race (also `a_tip_over_the_terminals_cursor_hides_it` and `validate_all_runs_two_at_a_time_and_stop_cancels_the_rest` today), not looked into.

## 2026-12-02 · The asking card shows over a full-screen pane

- From the user's notes on a day's use: the card asking whether an agent may start another "stayed behind where the right pane was full screen"; it showed once the pane was restored. The full window's drawing (`Maximized::Pane`) ended early, before `draw_consent`; presses on the card were taken as before. It's drawn there too now.
- Test: `the_asking_card_shows_over_the_pane_filling_the_window` (ledger `consent-over-full-pane`): the card shows over the full pane and Deny answers it, the pane staying full. Tour scene `170-agent-asks-full` added.

## 2026-12-02 · A rejoined session is shown in the modes its program set

- From the user: "Codex sessions scroll doesn't work after resuming". Codex 0.172 runs on the alternate screen with the mouse its own (`?1049h`, `?1000h`, `?1002h`, `?1003h`, `?1006h`, seen in a PTY probe). A host keeps the last 4 MB of output for a viewer joining, and only re-asked focus reporting ahead of it; in a long session the rest had gone, so a Cellix opened again after an SSH drop showed Codex on the main screen with the mouse Cellix's, and the wheel scrolled the pane's empty history.
- The host now follows what drops out of what it keeps (`Modes`, in place of `Focus`), so it knows which of `KEPT_MODES` are in force where that begins, and sets them again first, the alternate screen before the rest. A mode set and taken back is not.
- Tests: `the_modes_set_again_are_those_in_force_and_the_screen_first` (ledger `held-modes-followed`) and `a_cellix_joining_later_shows_the_program_on_its_screen_with_its_mouse` (ledger `held-modes-on-join`, a program that sets Codex's modes then prints 5 MB). `a_cellix_joining_later_knows_the_program_asked_to_hear_of_focus` passes unchanged.
- Unverified: a real Codex rejoined over SSH; the kitty keyboard flags Codex pushes (`CSI > 7 u`) aren't followed, as the pane doesn't encode keys by them.

## 2026-12-02 · A to-do's dialog says when it was made

- From the user: "for tasks, I need read only creation date of the task in the popup/dialogue". The log already had it (`Item::at`, when it first appeared); the dialog's header now reads "you · #12 · created 1 Dec 2026, 14:05" (lower case on the ui-expert's word, so it reads as one phrase), in the local time (`agent_task::date_time`), and a new to-do's says nothing of it.
- Tests: `a_to_do_dialog_says_when_it_was_made` (ledger `todo-created-date`), which renames and saves a to-do and finds the date unchanged, and `a_moment_reads_in_full` (ledger `moment-in-full`). Tour 164, 168, 169 looked at: the tour's to-dos were seeded at 1, 2, 3 ms and read "Created 1 Jan 1970", so they have real times now, and a time before 2001 shows nothing.
- The ui-expert found Urgent missing from the priority row at 58 columns (scene 169): the segments kept their full width and stopped at the first that didn't fit. They narrow now to fit all five, all alike, down to the widest word with a column either side. Test: `a_narrow_to_do_dialog_offers_every_priority` (ledger `todo-priorities-fit`).

## 2026-12-02 · What an agent in Cellix can reach

- From the user's notes: "Agent cannot access the terminal from cellix", "Agent couldn't open terminal browser directly", and "Should we give context to agents about cellix capabilities when we start an agent in it".
- The person's Terminal tabs had no name an agent could use, so `cellix agent ls` and `read` never saw them. They're listed now as `terminal`, `terminal-2` and on (`team_core::terminal_names`), kind `terminal`, and `read` gives their screen; `send` and `stop` are refused with what to do instead, since typing in one runs commands as the person, outside the leave the agent's own tools ask. The broker watches held terminals as well as members, so it answers the same.
- `cellix open <url>` shows a page in the side pane's browser, as Open in Browser does, or the system's where the pane can't, and tells the agent which. terminal-browser's `--split`, which the user's skill tells agents to use, can't open a pane in Cellix: it speaks a terminal socket protocol (`TERMINAL_BROWSER_TERMINAL_SOCKET`: hello, getCurrentPane, split, listPanes…) that Cellix could serve, not done.
- An agent started in the side pane (one with `CELLIX_NAME`) is told at SessionStart, through `additionalContext`, that it runs in Cellix, its name, and the commands it can use (`hook::in_cellix`), for Claude Code, Codex and Gemini CLI. Codex 0.172's binary has `additionalContext` for its hooks; not seen in a real Codex or Gemini session.
- Tests: `agents_read_the_persons_terminal_but_dont_type_in_it` (ledger `agents-read-terminal`), `an_agent_shows_a_web_page_in_the_side_panes_browser` (`open-url-in-pane`), `an_agent_in_the_pane_is_told_what_cellix_offers_it` (`agent-told-cellix`).
- Not looked into: "Agent needs you is not working properly", asked the user what they saw.

## 2026-12-02 · Release 0.22.0

- On the user's word, "After all fixes, release autonomously without waiting for me". 0.22.0 is `4ac195be` (the asking card over a full-screen pane), `90560eef` (a rejoined session's modes, Codex's scroll), `a986af34` (a to-do's creation date, every priority when narrow) and `1a509ba2` (agents read the person's terminal, open pages, and are told what Cellix offers). A minor version for what it adds. README and CHANGELOG say so.
- Before this: a pass of every test with no agent on the PATH (passed), and Linux's input path (crossterm's `use-dev-tty`) on macOS, run twice at a load of about 20. The first run failed `a_blinking_caret_costs_a_placement_and_no_wake_of_its_own` (2.12 wakes a second) and `a_terminal_that_goes_without_a_hang_up_still_ends_cellix`, Cellix ending with 101, a panic, which its closed terminal swallowed; the second failed `an_idle_window_wakes_only_when_something_is_due` and `tiles_go_as_files_to_ghostty_here_and_look_the_same_for_fewer_bytes` and passed the exit test. Each passed alone after, the exit test 4 of 4. The wake and tile tests are the known load-sensitive ones; the exit test's panic, in macOS with Linux's input path, a pairing only this pass builds, is unexplained.
- Unverified: a real Codex rejoined over SSH; the start-up context in a real Codex and Gemini CLI session. Open from the user's notes: "Agent needs you is not working properly", asked what they saw; terminal-browser's `--split` inside Cellix, through its terminal socket protocol.

## 2026-12-02 · "Needs you" when asked, and only then

- From the user: "Agent needs you is not working properly … Sometime I see agents need you but it's only main thread waiting for sub-agents and nothing waiting for me or sometimes, I see working but agent has a survey waiting for me".
- Two causes, read in Claude Code 2.1.326's code and seen in a real session with logging hooks. Its `permission_prompt` notification, the only word Cellix had of a dialog or question, comes six seconds after it shows (`jqn=6000`), and only if it's still there; `PreToolUse` and `PermissionRequest` fire as it shows. And any tool finishing set the agent working, a subagent's too, so a question waiting while helpers worked read as answered.
- Claude Code's plugin now runs `cellix hook asks` on every `PermissionRequest` (the plan keeps its own) and on `PreToolUse` for `AskUserQuestion`, and `cellix hook helper-ended` on `SubagentStop`. Hooks say which worker they fired in (`AgentEvent::by`, from `agent_id`, `""` for the agent itself). Cellix keeps what each worker asks (`Agents::settle`): the session needs you while any does; that worker's next tool, or its ending, answers it; news of the whole session (a prompt, the end of a turn, the idle notification) answers all; the late notification keeps the question's own words.
- Tests: `an_agent_needs_you_until_the_one_that_asked_goes_on` (ledger `asking-held-by-who-asked`), `claude_code_says_who_asks_as_it_asks` (`claude-says-it-asks-at-once`).
- Unverified: a subagent's own permission dialog in a real session (the probe ran in auto mode, where few ask); a dialog the person denies in the agent itself ends the turn without a tool, and shows "needs you" until the next prompt or the idle notification a minute on, as before. Codex and the others are unchanged: their hooks don't tell workers apart.

## 2026-12-02 · terminal-browser opens its pages in Cellix's browser tab

- From the user's notes: "Agent couldn't open terminal browser directly". Their terminal-browser skill tells agents to run `terminal-browser open <url> --split right`, which asks the terminal it runs in for a pane: run in the side pane, it asked the terminal outside Cellix, or found none.
- terminal-browser 0.16.3 (read from its installed source map) asks a terminal named in `TERMINAL_BROWSER_TERMINAL_SOCKET` instead of guessing one: a connection per request, a line of JSON each way (`{id, method, params, caller}`, answered `{id, result}` or `{id, error: {message}}`), methods hello, getCurrentPane, split, listPanes, neighbor, sendText, pasteKey, focusPane. A split carries the command to run in the new pane, terminal-browser's own launcher with `open <url> --split-dir=…`, and it then waits 20 s for that browser to register. Plain `open` without a terminal of its own, and `new-tab` with no browser open, split too.
- Each window answers that socket for its folder (`browser_socket`, beside the agents' socket, `<hash>.browser.sock`), set for every program the side pane starts, by the window and by the broker. Every pane is in one tab, `cellix`; a pane is a side-pane tab by its serial, the caller's found by its process and those that started it. A split runs its command as the browser tab, in place of any page there, as `cellix open <url>` does, and only when that command is terminal-browser opening a page; anything else is refused. neighbor, sendText and pasteKey aren't offered, so nothing types into a pane. Where the terminal shows no pictures the split is refused with `cellix open <url>` as the way. The SessionStart context and the agents' skills say terminal-browser works here.
- Tests: `terminal_browser_opens_its_split_in_the_side_panes_browser` (ledger `terminal-browser-split-in-pane`) speaks the protocol to a running App over its socket: hello, getCurrentPane from outside a pane and from the browser's own process, a split that starts a stand-in launcher in the browser tab with the socket in its environment, listPanes, sendText and a split of `sh` refused, and the socket gone with the window. `only_terminal_browser_opening_a_page_runs_in_the_pane`, `a_process_is_found_with_those_that_started_it`.
- Seen for real: the installed terminal-browser 0.16.3, run with the variable pointing at a stand-in answering as Cellix does, sent hello, getCurrentPane and a split whose command is its `bin/terminal-browser open https://example.com --split-dir=right`, which Cellix accepts. Not seen: the real terminal-browser opened through a real Cellix window, which needs a terminal that shows pictures; the browser started in the pane asks the socket too and should find itself in the browser's pane.

## 2026-12-02 · Release 0.23.0

- On the user's word, "After these two release again automatically". 0.23.0 is `6587e84e` ("needs you" as soon as an agent asks, until the worker that asked goes on) and `5105e70a` (terminal-browser opens its pages in Cellix's browser tab). A minor version for what it adds. README and CHANGELOG say so.
- Unverified: the real terminal-browser through a real Cellix window; a subagent's own permission dialog in a real Claude Code session.

## 2026-12-02 · Agents know what's left on the to-do list

- From the user, asked whether agents are told about Cellix's to-dos: they were told the list existed (`cellix todo`, at session start, and in the cellix-agents skill), not what was on it, and Claude Code's newer `TaskCreate` and `TaskUpdate` weren't mirrored, only `TodoWrite`. Both are in Claude Code 2.1.326; the user's recent sessions used neither, so the second cost nothing yet.
- An agent started in the side pane now hears at its start how many to-dos are open, how many urgent, and the first three by priority with their numbers (`hook::open_todos`, added to `in_cellix`'s context). Claude Code's task tools write one to-do each under `cc-<session>-<task>` (`hook::mirror_tasks`, `todos::add_as`): created, started, finished, renamed, deleted; an update to a task made before Cellix heard of it brings it in once it says its words.
- Tests: `an_agent_starting_is_told_what_is_left_to_do` (ledger `open-todos-at-start`), `claude_codes_tasks_are_the_workspaces_to_dos` (`claude-tasks-mirrored`). One commit for the two, as they're one answer to one question.
- Unverified: the context and the task mirror in a real session.

## 2026-12-02 · Release 0.23.1

- On the user's word ("Yes, first release the fix"). 0.23.1 is `9cabd83a`: agents starting in the side pane hear what's open on the to-do list, and Claude Code's `TaskCreate`/`TaskUpdate` fill it. A patch version.
- Next, on the user's word the same day: Compass, built end to end and released after this one.

## 2026-12-02 · Compass, slice 1

- Compass tracks all the person's projects: where each stands, what changed and why, what needs them, and a research project's runs and paper. This slice has no UI; the views come next, on `cellix_review::compass`.
- `compass::read(&Tracked, now) -> Project` reads a folder from its git history (release commits, `v` tags, commits per day, milestone merges, branches not merged), `CHANGELOG.md`, the decision file (each heading's first date from one `git log -p` of the file), the progress file, the status page's date, the to-dos, the notes in `.cellix/compass.jsonl`, and for research `runs/*/results.json`, `runs/reference.json` and the paper's sections. It works out the status, where it stands in one sentence, what needs the person, and flags; `since(&project, t)` says what changed after a time. `Cache` keeps a read until HEAD, the refs, a file read or the hour changes.
- Measured, the whole `cellix compass --json` process in a debug build: this repo (741 commits, 59 releases) 50 to 70 ms, adpilot (1,929 commits, 39 decisions, 41 side branches) 60 to 80 ms, read only.
- Tests: `a_product_is_read_from_what_it_keeps`, `the_status_follows_what_needs_you_and_the_last_commit`, `where_it_stands_is_one_sentence_from_the_freshest_source`, `since_says_what_changed_in_a_few_sentences`, `a_research_project_reads_its_runs_and_paper`, `the_cache_keeps_a_read_until_its_sources_change` (ledger `compass-*`, milestone 19).
- Unverified: a decision file renamed in its history loses the dates from before the rename (it falls back to the file's time); a branch nested in a folder (`feature/x`) moving doesn't change the cache's stamp until HEAD or the hour does.
- Tracking and the CLI: what's tracked and when the person last looked are kept machine-wide in `~/.config/cellix/settings.json` under `compass`. `cellix compass [--json]`, `track [<folder>] [--research] [--finished]`, `untrack`, `note --kind … --why …`, `confirm|dismiss <id>` (refused to an agent) and `--skill`. Printed for the person, `cellix compass` remembers they looked and says what changed since. Tests: `compass_tracks_projects_and_holds_agents_notes_for_the_person`, `tracking_is_kept_beside_the_other_settings`, `the_guide_is_the_skills_compass_section`.
- What agents are told: an agent started in the side pane of a tracked project hears at SessionStart, in one paragraph, to record only what can't be read from code, commits or files, as one plain sentence with its reason, to keep numbers in `runs/<name>/results.json`, and that its notes wait for the person's yes; the `cellix-agents` skill has a Compass section. Test: `an_agent_in_a_tracked_project_is_told_what_to_record`. Not seen in a real agent session.
- Next: the Compass views, on this API; whether `.cellix/compass.jsonl` should be committed with the project rather than ignored like the to-dos (ignored for now).

## 2026-12-02 · Compass, slice 2: in the window

- Where a project stands, when it quotes the last commit's subject, leaves out the ids the subject ends with ("Native phone apps first (D31, D14)" is "Native phone apps first."; also ", D39" and ": D4"). Test: `a_commit_subject_loses_the_ids_it_ends_with` (ledger `compass-where-no-ids`).
- The plan then and now, in the model: `drift(&project, Since::Start | Since::Time(t))` compares the plan file's `##`/`###` headings as first committed, or as they were at a time, with the file now (kept, added, gone, matched without numbers), with the decisions and changes after it and a summary line. Test: `a_plan_is_compared_then_and_now` (`compass-drift-model`).
- The surfaces (`compass_view`, `app/compass_ui`, the thread in `compass`): the sidebar's Compass view (eighth across the top, after To-dos; untracked it offers Track this workspace and an It's research box; tracked it shows status, where it stands, what needs you with an agent's note as a card to answer, the project's parts and recent decisions); the item at the right of the bar at the foot (Compass and "N need(s) you" in the attention colour, the mark and the count under 100 columns), which opens All projects; All projects (since you last looked, a lane per project over a shared span of weeks, Manage); a project's page with Map (lanes, a press on a mark shows its detail in three layers and its evidence), Decisions (grouped) and Plan then and now. Palette: View: Show Compass, Compass: All projects, Compass: Track this workspace, Compass: Stop tracking this workspace. Reading is on a thread per window, at once on a change, every 5 s for notes and HEAD, every minute otherwise; the first read starts at the first poll, since what a thread hands back before the loop's wake pipe exists waited a minute (the tour caught it).
- Decided where the brief left room: the page is one tab, as Settings is, that shows All projects or one project ("← All projects" goes back, Escape too); opening All projects marks every project looked at as it opens and keeps the old times while it stays open; the bar's count uses the bar's own needs-you dot and colour rather than a new chip; the sidebar grew to 29 columns at its widest (eight views need 26), so a 72-column window's file has 46 columns where it had 49.
- Tests: `a_workspace_is_tracked_from_the_sidebar` (`compass-sidebar-track`), `an_agents_note_confirmed_from_the_sidebar_leaves_what_needs_you` (`compass-note-answered`), `the_bar_item_counts_what_needs_you_and_opens_all_projects` (`compass-bar-item`), `a_project_row_opens_its_map_and_a_mark_shows_its_detail` (`compass-project-map`), `the_plan_then_and_now_lists_headings_kept_added_and_gone` (`compass-plan-view`). Four tests that measure tight fits beside the sidebar (`an_agents_tab_shows_…`, `vim_keys_work_in_the_boxes_written_in`, `a_cards_buttons_say_…`, `tabs_cut_short_stand_apart_…`) have windows a column wider, so the file keeps the room they were written for.
- Tour: `200-compass-side-untracked`, `201-compass-side-tracked`, `202-compass-all`, `203-compass-map`, `204-compass-decisions`, `205-compass-plan`, `206-compass-bar-narrow`, on three fixture projects the tour builds (atlas, harbor, lumen). The settings' Gear and Hide Sidebar presses moved a column.
- The ui-expert reviewed the pictures; fixed from it: rings drawn off-centre, chips shorter than their words, the card's and the detail panel's uneven padding, "Product" and "Needs you: decide:" said twice, the research box after the button it sets, the bar item's count standing apart from its name, and the To-dos badge 6 px from Compass's icon (now 8). Left: week labels sit on whole columns, so their gaps vary by up to 28 px; marks are 9 to 16 px where the board's are larger; needs-you stays the app's attention red (the board has amber), as every other needs-you in Cellix is; an unanswered note shows its Yes and No both in the sidebar card and in the detail beside it.
- Unverified: a research project's runs and paper have no surface of their own yet (its lane and counts only); Edit on a note isn't offered (the CLI has none either); the light theme and the cell tier weren't pictured; many tracked projects (each window reads them all on its own thread).

## 2026-12-02 · Compass, slice 4: research

- The research read model: a run's `results.json` now has its method, dataset, status in words (done, running, queued, failed and their synonyms), progress as a share or a percentage, metrics nested or flat, started and finished as a date or epoch seconds, and a note; published rows from `runs/reference.json` as a list or under `rows`; the table's columns in the reference file's order; `best` per column over final rows, lower for losses, errors, perplexity and time by name; sections with their line and state (written, draft under 150 words or with a TODO, not started), out of date where an unconfirmed paper note names them, else on the paper; figures with their captions, found as LaTeX finds them. At most 200 runs, none over 1 MB. `cellix compass --json` carries it. An agent in a research project is told the formats and `--kind paper` at SessionStart, and the skill says the same. Tests: `a_research_table_paper_and_figures_are_read_as_written` (`compass-research-model`), `compass_json_carries_a_research_projects_table_paper_and_figures` (`compass-research-json`), `an_agent_in_a_research_project_is_told_the_results_formats` (`compass-research-told`).
- The Research view: a fourth tab on a research project's page, and a row under This project ("2 of 3 runs"); a product has neither. Table 1 with the published rows and the runs, a column per metric (reference order, ↓ for lower-is-better, the ones that don't fit named and shown in the detail), the best final number bold, a running row's chip in violet and no bold, "—" for a missing number; a row pressed opens its detail right under it (plain words, dates, note, every number, its file, Open results.json, Add a To-do for a run still going). The manuscript: each section's chip (Written, Draft, Not started, Out of date), its words, Add a To-do for unfinished ones, and a press opens its .tex at its heading. Figures: the picture itself where there are pixels, read small on Compass's thread with `rendered::thumbnail` (so a PDF figure too), framed only while wholly in view; on cells its path and Open; its caption under it. To-dos made here name what they're about and aren't kept in step afterwards. On All projects a project's counts now run to its first side path, not the names' column. Presses on Compass surfaces go to what was drawn last, so a button in a row is its own.
- Tests: `only_a_research_project_has_a_research_view` (`compass-research-view`, with the page scrolling in a short window), `the_results_table_bolds_the_best_and_a_row_shows_its_detail` (`compass-research-table`), `the_manuscript_shows_each_sections_state_and_opens_it_at_its_line` (`compass-research-manuscript`), `a_figure_shows_its_caption_and_opens_its_picture` (`compass-research-figures`), `all_projects_gives_a_projects_counts_their_room` (`compass-all-counts-room`).
- Tour: `207-compass-research-table`, `208-compass-research-paper` (a running row's detail, scrolled), `209-compass-research-figure` (a shorter window, scrolled to the figure), `210-compass-research-narrow`; the lumen fixture has two published rows, three runs (one at 40%), a five-section paper in every state with an agent's paper note on Method, and a PNG figure. The ui-expert reviewed them against board 6; fixed: the figure's frame running over the bar when cut by the pane's foot, the detail far from its row, uneven metric columns, section titles no heavier than the table's group labels, an empty gap between the groups (now a line), the running chip the same blue as Written and the picked row, Add a To-do at the far edge, the footnote's line length, the button's words. Left: the table's header doesn't stay at the top while it scrolls; rows that open something have no "›"; no "Open" for the paper as a whole; light theme not pictured.
- Later: the model's architecture drawn from its config (board 6's Figure 1), and a figure "dropped in" by the person.

## 2026-12-02 · Release 0.24.0

- Compass, merged onto 0.23.1 and released: tracking, All projects, the bar's item, a project's Map, Decisions and Plan then and now, and a research project's Research tab (results table, manuscript sections, figures). Built in slices on the user's GO the same day.
- Unverified: a PDF figure (only PNG seen); the light theme and hover states in a real terminal; Compass inside Claude Code's pane (the bar item is hidden there, as the bell is).
- Later: the table header pinned while it scrolls, "›" on pressable rows, an Open for the whole paper, an Edit for a note, board 6's architecture figure drawn from a model's config.

## 2026-12-02 · The bell's colour says whether anything needs you

- From real use: the bell at the foot was red whenever anything waited, a finished turn too. Now it's the yellow of what changed (`git_modified`, VS Code's modified yellow; amber in the light theme) while all that waits is news, and the attention colour as soon as anything needs the person: an agent asking, a plan to review, an answer to their comment, a failed test run, or a mix with any of these. `inbox::Kind::needs_you` is the rule and `inbox::bell_colour` the colour; on cells the bell's mark takes it as its count does.
- Chosen: an agent's answer to a comment needs the person (someone answered them). A workspace's tile in the bar now uses the same rule (any inbox item but a finished turn marks it as needing you; it used to name only failed runs and answers besides the agents' own marks). Compass's bar item counts only notes that wait for the person's yes, so it stays in the attention colour; the Agents icon's dot counts only agents asking, so it agrees too.
- Test: `the_bell_is_yellow_for_news_and_red_when_something_needs_you` (ledger `bell-news-yellow`), in both themes, reading the painted bell and the count's cell.
- Tour: `143-bell-news`, `143-bell-news-light` (two finished turns, yellow), `144-bell-needs-you`, `144-bell-needs-you-light` (an agent asking beside a finished turn, red).
- Unverified: in the light theme the attention colour is Latte's peach, so "red" there is a burnt orange beside the amber; they read apart in the pictures but less than in the dark theme. The Comments icon's dot still lights for any open comment, which is a count of comments, not of what needs the person.

## 2026-12-03 · Long words and links break inside a card

- From real use: `wrap` and `wrap_spans` in `threads.rs` broke only at spaces, so a long address, path or word ran past a comment card's edge. Both now take their breaks from one rule, `row_breaks`: at spaces as before, and a word wider than the row starts a row of its own and breaks inside, after the last `/`, `?` or `&` that fills at least half the row, else the last `=`, `-`, `_` or `.` that does (never inside a run of them, nor right after `://`), else between letters. `wrap`'s rows are `wrap_spans`' without the spaces at their ends, so the comment box's caret and the card agree.
- A link broken over rows is still one link. Card rows (`Line::Text`, `Reply`, `Proposed`) carry their links, found in the words whole (`Worded`): each piece is in the accent and underlined, a press on any of them opens the whole address, and the count that finds which link was pressed counts a broken one once. Before, a press on a link's first piece would have opened it, its rest plain words.
- Other places that show comment and answer words: they all wrap with `threads::wrap` or `wrap_spans` (agents' answers and the Ask card in `app/side.rs`, the to-do dialog's description in `todos.rs` and `app/todos_form.rs`, Validate's and Polish's boxes, the outline's notes, the glance), so they break the same way. The inbox's rows are one line each, cut short at the row's end, and stay so. An agent's page on cells had its own `wrap`, which cut a long word to the line and lost its end; it now goes on in the next line.
- Changed test: `a_long_word_stays_whole` said the opposite of what was asked for; it's replaced by `a_word_wider_than_a_row_breaks_where_an_address_reads_best`. It wasn't in the ledger.
- Tests: `wrap_and_wrap_spans_break_at_the_same_places` (ledger `long-words-break`, both measures, long words, double spaces, new lines, indents), `a_long_link_in_a_comment_breaks_inside_the_card_and_opens_whole` (`long-link-opens-whole`, an App test reading the grid and pressing the link's last row), `a_word_wider_than_a_row_breaks_where_an_address_reads_best`, `a_long_address_goes_on_in_the_next_line`.
- Tour: `50-comment-long-link`, `50-comment-long-link-narrow`, `50-comment-long-link-light` (a comment with a long address and an answer with a long path and a long word), `50-comment-long-link-typed` (a long address being written).
- An answer's rows (and a rewrite's) are now measured at the size they're set at, `SMALL`: measured at the card's size they ended a tenth of the card short, which with long words breaking made breaks where the word would have fitted (the ui-expert's review).
- Not changed: `App::wrap` (`wrap_words` in `app.rs`) for cards' details such as the logout and stopped cards, which hold no comment words.

## 2026-12-03 · New Workspace can create a folder

- From real use: New Workspace's folder finder only opened folders that were there. A typed path (one with a `/`, or `~`) that names no folder now lists, after whatever still matches, "Create folder ~/dev/newproj and open it" and under it "Create it with a new git repository and open it", after a rule when folders still match above them; with nothing else matching, the first is picked and the field's end says "Enter creates and opens it". The finder's hint is "Folder or path to open or create · Tab goes into it". A bare name is still a search; Enter on one that matches nothing says a path offers to create it.
- Where the path is: worked out as `Picker::resolve` reads it (`~`, absolute, `./` and `../` from the project, else beside it), with `.` and `..` taken away, but without asking that it exists. `folders::make` runs `create_dir_all` and, for the second row, `git init --quiet`; a repository that couldn't be started still opens the folder and says why.
- What can't be made is one row, its words and mark in the error colour, "Can't create ~/x: …", and Enter on it leaves the finder open: a file is there; a folder over it is a file (named as typed); a name with a control character or one of `<>:"|?*\`, over 255 bytes or ending in a space; more than three folders missing (`MOST_MADE`, a slip in the path more likely than a plan); or a folder over it this user can't write in (`access(W_OK|X_OK)` on Unix).
- Chosen: no git repository by default; the second row starts one. The offer rows are appended after the palette's matching (`Palette::offer_folders`) and taken away before the next (`drop_offers`), so typing on narrows what's listed as before.
- Tests: `the_folder_finder_creates_a_folder_a_typed_path_names` (ledger `new-workspace-creates-folder`, the real workspaces driven by keys: makes ~/fresh/app and opens it, makes ~/withrepo with a repository, and each refusal said and kept open), `a_path_to_no_folder_offers_to_make_it` (`folder-offer-paths`).
- Tour: `107-folder-create`, `107-folder-create-light`, `107-folder-cant`.
- The ui-expert reviewed the pictures; fixed from it: the rows ran straight on from the matching folders (a rule now), the second row's wording, the field's "creates it and opens it", the refusal's words in the list's colour. Left: a refusal that's the only row still has the picked row's fill, and the field's border doesn't turn red as VS Code's does; in the light theme typed words and the field's grey hint are near each other (the light theme's own foreground, every surface).
- Unverified: Windows (paths with `\`, and `writable` reads only the read-only flag there); a typed path long enough to meet the field's far end.
- Fixed a test that failed once 2 December 2026 was over: `since_says_what_changed_in_a_few_sentences` (Compass) asked what changed a day after a fixed date, but its note is written with the clock's time; it now asks a day after whichever is later.

## 2026-12-03 · A dot on the bell while something needs you

- From the ui-expert's review of `143-bell-news-light` and `144-bell-needs-you-light`: in the light theme the bell's amber (news) and peach (needs you) are near in lightness (L* 42 and 45) and 22° apart in hue, so at the bell's size, one at a time, they read alike, and for deuteranopes not at all. What needs the person now also puts a dot at the bell's top right, cut out of it by a ring of the bar's colour, as VS Code's bell-dot; news has none. `BELL_DOT` in `app.rs`. The test `the_bell_is_yellow_for_news_and_red_when_something_needs_you` checks the dot comes and goes with the red.
- Changed test: `the_bar_and_the_picker_have_the_marks_tabs_have` refused any attention-coloured panel on the bar, meant for a small dot before "An agent needs you"; it now looks left of the bell, whose dot is its own.
- Left from that review: making the light theme's attention colour Latte red rather than peach (it changes every needs-you in the app), the bell's wider gaps either side (kept for its open chip), links underlined at rest rather than on hover, and the light card's darker rules.

## 2026-12-02 · Merged and coloured table cells, LaTeX and Markdown

- Asked for "Tables merges cells option + background color changes", in LaTeX and Markdown. A selection from one table cell into another takes the cells between its corners, as a sheet's does, and is drawn that way on both tiers. The table menu has Merge Cells (greyed for one cell), Split Cell (greyed unless a merged cell is taken) and a Cell Colour submenu: Yellow, Orange, Red, Green, Blue, Violet, Grey and No Colour. Shift+F10 (and Edit: Show Context Menu) opens the menu at the caret, so it all works from the keys.
- One model, `cellix_doc::cells`: a `tabular`/`tabular*`/`tabularx` or an HTML table written a row to a line reads into a grid of cells with rows, columns, colour and alignment; merge grows to take whole any merged cell it cuts. LaTeX writes `\multicolumn{n}{spec}{…}` (centred, keeping the column rules at its edges) and `\multirow{n}{*}{…}` with an empty cell kept in each row it runs into, `\multicolumn{w}{spec}{}` there for a block; rows it didn't change are written back byte for byte. A colour is `\cellcolor{yellow!30}` and friends, `\rowcolor` when whole rows are taken; a coloured cell merged down goes in its last row as `\multirow{-n}`, since colortbl paints later rows over words written in the first. The packages go in the preamble: xcolor with `table` right after `\documentclass` (before TikZ can load it without), `table` added to an xcolor already there, `\PassOptionsToPackage` when xcolor is loaded with others; multirow after the last package. In a file the paper `\input`s, the main file found by `latex::root_of` gets them (its open buffer, or the file on disk) and the bar says so; with none found, it says what's needed.
- Markdown: the first merge or colour asks ("Make this an HTML table?", saying Cellix will write it as HTML and GitHub shows the merged cells but not the colours; Write as HTML or Cancel), then writes that table as `<table>` with `<th>` for its header, `align`, `colspan`, `rowspan` and `style="background:#…"`; its words go through pulldown-cmark, so `**B**` is `<strong>B</strong>`. Decided: the page draws HTML tables written a row to a line (Cellix's own and hand-written ones in that shape, with `<b>`, `<em>`, `<code>`, `<a>`, `<del>`, `<mark>` and entities read), and Insert Row/Column, Align and Delete edit them through the same grid; other HTML tables still show as written.
- The page: a merged cell's words are laid across its columns with no line inside it, no line under a row a cell runs down through, and a coloured cell stands on its tint from line to line (pixel tiers as a panel, cells as each cell's ground). The tints are xcolor's colours mixed with white, and the HTML writes the same hex, so a light page, the PDF and a browser agree; dark, the sheet is washed with the colour (`Theme::cell_shade`). Each edit, packages in the same file included, is one undo; the conversion and the merge are one.
- Tests: `a_papers_table_merges_cells_across_and_down_and_splits_them` (`tex-merge-cells`), `a_papers_cells_and_rows_take_colours_drawn_on_the_page` (`tex-cell-colour`), `a_table_in_a_file_the_paper_takes_in_loads_its_packages_in_the_main_file` (`tex-cells-main-preamble`), `a_markdown_table_asks_then_becomes_an_html_table_with_its_cells_merged` (`md-cells-html`), `a_markdown_tables_cells_take_colours_as_an_html_table` (`md-cell-colour`), `rows_columns_and_alignment_still_edit_an_html_table` (`html-table-edits`), `cells_are_selected_merged_and_coloured_by_keyboard` (`cells-by-keyboard`), all App tests on the cell tier; the model's own in `cellix-doc` (`cells::tests`).
- Tour: `221-table-merged-tex`, `222-table-merged-tex-dark`, `223-table-merged-md`, `224-table-merged-md-dark`, `225-table-cell-menu`, `226-table-html-ask`, on two new fixtures (`docs/tables.tex`, `docs/tables.md`).
- Unverified / left: a `\multirow` cell's words stand in its first row on the page (its last when coloured), where the PDF centres them; Insert/Delete Row and Column in a LaTeX table with `\multicolumn` still count source cells (the old line edit), so they can land a column off there; a row of a `tabular` that runs over several lines isn't read as one; undo of packages written to another file isn't part of the table's undo.
- Fixed on the way, a test that was wrong: `since_says_what_changed_in_a_few_sentences` (Compass) asked what changed a day after its stand-in day, 2 December, but its note is stamped with the clock, so from 3 December it failed on every machine. It now asks a day past whichever is later.

## 2026-12-02 · Compass catches a project up on its history

- From the user: "For an already started project can we generate compass reports with an agent in the beginning or with a button". A project tracked mid-life has months of history whose reasons nobody recorded, so its Decisions and Map were thin.
- Notes take a day and a source: `cellix compass note --at <yyyy-mm-dd|commit> --from <commit|file[:line]>`. A date stands at its noon, a commit at its time with its short hash as the source; neither, or a day to come, is refused. The read model places them at that day on the Map and in Decisions; the evidence shows "Found in". An agent with `CELLIX_COMPASS_CATCH_UP` set marks each note as that catch-up's.
- The catch-up: the person's Default agent started in the side pane as `cellix agent run` starts one with its task (the person the caller, named `catch-up`), told the skill's new "Catching up" (`cellix compass --skill` carries it; `compass::catch_up_prompt` takes it from its first step, and after a finished one adds its date and `git log --since`). Its start, end (finished, failed, stopped) and the person's "not now" are lines in the project's log; finished is its hooks saying its turn is over after its work went in.
- The sidebar, this workspace only: an offer card where the project is worth one (30 commits, or a decision or plan file) and none ran (Start, Not now); a running card with how many notes so far and Go to <agent>; one that didn't finish says why, with Try again; "Catch up with an agent", then "Catch up since 2 Dec", under This project, beside a project's name on its page, and in the palette. A catch-up's notes waiting are one need ("15 notes from the catch-up wait for you", counted once in the bar), a card with Review them, which opens Decisions with only them, oldest first, Yes and No on each row, Record all and Dismiss all asking once. An answered note leaves at once.
- Tests: `a_catch_ups_notes_go_at_their_day_and_wait_together` (`compass-catch-up-model`), `compass_note_takes_a_day_and_where_it_was_found` (`compass-note-dated`), `the_catch_up_prompt_is_the_skills_catching_up` (`compass-catch-up-prompt`), `an_old_project_is_offered_a_catch_up_and_not_now_keeps_it_away` (`compass-catch-up-offer`), `a_catch_up_runs_an_agent_with_the_prompt_and_counts_its_notes` (`compass-catch-up-run`), `a_catch_up_that_stops_says_so_and_offers_try_again` (`compass-catch-up-stopped`), `the_catch_ups_notes_are_reviewed_one_by_one_or_all_at_once` (`compass-catch-up-review`), `pty_a_catch_up_agent_notes_with_dates_and_sources` (`compass-catch-up-pty`: the real binary, a stand-in Claude Code on PATH reporting through the real hooks and noting with the real CLI).
- Tour: `211-compass-catch-up-offer`, `212-compass-catch-up-running`, `213-compass-catch-up-review`, `214-compass-catch-up-record-all`; 201 and 203 show the offer and the page's button too.
- The ui-expert reviewed them; fixed: the offer stood above what needs the person (now under it, and the row under This project hides while a card says the same), the review list's twelve grey buttons (now buttons on the row picked or under the pointer, quiet Yes and No on the rest, the picked row's Yes the main one), "Dropped: dropped …" saying the kind twice (the row has its sentence and "Dropped · 18 Oct"), the red warning repeated on every catch-up note (one quiet line), the review card saying "from the catch-up" twice and its date wrapping alone, "Open its tab" with the tab in view ("Go to Claude Code"), a bold lead cut with an ellipsis where it fit (measured bold now), Show every decision short of the list's edge, and every Compass card's foot tighter than its head. Left: Yes and No differ by a cell in width; no spinner on the running card; "Catch up since" stays offered while the last one's notes wait; the status bar's "You started catch-up (Claude Code)" is the team's own line; the welcome page's "Click a file on the left" with Compass in the sidebar.
- A test fixed: `since_says_what_changed_in_a_few_sentences` wrote its note at the clock's now, which passed its "a day after 2 December" once the date changed; the note now has a day of its own (`--at`'s field).
- Unverified: a real agent given the prompt (only stand-ins ran it); how many notes a real agent leaves on a large history, and how long it takes; a catch-up running when Cellix quits shows as not finished in the next session (its tab may live on in its host); a runner from the `agents` setting as the Default agent starts its like agent's command, as `cellix agent run` does.

## 2026-12-02 · Above the workspaces

- From the user: app-wide views opened inside a workspace (the inbox in its side pane, All projects as a tab in whichever workspace was in front), which was confusing. Built as approved in Claude Design, boards 8 to 10: one layer over the window's work area, above every workspace, with the bar at the foot still under it (`above.rs`, kept by `Workspaces::layer`).
- Its tab row has Workspaces (a count), All projects (what needs you) and Notifications (how many wait), and "Back to <workspace> Esc". No left pane. While it's up, the workspace it came from is outlined in the bar and the others dimmed, and the workspace in front draws only its status bar (`App::draw_foot`). Tabs switch by a press, Tab and the arrows; the arrows down and the page keys scroll.
- Opened from the bar's right end: a new workspaces button (`Icon::Workspaces`, four squares) before Compass's item, which fits the room rules as Compass's did (`status_full_room` counts it, so the bar takes its own row a little sooner); Compass's item opens All projects; the bell Notifications. Pressing the open tab's item closes it. Palette: View: Show Workspaces, View: Show All Projects (was Compass: All projects), View: Show Notifications (was View: Show Inbox). A press on anything else at the foot, or any other command's key, puts the layer away first.
- Workspaces: a card per workspace open here, then per folder `hold::projects_with_activity` finds that isn't (read again every 5 s while up). Name, path · branch, Compass chip or "Not in Compass", the person's agents from `agent_rows` (three, then a count) with dots and what each does, what it last did, Open/Resume and Stop/Close. Stop is the tile's ×; a question puts the layer away. Close on a folder not open here forgets it was open (`forget_open`); one that still has stopped sessions stays listed, with Resume. A last card opens the New Workspace picker.
- All projects: Compass's view moved whole: "3 projects tracked · 1 workspace isn't", Manage, Since you last looked (names as wide as the longest, words to 88 columns), and a row per project (names 34 columns, was 28) with what's next after the lane, counts and where it stands under it; untracked workspaces at the foot with Track it. A press goes to the project's workspace (opening it if it isn't open here), with Compass in the sidebar and the Map in front. The sidebar's Compass view lost the All projects row under This project (the untracked view keeps its link, which now opens the layer). A project's page stays a tab in its workspace; "← All projects" opens the layer, Escape closes the page.
- Notifications: needs you (permission, plan, failed tests, replies) then finished, grouped by workspace; chips All / Needs you / Finished with counts, "Every workspace ▾" chooser, Clear finished; a row's action on hover (and an ×), which puts the layer away and does what the inbox row did, in its workspace.
- Removed from the side pane: `Front::Inbox`, its tab, count and width, `Dock::show_inbox`, the pane's inbox drawing and hit testing (`inbox::draw`, `inbox::hit`, `App::inbox_click`). `inbox.rs` keeps the model and the notifier. Tests that used the pane's inbox now use the Agents list or Comments as the other view, or `App::attend` directly; the workspaces test `the_inbox_lists_what_waits_everywhere_and_a_click_goes_there` is now `notifications_list_what_waits_everywhere_and_a_press_goes_there` (ledger `attention-inbox` points at it). The App test of Notification Settings beside Start an Agent in the empty inbox went; the layer's empty state test covers both buttons.
- Inside Claude Code's pane: no layer. The bar items are hidden there already, the three commands aren't offered, and run by a key they say it opens over Cellix's own window.
- Tests (ledger milestone 20): `the_layer_opens_from_the_bar_switches_tabs_and_goes_back_with_escape`, `notifications_list_what_waits_everywhere_and_a_press_goes_there`, `notifications_filter_by_kind_and_workspace_and_clear_finished`, `a_workspace_card_opens_its_workspace_and_stop_closes_it`, `an_untracked_workspace_is_tracked_from_all_projects`, `inside_claude_codes_pane_there_is_no_layer`, and the Compass tests rewritten for the layer.
- Tour: `140-notifications` (from the bell), `141-notifications-hover`, `142-notifications-filter` (replaces `142-inbox-find`: Find in the pane's inbox is gone with it), `143-workspaces` (from the squares), `144-workspaces-narrow`, `51-notifications-empty`, `108-program-asks-notifications`, `211-compass-all-narrow`; `202-compass-all` now shows the layer.
- The ui-expert reviewed the pictures against boards 8 to 10. Fixed: the Back button's cells showing past its round end as a square; the tab row's chips and button too tall for the row (now half a row, 8 px from both lines); uneven gaps between tabs (each now as wide as it holds); a notification's detail line as far from its title as from the next row, and a detail that only repeats the agent the title names; the hover band's strip under it; "what's next" on All projects all in red (now plain words after the red dot) and "And 1 more." wrapping alone ("+1 more"); "Since you last looked" running 200 characters wide (an 88-column reading width, names as wide as the longest); the subtitle counting workspaces while listing projects ("3 projects tracked · 1 workspace isn't"); unequal card widths and gutters; a blank row before each card's foot; the New Workspace card's words above its middle; Stop on a workspace whose sessions stopped (Close); the dashed "Not in Compass" line too faint; the picked filter chip and the open chooser looking alike; the chooser touching its chip; the empty state's sentence repeating the subtitle.
- Left from the review: the date axis's labels snap to cells (up to a day off) and "Today" is right-aligned where the others start at their day; the legend's gaps are uneven; a side path on All projects is a dotted dash with no join or name (the Map has them labelled); both are Compass's from before. Buttons whose cells are wider than their words get more padding (Notification Settings). In a narrow window the bar's New Workspace and Resume touch. The sidebar's Compass view has no way to All projects now but the bar's item, as asked.
- Unverified: the light theme and the cell tier of the layer weren't pictured; tracked workspaces' chips on cards (none of the tour's stand-ins is tracked); a folder open in another Cellix as a card; Stop answering a question (the layer goes so it can be asked); `hold::projects_with_activity` read every 5 s on a machine with many folders.
- A test fixed, not mine: `cellix-review`'s `since_says_what_changed_in_a_few_sentences` asked what changed a day after the fixture's today (2026-12-02), but its note is written with the clock's time, so from 3 December it failed on main too. It now asks a day after whichever is later.

## 2026-12-03 · Release 0.25.0

- The user's six items after 0.24.0, built in four branches and merged together: the bell's yellow for news and red when something needs you, New Workspace creating a folder, long words and links breaking inside cards (one commit each, plus the bell's dot); merged and coloured table cells in LaTeX and Markdown; Compass's catch-up by an agent; the layer above the workspaces (Workspaces, All projects, Notifications) with the side pane's inbox gone and the sidebar's All projects row removed.
- Merging: the palette's count takes every branch's commands (153); the layer's New Workspace test reads the folder finder's new hint; the catch-up's run test waits for each line its stand-in echoes, as reading the screen once lost a race on a loaded machine. Tour scenes renumbered so no two branches share a number: tables 221-227, bell 145-146, the narrow All projects 215 (entries above name the old numbers).
- Under load (15-40) the gate failed on unrelated timing tests (`pty_pixel_tier_uses_the_reported_cell_size_without_window_pixels`, `a_received_file_already_there_is_kept_both`); each passed alone and the next gate passed.
- Unverified: a real agent given the catch-up prompt on a long history; the layer and the table colours in the light theme and on the cell tier; Insert/Delete Row or Column in a LaTeX table that already has `\multicolumn` (can land a column off); the folder finder on Windows.
- Later: the ui-expert's open lists in each entry above (Cell Colour swatches, a spinner on the running catch-up, date labels on All projects snapping to cells, the bar's buttons touching at 100 columns).

## 2026-12-03 · Release 0.25.1

- The user found the layer's "Back to … Esc" button off the standards: its own chip 0.62 of a row tall, a column of air, words at 100 and "Esc" snapped to a whole column (18 px before "Back", 8 after "Esc"). It now takes the tab row's chip height, BUTTON_TEXT words and BUTTON_ROOM either side (23 and 25 px to the ink), and the cell text under it starts at its first column so it isn't cut ("Back to queue E").
- The ui-expert review of scenes 140-144, 202 and 215 then found the chip 7 px under the sheet's top edge (a line in the row's first pixels) and "Esc" at 4.2:1 on the chip. The chip now stands in the row's middle under that edge (9 px over, 8 under), and "Esc" takes the secondary words' grey (152,153,155).
- Unverified: the button in the light theme (no light scene shows the layer). Released on CI's run rather than the local no-agents and dev-tty passes, as nothing else changed.
- Later (ui-expert, optional): the chip ends 16 px inside the sheet's right edge where the tabs' underline starts 8 px inside the left; the page's own buttons (New Workspace, Manage, Clear finished) have different air from each other.

## 2026-12-03 · Copy File reaches the person's clipboard

- From the user, on 0.25.1: Copy File, then a paste on their own machine, worked once; the second time the paste gave a Codex response, not the file chosen.
- Cause: Copy File (and Cut File) only filled the Explorer's own clipboard (`file_clip`), for Paste Files in a folder here. It never touched the person's clipboard, so a paste outside Cellix gave whatever went there last: here an agent's response, copied from the pane (an agent's OSC 52, which the pane passes on, or a selection in it). The first paste most likely found something that matched already there; that wasn't seen.
- Now Copy File also sends the file the way every copy goes, OSC 52 through the terminal (`clipboard_text_of`): its text where it's UTF-8, without NUL, up to 1 MiB; else its path, and the bar says Save to Local sends the file itself. Cellix's own Ctrl+V gets the same.
- What a program in the side pane copies (OSC 52) now reaches the clipboard only within 10 s of the person's own key, paste or press in that session (`Session::copy_follows_a_press`). A program copying on its own no longer replaces it, nor does a host replaying, as a session is joined again, output in which an agent once copied. `what_a_program_in_the_pane_copies_reaches_the_clipboard` changed with it: its stand-in takes the mouse and copies when the test's press reaches it, as Claude Code does on a selection.
- Tests: `copy_file_puts_the_chosen_file_on_the_persons_clipboard` (copy a file, an agent copies its response, copy another: the clipboard has the second file; a picture gives its path) and `a_program_copying_on_its_own_leaves_the_persons_clipboard_alone` (App), `copy_file_reaches_the_terminals_clipboard` (PTY, the real binary writes the OSC 52). Both App tests failed before the fix.
- Unverified: the real local clipboard over SSH and in tmux (tmux needs `set-clipboard on`; a terminal's OSC 52 size limit may drop a file near 1 MiB); a real Codex's or Claude Code's copy still arriving within 10 s on a loaded machine; the replayed-copy case on rejoining wasn't driven by a test (it holds because a joined session starts with no press). No tour: only the bar's words changed.
- Later: a picture or PDF could go as itself through kitty's clipboard protocol (OSC 5522 write) where the terminal has it, instead of its path.

## 2026-12-03 · Right-clicking selected table cells keeps them

- From the user, on 0.25.1: merging table cells was impossible because the right click lost the selection. Cells taken by a drag or a Shift+click are held as whole-cell ranges, but a press in the space after a cell's words lands just past its last letter, which is the cell range's exclusive end. So a right click there counted as outside the selection, put the caret there, and the menu showed Merge Cells greyed out. A person right-clicks where the pointer stopped, usually in that space and most often on the pixel tier, where words are narrower than their cells. The tests had right-clicked on the first cell's first letter, which still worked. `Editor::holds` now counts a selected cell's end as part of the cell, so the press keeps the selection. A right click on a cell not taken still moves the caret, as before.
- Seen first on the 0.25.1 binary in the new tour scene `228-table-cell-menu-past-words`: after the drag the two cells weren't blue and Merge Cells was grey. With the fix both cells stay blue under the menu and Merge Cells can be pressed. 225 and 227 are unchanged.
- Tests: `a_right_click_anywhere_in_the_cells_taken_keeps_them_and_merges` (ledger `cells-kept-under-right-click`), which failed before the fix, covers LaTeX and Markdown with both a drag and a Shift+click: right clicks past each cell's words and on them keep the cells and Merge Cells, a right click on a cell outside the selection drops them, and the merge is written. `pty_cells_dragged_across_stay_selected_under_a_right_click_and_merge` (`cells-kept-under-right-click-pty`) drives the real binary with SGR mouse input: a press, motion with the button held, a release, then a right press and release in the space after "Beta"; it picks Merge Cells, confirms, saves, and reads the colspan from the file. `Menu::offers` (tests only) tells a greyed-out item from one that can be pressed: `shows` only found the words.
- Unverified: the PTY test against the 0.25.1 binary, so before the fix it was seen only in the App test and the tour picture. In the source view (Show Source) a selection is still plain text, so a right click past its end moves the caret, as in any text editor. A right click right of a table's last line on a selected row also counts as on the last cell.

## 2026-12-03 · Wide tables widen the page

- From the user: "The doc width can grow up to the available width and after that tables can get horizontal scroll." Text keeps its 88-column reading width; a table or block of code wider than that widens the page around itself, as far as the pane's margins, by as many columns either side of the text's middle (`Editor::outset`, `row_edges`), and only past that moves sideways. Centred rather than set from the text's left edge, so it stays on the column the page is read down and a page in the middle of its pane keeps even margins. Tables that fit 88 columns, narrow panes and sheets of data are as before.
- Layout: `Extras::wide` gives tables (Markdown, HTML, LaTeX `tabular`) the columns beside the text; a column is still no wider than the text, so a cell of prose wraps at the reading width (the ui-expert's review found a 191-character line in a cell without that). Code's sideways thumb room counts the same room.
- Everything that maps a row to the screen takes the row's own edges: drawing on both tiers, the cut ‹ › and thumbs, clicks (`position_at`), `cell_of` (comments, glance, selection), sideways scrolling and the caret's reveal, `row_inks`, the ◆ and change bar (beside the widened row's own left edge) and the code's label. The selection's and a suggestion's buttons may reach a widened block's end (`text_end_at`).
- Tests: `a_table_wider_than_the_text_widens_the_page_around_it` (`page-widens-for-a-wide-table`), `a_table_wider_than_the_pane_takes_all_of_it_and_moves_sideways` (`page-wide-table-then-sideways`). Changed on purpose: `a_page_keeps_to_a_reading_width_in_the_middle_of_a_wide_pane` asserted that a table wraps to the text's width and code is cut where the text ends; it now asserts the table's prose wraps at the reading width while the table stands out past the text, and the 150-column code shows whole with nothing to move.
- Tour: new `160-reading-width-wide-table`, `-light` and `-select`; `161-reading-width-across` taps by its new rows. The ui-expert reviewed 160-164 and 221-227: blocks centred to half a cell, the label and cut ends right, the table scenes unchanged. Left from the review, all from before this change: cut code runs to a cell of its box's right line where it has 21 px on the left; the sideways thumb is the grey of a table's lines and reads as a second line; the code's thumb is inset 10 px where the table's is flush; a block across the whole pane has 4 columns of margin on the left and 5 on the right (the scrollbar's); Comment/Ask over a table can stand 10 px into the paragraph above's descenders where its last line is short of them.
- Unverified: a ◆ or change bar beside a widened row in a picture (the App test covers where a place maps, not the mark); LaTeX `tabular` wider than the text in a picture; the cell tier in a real terminal.

## 2026-12-03 · The wheel under Find

- From the user on 0.25.1: "When search is open scroll stops." Find's bar is an overlay, and while any overlay was up `App::mouse` handed every mouse event to `overlay_mouse`, which for Find only acted on a press: the wheel was dropped. So with Find open nothing it looks through scrolled: a file, a Markdown or LaTeX page, Review, a list in the side pane (Comments, Problems, Agents, a log) or a terminal's tab. The project's Search in the sidebar wasn't affected (it isn't an overlay).
- Now the wheel (up, down and sideways) goes to whatever is under the pointer with the bar left up, as VS Code's editor scrolls under its find widget: Find is set aside for the event and put back. Over the bar itself the file scrolls, as in VS Code. The bar keeps its words, count and marks, and the keyboard: typing goes on into it.
- Tests (`app/find_wheel_tests.rs`, each failed before the fix but the last): `the_wheel_scrolls_a_file_under_find` (also over the bar, back to the top with the mark still there, typing into the bar), `the_wheel_scrolls_a_page_under_find`, `the_wheel_scrolls_review_under_find`, `the_wheel_scrolls_a_pane_list_under_find`, `the_wheel_scrolls_a_terminal_under_find`, `the_wheel_scrolls_search_results_while_typing_in_search`.
- Tour: `11-find-scrolled` (new: the code file scrolled under the open bar, in a short window so it overflows); 11-find, 11-replace and 108-terminal-find retaken.
- Unverified: a real trackpad in a real terminal; the Task page and a PDF under Find (same path, not tested). A terminal that prints while Find is open still brings the match Find is on back into view (`refresh_pane_find`), as before; a click in the file with Find open still does nothing but keep Find (VS Code moves the caret there), also as before.
- The ui-expert reviewed 11-find-scrolled, 11-find, 11-replace and 108-terminal-find: under the bar the text, its marks, the count and the minimap's view box are right. Later, from before this change: a code line cut at the minimap's edge reads as running into its view box once scrolled (6 px; give the minimap 8 px of air), the current line's band starting 2 px under the bar, and a cut word ending 3 px from the bar's left edge.

## 2026-12-03 · Catch-up that couldn't finish

- From the user, on 0.25.1: the Compass catch-up agent couldn't finish, and retry or restart didn't work. No catch-up had run on this machine (no `.cellix/compass.jsonl` anywhere, nothing tracked in `~/.config/cellix/settings.json`, Homebrew still on 0.23.0), so the causes are from the code; four, one commit each:
- Finishing: a catch-up ended on the hooks' word after the moment Cellix read its start's word that the work went in. Through the folder's broker (the normal case) that word comes over a socket on its own thread, so a short turn heard first left it Catching up for ever. The team now counts each member's turns as its hooks' words come (`Team::turns`, working then not), and a catch-up is over once the work went in and a turn has ended since it began, in either order (`a_catch_up_whose_turn_is_heard_before_its_start_answers_still_finishes`; the test holds the start's word back with `CatchUpRun::hold_start`).
- Try again through the broker: the window keeps closed tabs by name for ever when the broker runs the team, so a retry under the same name was ended at once, before the new agent joined, as stopped or "ended before it finished", its agent running on. The start now forgets a closed tab of its name (`a_catch_up_tried_again_through_the_broker_isnt_ended_by_the_last_ones_tab`, with a stand-in broker socket that takes the start and holds it).
- No way out: the running card had only Go to. It now has Stop catching up, which closes the agent's tab as its × does (asking where busy) and leaves the card with Try again; with no agent here yet it ends at once (`a_running_catch_up_stops_from_its_card_and_try_again_starts_afresh`). The ui-expert reviewed 212: air and alignment as the card above; asked for the clearer label (done). Left: short buttons get less side padding than long ones, and stacked buttons aren't one width; both are every card's buttons, not this one's.
- Restart: a catch-up lived only in the window that started it, so after Cellix quit with its agent still running in its host, the next window said it didn't finish and Try again started a second agent. The log's catch-up line keeps the agent's name (`title`; `CatchUp::member`), and a window takes on its project's last unfinished catch-up whose agent's tab is here and running; it ends on the agent's next word that it's done, its tab closing, or Stop. How a catch-up ended is laid over reads from before its end (`Compass::catch_up_ended`), as answered notes are (`a_catch_up_still_running_when_the_window_opens_again_is_followed_to_its_end`).
- Unverified: a real agent through a real broker (the App tests are the window's own team, the broker's order is played by holding the start's word; the PTY test still passes through the broker); a restart with the real session hosts (the test empties the window's run and team, as a new window has them); a catch-up taken on whose agent finished while Cellix was closed stays Catching up until Stop catching up or its next word; a retry where the broker has an agent of that name the window hasn't joined is refused as "already called" and says so.
- Next: if the user sees it again, the project's `.cellix/compass.jsonl` lines for the run (`catch_up`, `catch_up_end` and its `why`) say which end it reached.

## 2026-12-03 · Release 0.25.2

- Five fixes the user found in 0.25.1, each from its own worktree, merged in one commit with all five as parents (one verify instead of four): Copy File (af11286c, fast-forward), Merge Cells under a right click (b9e9e821), wide tables widen the page (a7bc6ad1, the user's pick "grow only for wide content"), the wheel under Find (7d562006), the catch-up's four causes (69559593, 66712288, d9b6e141, e0f3ff8d). Each entry above has its tests and unverified items.
- The machine ran at load 25-124 most of the day (a Linux VM and OrbStack); guarded jobs timed out at 1800 s and gates failed on unrelated timing tests (`an_idle_window_wakes_only_when_something_is_due`, the blinking caret's wakes, `an_agent_typed_at_a_shells_prompt_is_named_by_its_conversation`); each passed on rerun once the load fell.
- Unverified across them: a real catch-up through a real broker and a restart, Copy File over SSH and tmux, the wide page on the cell tier in a real terminal.
- Next: 0.25.3 with the task popup's scrolling and Ask answers rendered as Markdown (with the Ask composer's line spacing), both in progress.

## 2026-12-04 · A to-do's description scrolls as a page does

- From the user, on 0.25.1: "tasks popup description scrolls could be smoother". The popup is the to-do dialog (Claude Code's tasks show as to-dos), and its description box moved one row per wheel event at any pace, where a page takes the wheel's step (`wheel.rs`): a row an event in a trackpad's flood, gathering speed up to six while events keep coming 6 to 250 ms apart. So a swipe or a spun wheel that ran a page down crawled through the description.
- Measured first, in the headless terminal at 120x40 on the pixel tier with Cellix's own rows, against the installed 0.25.0 release: 30 wheel events 4 ms apart over the description drew 26 frames, rasterized 6 rows a frame and presented in 8.4 ms on average (25.7 at worst); over a Markdown page, 29 frames, 8.5 rows a frame, 5.5 ms (25.7 at worst). The cost per event is close to a page's, so the frame wasn't the difference. With Cellix's own rows nothing glides on a page either (`with_own_rows` turns the glide off), so neither moves by pixels; the step was what differed.
- Now the box takes the page's step from the same wheel (`App::wheel_step`, which reads the App's clock so a test can space events), but never more than it shows less a row (`DESCRIPTION_STEP`, 4), so a row of what was in view stays in it.
- Test: `a_descriptions_wheel_steps_as_a_pages_does` (`todo-description-wheel-step`): a Markdown page and a 200-line description, events 30 ms, 2 ms and 300 ms apart on a stopped clock, the rows each event moved the page against the rows it moved the box's first row on the grid, down and back.
- Tour: `164-todo-dialog`, `164-todo-dialog-long`, `164-todo-dialog-scrolled` (its four notches 90 ms apart now move five rows where they moved four: Step 6 to 10 in view; the dialog looks as it did).
- Unverified: a real trackpad in Ghostty, whose events' spacing decides whether they ramp; the cell tier (the same code, no pixels).

## 2026-12-04 · Markdown on cards, as a page shows it

- From the user, on 0.25.1: "Ask option on the doc sometimes generates markdown tables but since it cannot render them, it's hard to read them. Can we use the same Markdown viewer we use for normal markdowns there?" The Ask card showed an answer through `side::plain`, which only dropped `**`, backticks and `#` and turned `- ` into bullets, so a table stood as rows of `| a | b |` and `|---|---|`. A comment's card in the Comments pane showed its words and answers as they were written.
- Now `card_page` lays an answer out with the page's own layout (`rendered::layout_with`) at the card's width and the size the card sets it at (an answer on a comment's card at `SMALL`: laid out as many letters wide as that size takes and drawn that much smaller), and paints its rows on the card: tables in their columns, their cells wrapping to the card as on a page, with the page's own table drawing (`editor::draw_table_box`, lifted out of `draw_page_blocks` so both use it; `editor::tone_ink` the same for the words' colours); headings, lists and task boxes, bold and italic, inline code on its pill, code blocks on their ground, quotes' bars, rules, and links. On cells a table stands between box characters as a page's does.
- Where: the Ask card (`Row::Page`, its answer still scrolling past 14 rows; Copy and Make a Comment keep the Markdown as written; a press on a link opens it); a comment's words and each answer on its card in the Comments pane (`Worded::page`), with selection and copy (a selection is the words it came from, Markdown and all, as a page's copy is), a triple click taking a line of the source, and links counted as before so a press opens the one under it. Words with nothing a page would show otherwise (`card_page::is_markdown`) keep the card's own wrapping, so a plain comment reads exactly as it did. A short card in a narrow pane and the glance card beside the words show Markdown's plain words (`card_page::plain`), with no pipes or marks. Keep in Notes now keeps the answer's Markdown, which the Notes page shows as written.
- On a card a heading is the words' size in bold, with air over it and none under, and a table's head, its lines and code's ground are taken from the card's ground (`card_page::inked`): at the page's sizes the answer's heading outranked the question at the card's head, the table's head was a black bar on the dark card and gone on the light one, and its lines were 1.1 to 1 on a lit comment card (the ui-expert's review). A table or code ending the answer keeps a row over the buttons.
- Tests: `an_answer_in_markdown_shows_as_a_page_on_the_card`, `an_answer_in_markdown_made_a_comment_shows_as_a_page_on_its_card`, `a_tables_cells_wrap_to_the_cards_width` (App tests with a stand-in Claude Code answering in Markdown, asserting on the Grid: no `|---` or `| Mode` row, the head over its rows, each column's words starting at one column, `│` between them, bullets, no marks), `markdown_is_told_from_plain_words`, `a_links_words_find_its_address`, `a_table_is_laid_out_in_columns`.
- Tour: new `q6-ask-markdown`, `-light`, `-cells`, `-narrow` and `q7-ask-markdown-comment` (the answer made a comment). `q3-ask-answer` and `q4-ask-follow-up` are byte-identical to before. The ui-expert's review is above; left from it: a blank row between every block makes a long answer tall (half-row gaps would need sub-row placement), inline code's pill reaches into the space after it and is faint in the light theme (as on a page), a table's last row is 3 px short (as on a page), the light theme's page table colours themselves.
- The second report, "a line spacing problem when you write an Ask note there (too big line spacing)": not found. The field's wrapped lines are one row apart, as the card's answer and a page's paragraph are (`a_wrapped_question_is_spaced_as_the_cards_words_are` measures the painted lines in pixels; `q1-ask-field-long` beside `q4-ask-follow-up` measures 39 px between the field's lines and 39.5 between the answer's). The person's settings have Row Height "airy" (1.4 of the terminal's line), which spaces every line of text that far, a field's included. Nothing was changed for it; what they saw is to be asked (a picture, and which box).
- Unverified: a table wider than the card even with its cells wrapped is cut at the card's edge, open-ended, with no sideways scroll (the page scrolls one sideways); the cells picture came out blank from the harness (its text was read); a real agent's answer; a heading at H1 or H2 on a card (only H3 pictured).

## 2026-12-04 · Release 0.25.3

- Two more reports from 0.25.1: the to-do dialog's description scrolling (3ce63618) and Markdown on Ask's answers and comment cards (c9b79fed), merged in one commit with both as parents.
- The user's "too big line spacing" in the Ask field wasn't reproduced: the field's lines are a row apart, as the card's and a page's are, and the user's settings have `"row_height": "airy"` (rows 1.4 times the terminal's line). Asked for a screenshot.
- Both agents' worktree isolation refused `cellix-gate.sh` (its path is in .git); they ran its steps by hand (guarded fmt, add, verify, commit), so the hook still checked the verified tree.
- Unverified: a real trackpad's event spacing on the description; real agents' Markdown answers; a table too wide for a card is cut there and can't scroll sideways.

## 2026-12-04 · The wheel over a rejoined Codex, looked for again

- From the user, on 0.25.3: "After resumes, I lost the codex scroll: it scrolls the window but not the codex inside messages." The symptom is the one 0.22.0 fixed (90560eef): a pane whose emulator holds the program on the main screen without its mouse turns the wheel into a scroll of Cellix's own history of that terminal, here full of Codex's replayed frames, and Codex never hears it.
- Not reproduced on today's code. Driven through the installed 0.25.3 binary in a PTY, with a terminal tab and a hang-up between two Cellix windows: a stand-in setting Codex's modes, the same after 6 MB (so the modes come only from the host's prelude), the same printing 400 KB/s through the rejoin, and the real Codex 0.172 and 0.174 behind a byte-logging relay, idle and after `!seq 1 60000` turns, also `codex resume`: every wheel notch over the rejoined pane reached Codex as SGR (`\x1b[<64;…M`), and Codex's own transcript moved under it. Codex 0.172 and 0.174 set the same modes (`?2004h`, `>7u`, `?1004h`, `?1049h`, `?1007l`, `?1000h ?1002h ?1003h ?1006h`), again after a Ctrl+Z (it leaves and re-enters all of them), and on `codex resume`.
- Likeliest cause: a host started before 0.22.0. A held program's host is the Cellix binary that started it, and it runs that code for as long as the program does, through every Keep Running quit and upgrade since. A host from before 0.22 sets again only focus reporting, so once Codex's start has left its 4 MB a joining window shows Codex on the main screen with the mouse its own: exactly what the user saw. Sessions started under 0.22 or later replay the modes. To check on the machine: `ps -eo pid,lstart,args | grep session-host` (hosts started before 0.22.0 was installed are the suspects); closing such a Codex tab and resuming its conversation (`codex resume <id>`, which Codex prints on leaving) starts it under a current host.
- Seen on the way, not changed: a window joining a host answers again every question the program asked its terminal that's still in what's kept (Codex's DECRQM, DA1, cursor position, colours), so those answers reach the live program as input. Codex ignores them (tested by sending them to a running Codex); a shell at its prompt would take them as typing.
- Test: `the_wheel_over_a_rejoined_full_screen_program_still_reaches_it` (ledger `held-wheel-after-rejoin-pty`): the real binary, a terminal tab running a stand-in that starts as Codex 0.174 does and prints 5 MB, a notch heard by the program, a hang-up, the next Cellix joining it, a notch heard again with the program's screen unmoved. It passes on today's code, so nothing in Cellix was changed. With the host's prelude taken out by hand, as a host from before 0.22 behaves, it fails with the user's picture: the pane shows the stand-in's output on the main screen and the program hears nothing. It guards the whole path that 0.22's host test covered only at the host's bytes.
- Unverified: the user's own machine and hosts (whether they were started before 0.22.0); Codex on Linux; a real conversation past 4 MB.

## 2026-12-04 · A rejoined program isn't answered its old questions

- Found while looking into the Codex wheel (the entry above), asked to be fixed: a Cellix joining a held program shows what the host kept, and the terminal emulator answered every question to the terminal in it again (device attributes, the cursor's place, OSC 10/11 colours, DECRQM, the Kitty keys' query, `CSI 16 t`, Kitty graphics). The answers went to the live program as input, long after it had stopped waiting: Codex read `\e[?1007;1$y\e[?6c\e[2;1R\e]10;rgb:…` on every rejoin (it ignores them), and a shell or any line read at a prompt had them typed in, shown as `prompt> ^[[?6c^[[3;1R^[]10;rgb:eeee/…`.
- The boundary needs no new frame: a host has always sent what it kept, then `AT_PROMPT`, then anything new, under one lock. `Held::listen` counts the output before the first `AT_PROMPT` (`Held::replayed`, counted before each chunk is passed on), and the session, counting what it takes in, takes in that past with its answers dropped (`take_in(…, past)`, `forget_answers`: the emulator's `PtyWrite`, colour and size answers; `answer_about_cells` and Kitty replies not written). Titles and everything the past changes stand. A question the program asks after the join, as on the join's resize or focus, is answered as before. A stopped session's log is taken in as the past too.
- Tests (each failed before the fix): `a_rejoined_program_is_answered_only_what_it_asks_after_the_join` (`rejoin-answers-only-live-questions`): a stand-in in a terminal tab asks DA1, DSR 6, OSC 10/11, DECRQM 1007 and the Kitty query at its start and records its input; after a hang-up and the next Cellix joining, none of those answers arrive, and a DSR 5 it asks then is answered `\e[0n`. `a_prompt_rejoined_is_not_typed_answers_to_old_questions` (`rejoin-types-nothing-at-a-prompt`): the same questions read and answered, then a cooked line read at `prompt>`; after the rejoin nothing is echoed at the prompt.
- Unverified: a real shell's prompt (zsh, bash) and a real Codex after the fix; a host from before `AT_PROMPT` existed (2 November) would have its whole stream taken for the past, and none are expected to run still.

## 2026-12-04 · A catch-up that failed at once, and one never given its work

- From the user, on 0.25.3: Compass's "Catch up with an agent" on a Linux VM said at once "The catch-up didn't finish — Claude Code ended before it finished.", and Try again said the same. The project's log had the run ending 86 ms after it began. On another machine over SSH, after the user restarted its broker, Claude Code's tab opened but was never given the work, while Codex was. That machine's Claude Code is a company build (`claude 2.1.336.1884 (ASBX Claude Code, channel head)`).
- The cause on the VM (confirmed there: `/proc/<broker>/exe` read `/home/ws/.cargo/bin/cellix (deleted)`): the folder's broker had run since 2 December, kept alive by the tabs it watches, and `cargo install` had replaced its program. On Linux `current_exe()` then names the deleted file, so every agent the broker was asked to start failed when it spawned its host: "could not start Claude Code: No such file or directory". macOS gives the path a program was started by, which still holds a program, so the Mac never saw it. Side-pane tabs still started, since the window starts those itself.
- The card hid the cause: a failed start, with no tab yet, was rewritten as "{agent} ended before it finished". Now only a tab that came and whose program ended says that. Otherwise the start's own reason shows in plain words (`start_failed`): "Cellix couldn't start Claude Code: No such file or directory.", "Cellix's broker for this folder didn't answer (…). This window starts another: try again in a moment.", "Claude Code ended as it started.", and so on.
- Fixes:
  - Hosts and brokers are started with `hold::own_program()`: the running file while it's there, else the file now at that path (`cargo install` over it), else `cellix` on PATH (Homebrew removing the old Cellar). Used by the broker's launches, `broker::launch`, the window's hosts and the PATH given to agents.
  - A window attaching to a broker whose program is gone (Linux, `SO_PEERCRED` and `/proc/<pid>/exe`) ends it and starts one from the installed program. That broker can come from any older Cellix. The sessions it watched run on in their hosts, and the new broker watches them.
  - A window whose broker went (the user's `pkill` left the window deaf: nothing reached it, and each start found no one on the socket) sees its link close. At its next look (3 s) it attaches again and starts a broker where none answers (`Server::broker_gone`, `Server::attach_again`, `follow_agents`). Before, it said "Another Cellix opened this folder".
  - A start refused because the broker already has an agent called `catch-up` (one this window doesn't show) is asked again under `catch-up-2` and up. The log's `catch_up` line is written again with the same id and the new name, and the parser takes it as a rename (`rename_catch_up`).
  - An agent that never says it's ready was never given the work: the start waited 60 s for its hooks, answered `task_sent: false`, and the card said it didn't finish. Now, after 5 s, the card is headed "Starting catch-up" and says "Claude Code is starting. It gets its instructions once it's ready.", then "If it asks you something first, answer it in its tab." It keeps the running card's height, so the sidebar doesn't jump. Once the start gives up, it says "Claude Code isn't ready for its instructions after a minute." with **Send instructions now**, which isn't the first button while the agent asks something. The ui-expert's review of the first wording ("Waiting for Claude Code to say it's ready, to give it the work.") led to these words. The work is typed in (`Call::Send`, refused while the agent asks the person) once a hook says it's idle, or once its screen has held still for 2 s showing Claude Code's empty-prompt hint "? for shortcuts". A trust question doesn't show that hint, so nothing typed answers it.
  - The likely reason Claude Code's hooks weren't heard there: a company `claude` that is a script running the real agent as its child, without `exec`. The hooks name the child's pid, which didn't match the program Cellix started, so `heard_from` dropped every word. A word from the program's direct child is now its own word (`hold::parent_of`). One run by the agent through a shell is still another agent's.
- Tests: `own_program_is_found_again_after_an_upgrade`, `a_folders_broker_starts_agents_after_an_upgrade_took_its_program` (the real binary: a broker started from a copy in a fake Cellar, the Cellar removed, then asked to run as the catch-up asks), `a_window_attaches_again_once_its_broker_is_ended` (the real broker killed, the link sees it, attaches again, a run is answered), `a_window_replaces_a_broker_whose_program_an_upgrade_took` (Linux only, so CI; not run here), `a_catch_up_whose_start_fails_says_why_and_not_that_it_ended` and `a_catch_up_whose_name_the_broker_has_starts_under_another` (both with a stand-in broker socket; both failed before the fix: the first showed "ended before it finished", the second ended at once), `a_catch_up_whose_agent_never_says_its_ready_is_given_the_work_at_its_prompt` (a stand-in giving the company version string, asking trust first, never sending hooks), `an_agent_run_by_a_wrapper_is_heard_through_its_hooks` (a wrapper without `exec`, the hook's pid the child's).
- Tour: new `212-compass-catch-up-waiting` (the stand-in never says it's ready).
- Unverified: the Linux-only replacement test, until CI runs it; whether the company Claude Code is such a wrapper, or has hooks turned off by managed settings (either way the prompt fallback gives it the work); a real Claude Code's empty-prompt hint in versions to come; the catch-up still runs the built-in agent's command, not a Default custom agent such as `claude-ds` (a separate change).
- For the user now: on any Linux machine with an older broker, quit Cellix windows on the folder and run `pkill -f 'cellix workspace-broker'`, or install this version and open a window, which replaces the broker.

## 2026-12-04 · A Compass detail opened near the foot stays on the sheet and comes into view

- From the user, on 0.25.3, with a picture of maven's Decisions after a catch-up left 21 notes: the last row pressed opened its detail under the whole list, which ran past the sheet's foot and was painted over the bar ("Ctrl+G review Ctrl+Q quit" beside it). Two causes: the pen kept each word to the sheet's rows (`Pen::y`) but the detail's panel (and `boxed`'s, the results row's) was painted at its full height wherever it reached; and on a page too narrow for the detail beside the list it went under the whole list, with nothing scrolling to it. Beside the list, on a wide page, it stood level with the list's top, so a row pressed far down showed its detail out of sight above.
- Now: whatever the page, All projects and the sidebar's view paint is kept to their sheet's rows (`keep_in`, `Grid::keep_to_rows`, as the review's cards are). On a narrow page a row in Decisions (and in the catch-up's review) opens its detail in place under it (`detail_under`); beside the list, the detail stays a row under the view's top while the list is scrolled past its top, never past the list's foot (`beside_row`). A press that opens something (an event, More detail, a results row, a Recent row in the sidebar, the next note after an answer) scrolls the page as little as shows it (`compass_view::opened` and `reveal`, VS Code's reveal; one taller than the view shows its top). With events to pick and none picked, the detail no longer says "Nothing recorded yet."
- Tests: `a_decision_opened_near_the_foot_is_scrolled_into_view_and_kept_on_the_sheet` (100x30: 21 notes, the wheel to the last row, pressed: no popup panel on the rows past the sheet, the row and its detail on the sheet; then the map's mark and its evidence) and `a_decisions_detail_beside_the_list_stays_beside_the_rows_in_view` (190x30, 40 notes: the detail beside the last row pressed). Both failed before: the first with the card's panel on the bar's row and the page's header saying "Nothing recorded yet." as in the report, the second with the detail scrolled out of sight.
- Tour: new `216-compass-decisions-many`, `217-compass-decisions-many-wide`, `218-compass-map-short`, `219-compass-side-notes-only`, `220-compass-all-short` (maven, no commits, 21 notes from a catch-up).

## 2026-12-04 · Where a project of notes alone stands says what waits

- The same report: maven's header (and the sidebar's, in an earlier picture) said "Nothing recorded yet." over 21 decisions and changes. Where it stands was read only from a recent release, the progress file or the last commit, and maven has none of them (no commits), so it fell through to "Nothing recorded yet." whatever its notes said.
- Now, with none of those, it's said from what's recorded, the takeaway first (`stands_on_notes`): "21 decisions and changes from the catch-up wait for your yes." ("1 decision or change … waits", "notes" when some aren't decisions or changes, "from the catch-up" only when they all are), else the latest decision or change ("Decided: members will sign in through …"), and "Nothing recorded yet." only with nothing at all. `Project::stands_read` says which it was, and `recount_catch_ups` says it again when answers are laid over a read, so a Yes shows at once. A project with a release, progress or a commit reads as before. The page's header, the sidebar, All projects and `cellix compass` all show the same field.
- Tests: `where_it_stands_without_history_says_what_waits_then_the_latest_change` (the model: two notes, then one, then the latest, and again over answers laid on a read) and `where_a_project_of_notes_alone_stands_says_what_waits_for_you` (App, 170x40: the page and the sidebar say it; Record all, then the latest decision). The App test failed before with "Nothing recorded yet." on the page.
- From the ui-expert's review of 201-220 (both fixes): the map's detail on a page too narrow for its legend stood under the legend's empty rows, 3.4 rows under the lanes, which pushed it past a short window's foot (218); it now stands right under the lanes when there's no legend (`legend` says whether it drew). 217 now runs at 170x24 so its list scrolls and the detail is seen staying beside the rows in view. Left from the review, none from these changes: no scrollbar or sign of being scrolled on any Compass surface (220 shows three of four projects with nothing saying more are below); the detail card's blank row between every line (12 rows for six lines, where the results row's card has none); an opened card is 7 px in from its row's band and 25 px under it; Decisions' rows repeat "Decided:" and "Claude Code" where the catch-up's review has the kind in a column; the count said as "decisions and changes" on the page and "notes" on the catch-up's card and in All projects ("Needs you: 21 notes from the catch-up wait for you", no full stop); the map's marks drift up to two cells from their dates; "Press a mark to read it." stays while one is open; an empty Releases lane draws a line where Side paths says "None open."
- Unverified: a real catch-up's notes on a project with commits still show the last commit's subject there, as before (the user's maven had none); the wording is the brief's direction, which the ui-expert would rather name the latest decision and leave the count to the line under it.
- Next: the scrollbar for Compass's surfaces, and one card rule (rows, gaps, edges) for its details, if the user wants them.

## 2026-12-04 · Release 0.25.4

- Merged three branches in one commit with each as a parent: rejoin answers and the Codex wheel test (912ee671), the catch-up start (fc65d994), and the Compass detail and summary line (39db789e). The tour now counts 427 scenes (TOUR_LIST=1).
- The Codex wheel after a resume wasn't reproduced; the end-to-end test now covers it. Most likely old session hosts from before an upgrade.
- The instant catch-up failure was confirmed on the user's Linux VM: the broker's /proc/<pid>/exe read "(deleted)" after `cargo install`.
- Unverified: the corporate machine's Claude Code (a Bedrock-backed build) never received the catch-up. The cause is likely a wrapper or disabled hooks; the user can't send output from that machine. Both fallbacks (typing once idle, Send instructions now) should cover it. Also unverified: a project with commits and a waiting catch-up still shows the last commit's subject on its summary line.

## 2026-12-04 · The catch-up's work goes in with the start itself

- From the user on 0.25.4: "Claude code still not getting the catch-up request, it opens empty but codex works well." On the corporate machine Claude Code's hooks don't reach Cellix, and the card never offered Send instructions now, so the 0.25.4 fallbacks never even armed. The Astra review (the open Codex tab, model astra) diagnosed it and pointed the way: the work should go in as the program's own argument, letting Claude own its startup, trust question and submission; the card's states had holes that lost a start's answer silently.
- Now the catch-up starts Claude Code with its work as the last argument (`claude "<the prompt>"`, through its wrapper too): delivered with the launch itself, nothing typed in and no readiness to wait on, so a Claude Code with no hooks gets it exactly as one with them does. Codex keeps the typed path, which works for it.
- The card no longer claims the agent is reading before its start's answer has even come: until then it says it's starting. An answer that never arrives (a broker gone away, or a hung request) offers Send instructions now after the longest a start may take; where the work went in with the start itself it's never sent again on a guess, since the start may have happened and the agent may have it already — the whole of it twice is worse than asking. A catch-up taken on by a new window after a restart offers the button the same way instead of pretending the work was sent.
- Both starts were taught it: the window's own (`start_member`) and the folder's broker's (`broker::launch`), which the PTY test drives.
- Tests: the main run test now proves the work reaches the stand-in as its argument with nothing typed; `a_card_says_starting_until_the_start_answers` (ledger `compass-catch-up-card-starting`); `a_catch_up_whose_start_never_answers_offers_the_button_and_never_sends_on_a_guess` (`compass-catch-up-start-unanswered`), on the stopped clock; the PTY test's stand-in takes its work from its argument and notes through the real CLI. `a_catch_up_whose_agent_never_says_its_ready_is_given_the_work_at_its_prompt` still proves the fallback for a start that says the work didn't go in (an older broker).
- Tour: `212-compass-catch-up-waiting` is gone, its state unreachable in the normal flow now; `212-compass-catch-up-running` stays.
- Unverified: a real catch-up with the corporate machine's Claude Code (the fix is delivery by launch, which its wrapper or build can't break unless it drops arguments); a real catch-up through a real broker on a machine with two windows of different sizes (the broker's start is the Codex pane-size work's next); an agent's own `cellix agent run claude <task>` still types the task in, unchanged.
- Next: the Codex pane size and blink (#9), the plan and research files (#10), replies' buttons and Edit/Delete (#11), Codex's replies not reaching the Comments pane (#12).

## 2026-12-04 · Codex at the pane's size, and a hover that never resizes it

- From the user on 0.25.4: "codex started from a above of the bottom and when I move mouse on it goes down but starts blinking after a while this behavior settles." Their screenshot (read by the ui-expert): a ~24-line Codex screen top-aligned in a ~35-line pane, nothing below the footer. The Astra review found the likely causes, and each is now fixed:
- A mouse report isn't the person's own input. It reaches the program as a new PASSIVE frame, which never sizes the PTY: a stray hover over a pane can't reflow a full-screen program to that window's size, as the host's typing path had done with every INPUT. Test: `a_mouse_report_reaches_the_program_without_sizing_it` (two windows of different sizes: the second's report is the program's at the first's size; its typing still sizes it).
- The mouse-reporting modes replace each other, as a terminal takes only the last asked for. `Modes::follow` no longer keeps click, drag and all-motion all on, which set all-motion reporting again on a joining viewer for a program that had asked for clicks alone. Tests: `the_modes_set_again_are_those_in_force_and_the_screen_first` (changed: only the last mode stays) and `a_mouse_mode_replaces_the_last_of_its_kind_alone`.
- A broker-started session joining the window is fitted to the pane at once (`join_member`), so a pane closed when the join happened can't leave a program at the window's fallback size until some input resizes it. The host already sizes the program on a join's resize: `a_windows_join_sizes_the_brokers_program_to_its_pane_at_once` proves it.
- Unverified: the corporate machine's exact sequence end to end (its broker's session joined with the dock closed); the primary screen's scrollback offset staying its own across an alternate-screen swap (the terminal backend carries the swap in its events; not separately tested).
- Next: the plan and research files (#10), replies' buttons and Edit/Delete (#11), Codex's replies not reaching the Comments pane (#12).

## 2026-12-04 · Catch-ups write the plan and a research project's runs and paper

- From the user on 0.25.4: "many of the projects don't have plan.md ROADMAP.MD etc, I think catch-up should also create that one as well as research tab should filled accordingly… These projects are all already started ones in the prev versions of Cellix." The Plan tab said there's no plan file to compare, and the Research tab was empty, for projects tracked before those were ever written.
- The catch-up's skill steps (the ones the prompt embeds, so the agent itself does it) now: 4. reuse a plan Compass reads (`docs/PLAN.md`, `PLAN.md`, `docs/ROADMAP.md`, `ROADMAP.md`, `docs/DESIGN.md`), copy one that lives elsewhere (`paper/PLAN.md`, `docs/PRODUCT-PLAN.md`) to `docs/PLAN.md` rather than write a competing one, and only where none exists write `docs/PLAN.md` from the history, one heading per part — the goal, the approaches chosen and dropped, and the plan now — every line tied to what the history shows; 5. in a research project, set up what the Research view reads — the manuscript under `paper/` (`main.tex` first), `runs/reference.json` rows only from the paper's published numbers with their sources, run rows only from actual results, and what's there stays. The Plan tab's empty state now says a catch-up writes the plan.
- The Astra review's corrections taken: nothing under `.cellix/research/` (the view reads the project's own root-relative `runs/`, `runs/reference.json` and `paper/`); reuse a substantive plan before writing one; the new steps are inside the numbered Catching up section, which `catch_up_prompt` embeds whole and the incremental prompt limits.
- Test: `the_catch_up_prompt_is_the_skills_catching_up` now proves the plan and research steps are in the prompt (`compass-catch-up-prompt`'s title says so).
- Unverified: a real catch-up writing a plan and setting up a research project (the gensr project's `paper/PLAN.md` is exactly the copy case); a manuscript outside the repo's conventions still needs the person to say where it is.
- Next: replies' buttons and Edit/Delete (#11), Codex's replies not reaching the Comments pane (#12).

## 2026-12-04 · Release 0.25.5

- Three fixes merged in one commit with each as a parent: the catch-up's work as the start's own argument (a2ee5340), the hover that never sizes a program and the mouse modes' replay (0bdcac19), and the catch-up writing plans and research setup (9c2dfdab). The user's word: "release automatically".
- Unverified: the corporate machine's catch-up with its Claude Code (delivery by launch now, which a wrapper can only break by dropping arguments); the Codex pane on the corporate machine end to end; a real catch-up writing a plan and setting up a research project.
- Still open: replies' buttons and Edit/Delete in the remote doc review (#11), Codex's replies not reaching the Comments pane (#12).

## 2026-12-04 · A run's history, for the Runs tab's charts

- From the user: "something similar to weights&biases as another tab to see the details/monitoring in Compass", built to the Codex review's plan. This slice is the data: `runs/<id>/history.jsonl`, one sample a line, `{"step": 40, "metrics": {"val/loss": 0.31}}`, a trainer appending as it goes. The step is the run's own counter, whatever the trainer counts.
- `read_history` reads every complete line (the half-written last is left for the next read), only the tail beyond 4 MB from a line's start, at most 20 000 lines; a line that can't be read costs only itself; one metric observed twice at a step keeps the later line's value; a metric absent from a step is a gap, never a zero; series are sorted by step and follow the file's order in the legend. A replaced or truncated file is read whole again, since the project's stamp now takes each run's `history.jsonl` too, beside its `results.json`, and a Compass read follows any change.
- Tests: `a_runs_history_is_read_as_series_with_later_lines_winning` (sparse metrics, the last line winning, a bad line's cost, the partial tail taken whole once written) and `a_long_history_is_read_from_its_tail_whole_lines` (the caps, whole lines, sorted steps, values their own).
- Next: the Runs tab itself (list, pick a metric, the chart, a second run pinned, cell-tier buckets with extrema), then the catch-up backfill and its gate, then the ArtCraft inspection of W&B's workspace.

## 2026-12-04 · The Runs tab: a run's history charted step by step

- From the user: "something similar to weights&biases as another tab to see the details/monitoring in Compass", reviewed by Codex (astra). This slice is the tab itself, research projects only: the rows (published first, then runs, each with its state) on the left or above, the picked run's metric chips, and a chart of the metric against the step, drawn with the Grid's own lines. The pointer snaps to the nearest sample and the readout says its exact step and value; Home, End and the arrows move the sample; a second run's Pin charts it on the same axes in its own colour, and the readout says its value at the same step. A published row or a run with no history says so, and the runs' names link from Table 1's order.
- Where a step is observed twice, the later line's value stands — the test pins the two runs and reads the merged value. `the_runs_view_charts_a_run_step_by_step_and_pins_a_second` drives the whole of it: the tab, the keys, the pin, the merged sample, and the no-history row.
- The page's hit map now lays out with the pointer (hover-only controls such as Pin had no spots before, so they couldn't be pressed).
- Unverified: the pixel tier's picture (the App test draws cells); the cell-tier buckets keeping short spikes (the chart draws each sample for now); a run's detail linked from Table 1's rows; the catch-up backfill for existing projects.

## 2026-12-04 · The Runs tab, to Codex's gate review

- Codex (astra) reviewed the Runs tab and held its gate on chart rendering and data
  correctness. This slice applies the review:
  - Histories are keyed by the run's folder, never by a row's place, and rows resolve
    with a checked offset, so a published row can't alias a run, however the table
    orders them.
  - Each read stamps its file whole: modified to the nanosecond, and its length. The
    poll re-reads on a change, so a chart follows a run as it trains, and the keys and
    the chart read that one snapshot, so they never disagree. Tab and Shift+Tab walk
    the pick through the runs, past the published rows.
  - `read_history` seeks only the 4 MB tail and keeps the latest 20 000 complete
    lines, where before it kept the first of the tail; a whole final line without a
    trailing newline is taken, and the last sample of a long log is the newest step.
  - The pixel tier drew each slope as a filled rect (a hairline bounds two corners);
    both tiers now bucket the samples per column, each column keeping its least and
    most: the cell tier fills █/▒ between them, the pixel tier draws a strip a column,
    eight strips a cell, so a steep slope stays a line. Short series keep a mark at
    each sample, so a single point is seen.
  - Metric chips wrap onto rows of their own, the row under them names the chart's
    lines in their colours, and the readout's row says the keys.
  - A published row and the picked row are never offered as a second run, and picking
    the pinned run swaps pick and pin, so a run never stands beside itself.
- Tests: the Runs test grew a one-sample bucket fill, the no-history row, a history
  that grows while its run is picked (no press), and the Tab walk; the history tests
  now prove the latest lines and a whole final line without a newline.
- Unverified: the pixel tier's picture (App tests draw cells); a narrow page and a
  scrolled one; a published row pressed; the tour's scenes and the ui-expert's review
  still to come.
- Next: the tour scenes for the Runs tab, then the ui-expert; then "View history"
  from Table 1's detail and the catch-up backfill; then the ArtCraft look at W&B's
  workspace.

## 2026-12-04 · The Runs tab, through the ui-expert's two reviews

- The ui-expert reviewed the Runs tab's tour scenes twice, once as built and once after
  fixes; this slice is the second round, and everything the expert found in the Runs
  surfaces:
  - The chart's lines join their samples through every column, on both tiers, and the
    picked and pinned series stand in the accent and the strings' green, full contrast,
    with marks at their samples; the samples are inset half a cell, and marks clip to the
    plot so the frame stays whole.
  - The picked row carries the blue wash the results table's does, its name in the
    accent; the hover is the fainter white; a mark gutter on every row keeps one name
    edge, the pinned row's ◆ in its line's colour.
  - The metric chips are real buttons (the chosen one filled), laid on the page's rows;
    the legend names the lines in their colours with the series' most said just over the
    plot's top edge, the least under its baseline, and both step labels under the plot by
    painted width; the gridlines sit at the page's hairline weight, the frame a step up,
    the list's divider at the page's weight.
  - The readout is body size with bold values and the pinned words in the line's colour,
    and says the pinned value once, since its step is the primary's. The cursor is quiet
    and only stands while the pointer is on the chart or the keys moved the sample, with
    the sample's mark drawn over it.
  - The states right-align by painted ink with a fixed action column, so a Pin appearing
    never moves a date; the running state is the violet chip, as the table has it; the
    list groups its rows under FROM THE PAPERS and YOUR RUNS.
  - A run's detail in the results table offers View history, which opens the Runs view
    with that run picked by its folder, however the rows are ordered.
  - Painted segments now lay their ink and their cells by separate measures (`Pen::say`):
    the ink keeps its painted spacing while the cells read whole, so no segment overlaps
    another and none leaves holes; the bold flag no longer paints as an underline.
- Tests: the Runs test pins and re-picks with the swap, walks by Tab, grows a history
  while picked, and charts a single sample's bucket; a published row pressed offers no
  chart and Tab reaches the runs; a narrow page lists the runs above the chart; the
  table's detail opens the run's history. The tour gained 221-compass-runs-chart,
  222-compass-runs-pinned and 223-compass-runs-narrow.
- Left from the expert's reviews, pre-existing and app-wide, not this tab's: one button
  air for every button (their widths are label character counts); the run detail's card
  spans the page where the note wraps at its reading column; YOUR RUNS is accent in the
  table and quiet here; the Research page scrolls its tabs away. Say which to take next.
- Unverified: the light theme; the cell tier's pictures (the App tests draw cells, but
  no tour scene shows them); the narrow research detail with its third button.

## 2026-12-04 · The Runs tab, held by Codex's gate and opened again

- Codex's second review held the gate on two correctness issues and named the rest;
  this slice applies them:
  - The pick and the pin are the runs' folders, and the read sample its step, never a
    row or a place in the series: a reference row added, a run alphabetically earlier,
    or a capped tail dropping an old sample no longer silently changes what's charted.
    The indices derive against the refreshed snapshot; Tab walks the folders; the keys
    hold a step, so an appended line never moves the sample the person was inspecting.
  - The cell tier's bucket rows quantize the same way at both ends (floor..ceil), so a
    bucket crossing one sub-row still lands; rows clip to the plot and to the page. A
    two-point ramp's test asserts a glyph in every column between the ends.
  - Only a degenerate range is expanded, so a real short span keeps its own scale and
    its axis says the truth; the pointer maps back through the plot's own transform.
  - A chart whose top is scrolled away still draws its foot: rows and strips clip to
    the page, the divider follows it, and the readout stays.
  - The picked row's wash was reversed (84% accent under accent text); it's the blue
    at 16% over the sheet. FROM THE PAPERS no longer heads a project with no reference
    rows, and a pick of None never lights the published rows.
  - The Compass window's reader dropped every re-read after a look, because the guard
    compared seen times: a commit's new run never reached a window whose settings file
    was absent. The guard now compares what's tracked, and the window's seen times
    stand.
- The skill's Catching up gained step 5, on the user's direction: training can run
  anywhere — this machine, a Kubernetes cluster, SageMaker, another box — and the agent
  brings the data points into the project (runs/<name>/results.json, and
  runs/<name>/history.jsonl appended with only the samples since the last copy), a
  finished run once from whatever logs remain, a running one each check-in, numbers
  only from files read. The Runs tab's poll follows the appended file, so the person
  sees the monitoring without touching the trainer.
- Tests, each failed before its fix: the two-point ramp's columns; a pick holding its
  run as a committed new run reshuffles the rows; a chart following its run's append
  until a key holds a step, then staying; a page scrolled past the chart's top still
  drawing the foot; the table's detail opening the run's history (earlier). The catch-up
  prompt's test covers the new step's words.

## 2026-12-04 · The Runs tab, through Codex's third review

- Codex's third review held the gate on the pixel tier's ramps and the chart's viewport
  behaviour; this slice applies it:
  - A strip keeps a point's height before it meets the viewport, so the pixel tier's
    interior columns draw on a two-point ramp, not only the ends (the test switches the
    app to the font measure and counts the accent strips across the plot).
  - The plot's origin is signed and unclamped: the same sample moves exactly the rows the
    page scrolled, the frame, gridlines, cursor and marks meet the shown plot only (marks
    outside are skipped, never pinned to an edge), and the pointer counts only inside the
    shown plot, so a legend or readout row beside it never overrides the held step.
    A plot fully off the page draws nothing.
  - The reorder test now uses a folder that sorts first, pins a second run too, and
    asserts the rows moved and both the pick and the pin held; the held-step test asserts
    the axis endpoint, proving the appended sample was read.
  - The reader's seen times reconcile between windows sharing a settings file, each
    project keeping the later look, so one window never writes another's newer timestamp
    away; without the file, the window's own looks stand (the two-window regression test).
  - The catch-up's date cutoff names the notes alone: the research files take their data
    from wherever their runs' logs still hold it, however far back. The skill's step 5
    says to match samples to runs by the folder and name, by the recorded step and
    metric; results.json is rewritten whole as the snapshot; history.jsonl keeps what a
    trainer wrote, appended only; a log gone or unreachable leaves the run final-only
    with its real snapshot; a finished catch-up doesn't watch the cluster, later updates
    come from a trainer or exporter or a later catch-up.

## 2026-12-04 · The Runs tab, through Codex's fourth review, and a status line

- Codex's fourth review found two leftovers; this slice fixes them:
  - A chart just above the viewport could write its baseline's row into the header: the
    cell rows quantize into the plot first, then meet the page, signed through the empty
    check, so nothing outside is written (tested at every scroll step across the
    transition, checking the header's cells). The frame and gridlines meet the
    viewport's own edges.
  - Looks now land in the latest shared record: a window's look reads the settings file
    again, applies the look, and saves, so a stale window never writes another's newer
    look away (two windows sharing one file, the second's write before either polls,
    tested). Tracking edits stay distinct, and the seen-times merge keeps entries only
    for folders still tracked, so an untrack is never undone by a stale entry (tested).
  - The held-step test now waits for the step-5 axis label and the held step-3 readout
    in one frame, proving the appended sample was read.
- On the user's ask ("sometimes reading those charts are not directly intuitive"), the
  view's first line says where the picked run stands in words: each charted series'
  trend, first sample to last ("loss falls 1 → 0.5"), then up to three snapshot metrics
  against the best ("Recall@10 0.0701 best", "NDCG@10 0.035 behind TIGER's 0.0384"),
  and "so far" for a running run. The trend words and the best come from the model's
  own rules (lower_is_better, Research::best). The list and chart moved down two rows;
  the tour's pin scene hovers the run's state cell, since the status line also names
  runs.

## 2026-12-05 · The Runs tab, through Codex's fifth review

- Codex's fifth review held the gate on the settings' lost updates and the status
  line's wording; this slice applies it:
  - Every shared-record edit — track, untrack, the kind, a look — is read, changed and
    written as one, under a lock beside the settings file, so two windows' edits never
    lose each other however they interleave, and a look lands only for folders the
    latest record still tracks (a stale window's look can't bring an untracked folder
    back). The seen-times merge keeps only the folders still tracked, from either side.
    Tested: a stale track keeping the other's newer look, a stale look after an untrack,
    and overlapping writers on one file.
  - The status line leads with the chart's own metric for each charted run, says one
    sample alone (never a "holds" over a single point), says "no {metric} steps" for a
    run without the charted metric, and compares by the metric's own direction — a going
    run ahead of the best says "ahead of", never "behind", and its numbers are labelled
    "numbers:" with "so far". The pieces wrap at their own seams on two rows, and what
    still won't fit is said as a count, never cut.
  - The skill's catching-up section ends with the person's notes line, so a stand-in
    agent that watches for it isn't woken mid-prompt.
- The PTY catch-up test caught that the lock file's folder might not exist yet: the
  edit creates it.

## 2026-12-05 · The Runs tab, through Codex's sixth review

- Codex's sixth review held the release gate on the Windows build and the shared
  settings write path; this slice applies it:
  - The lock is a file beside the settings file, claimed by creating it and released by
    removing it — no unix-only calls, so every platform compiles. The common settings
    transaction owns it: the GUI's record edits, the CLI's track, untrack and the
    listing's looks, and any settings key's write all read, change and write the latest
    record under it. The CLI now applies operations to the latest record, never a
    snapshot it read earlier; a listing begun before an untrack can't bring the project
    back (tested).
  - The status line's "+N more" tail reserves its room on the second row, so it always
    says itself whole; a run with no steps says "no step history", the view's own
    words, never an empty metric's; and the charted metric's final number stands first
    among the comparisons, however the table orders the columns.
  - The Windows target can't be checked on this machine (a C dependency's build script
    needs a Windows cross toolchain); the shared path has no unix-only calls left, and
    the Windows CI job will exercise it when Windows builds resume.

## 2026-12-05 · The Runs tab, through Codex's seventh review

- Codex's seventh review held the gate on the lock's timeout and the status's two
  edge cases; this slice applies it:
  - The lock is the operating system's own file lock on a persistent sibling file,
    held across the whole transaction and left in place: a paused writer's lock is
    never stolen by a timeout, and a writer that exits releases it as its process
    ends. Tested: a paused live holder blocks the next and both writes land, and a
    child process exiting mid-transaction lets the next writer proceed at once.
  - The Claude and Cursor integration files get an edit-under-lock operation too, and
    Cursor's remove deletes under the lock; nothing reads outside and writes inside.
  - The status line re-checks a clause against the row it lands on, with the tail's
    room, so a long run name still leaves the "+N more" tail whole (tested), and the
    charted metric's own comparison — best or behind — leads the rest, so a selected
    metric behind a reference isn't pushed aside by another metric's best (tested).

## 2026-12-05 · The Runs tab, through Codex's eighth review

- Codex's eighth review found that the OS-lock change the seventh had asked for never
  landed (a blocked script was never re-applied): the committed helper still claimed
  the lock by creating a file and stole it after five seconds. This slice lands it:
  `with_settings_lock` holds the operating system's own file lock on a persistent
  sibling across the whole transaction, never removes the file, and a writer that
  exits releases it as its process ends. The tests now prove the mechanism: a holder
  paused past the old timeout keeps the contender out, coordinated by channels, and a
  child exiting from inside the production helper leaves the same sibling,
  immediately acquirable. Cursor's remove checks existence and deletes under the
  lock, accepting the other remover's NotFound.

## 2026-12-05 · The gate cleared, and one precision fix

- Codex cleared the seventh round's gate on b9031b2, asking one test precision: the
  parent now `try_lock`s the sibling immediately after the child exits, proving the
  lock is free at once rather than eventually, and the helper child exits 1 when
  taking the lock fails, so an early failure is never reported as success.
- One flake: `an_agent_typed_at_a_shells_prompt_is_named_by_its_conversation` failed
  once under the full suite's load and passed alone and on the re-run; the tree is
  unchanged.

## 2026-12-05 · Compass research results and manuscript access

- The results table and Runs view distinguish successful finishes from failed,
  unknown and progress-only records. The sidebar counts successful finishes.
  Open manuscript opens the source as a whole; section links retain their line.
- The App tests cover incomplete and failed outcomes and opening the source at
  two widths. A dedicated tour fixture shows a completed baseline alongside
  failed, unknown and 100%-progress-only runs. The visual review found truncated
  backing text for status and manuscript controls; the heading and run status
  now give their backing text room.

## 2026-12-05 · Project harness preview and Compass research evidence

- The adaptive survey and preview compose versioned modules from a catalog.
  Save publishes a reviewed proposal without overwriting an existing file.
  A read-only assessment inventories project markers. The CLI accepts a user
  registry and a model/effort pin, with the declaration's source recorded.
- Compass uses successful completion for run counts and final comparisons.
  Failed, unknown and 100%-progress-only runs retain their measurements. The
  Research page opens a manuscript from its heading. Its sidebar labels the
  completed count.
- The architecture review identified durable delivery reconciliation, grants
  outside project files and independently verified acceptance as prerequisites
  to execution. PRODUCT-PLAN.md maps remaining dependencies to the brief's
  acceptance scenarios. Native wizard activation, headless scheduling, external
  writes and provider takeover remain open.
- Workspace users can reach the setup survey from the palette, save after a
  full preview and enroll the project in existing Compass tracking. Plan then
  and now and the JSON projection read the same validated requirements.
  A task brief binds these requirements to an existing To-do. A read-only
  diff identifies changes to the contract and the proposed execution strategy.
- Verified the real palette-to-save-to-Compass route in a PTY with an isolated
  home, live requirement refresh in an App test and the experiment-only summary
  in a reader test. Proposal-only projects say that progress is unrecorded.

- The existing file-transfer PTY test
  `a_received_file_already_there_is_kept_both` received 8,322 of 12,418 bytes
  in one full run. It passed unchanged in isolation. Its cause is unresolved.
- Corrected the existing catch-up delivery test after it observed a send
  acknowledgement before the child printed its second note report. It now
  polls the PTY for both reports within the original deadline.

## 2026-12-05 · Local MCP project resources

- The launcher selects one workspace. Identity is readable by default. An
  explicit grant exposes the current validated proposal on each read. A client
  cannot change the directory or supply a filesystem path. The endpoint
  exposes resources over stdio; no worker commands are available.
- `cellix mcp config` prints a named client configuration fragment. A real
  Claude Code 2.1.332 client reported Connected using an isolated configuration.
  Desktop chat, the Desktop Code tab and external worker participation remain
  unverified. See ACCEPTANCE.md for the separate integration checks.

## 2026-12-05 · Browsing long Compass Runs lists

- Long result titles preserve both ends beside their status. The list pages independently and the selected chart or published evidence is revealed on click or keyboard selection.
- The 47 guarded Compass App tests passed. Headless scenes 221–223 and 232–234 exercised chart selection, pinned series, a late row in a 34-row project and published evidence, on wide/light and narrow/dark screens. The fixtures are synthetic. The original Ghostty session was not exercised.

## 2026-12-05 · Compass Brief and evidence-linked work requests

- The default project view reads its engineering or scientific evidence, decision rationale,
  validation gaps and suggested actions. Scientific comparison requires matching protocols
  and datasets. The CLI exposes the same reading and accepts a bounded selection of existing
  findings from an attached agent. The journal keeps the latest verified selection.
- Human decisions survive reopening, recommendation requests link idempotently to ordinary
  To-dos, and bulk requests recheck the selected recommendations before writing. Opening a
  request goes to its native editor. Defer, ignore, restore and discuss work in the project.
  A completed To-do still needs acceptance evidence. Automatic worker dispatch, independent
  acceptance, and automatically invoking an authenticated project lead remain open.
- Corrected the late-terminal-reply regression to check the file tab’s own clean marker. A Compass notification uses the same dot elsewhere on the screen. The test still checks typed bytes, caret position and saved contents.
- Isolated the two idle-window PTY measurements from the user’s live Compass settings and tracked repositories after extra poll wakes exceeded their budgets. The measured wake limits and time windows are unchanged.
- The transfer PTY uses its fixture's home and configuration directories. A live Compass notification previously clipped the transfer message in its 100-column terminal. The test still checks the full message and the file bytes received over the simulated terminal protocol.
- Updated the exact JSON contract assertion to include the validated engineering and UI module IDs shown in the Brief. Invalid proposals still produce only the unavailable state.
- Verified with guarded domain, CLI and App tests, including fabricated cached claims,
  incompatible scientific records, task deletion, and workspace evidence bounds. Reviewed
  actual terminal renders of engineering, research and 100-column navigation in scenes
  235–237. Scientific values in those captures belong to synthetic fixtures.

## 2026-12-05 · User-defined methodological modules

The CLI preview accepts a declarative methodology catalog. Selected definitions,
versions, transitive prerequisites and quality gates travel with the project.
The real CLI integration test passed for an acoustics project combining two
imported modules with the scientific foundation. It checked save and validate
after removing the catalog, imported module discovery, a separately opened workspace’s
Compass projection, missing gates, insufficient model capabilities,
duplicate IDs, cycles and unknown prerequisites. It did not launch a provider.

## 2026-12-05 · External work requests and their receipts

A local MCP launcher can grant one named participant permission to request reviewable
work in one workspace. A retry resolves to the same native To-do. Receipts show when
the user edits the requested scope or retires the task. This path grants no worker
launch or spending authority. The external writer checks its journal limit before
appending and checks metadata ownership and links on the opened files. The attached
preview reader also checks the opened proposal's link count.

A real local stdio smoke created one To-do for two identical requests. The integration
fixtures cover a second participant, a reopened process, modified acceptance criteria,
retired and reused IDs, the pending limit, a nearly full journal, and linked metadata.
Live external agent dispatch, independent evidence submission, and paid-resource
authorization remain separate milestones.

## 2026-12-05 · Approved project harness revisions

- Unix users can review and approve the saved contract and strategy, inspect earlier revisions, and pin a workspace To-do to its reviewed scope. The existing broker reads the local revision after restart. A changed or closed pinned task cannot produce a worker brief.
- The real CLI/PTY test `active_work_keeps_its_approved_contract_when_a_proposal_is_edited` passed. It covers stale confirmation, repeat approval, separate workspaces, task edits, removal and recreation, journal rewrites, sequence overflow, symlink rejection, and persistent dispatch blockers after a broker restart. An independent review checked the store, broker and regression controls.
- Corrected the late-terminal-reply PTY test's clean-tab assertion. It now checks the close mark on the actual file tab. Compass can legitimately display a pending-work dot elsewhere in the frame. The caret, saved content and terminal reply checks remain in the test.
- The transfer PTY fixture uses its temporary account home so personal Compass notification counts cannot truncate its transfer status. The file-name, content and packet checks still exercise the real binary.
- Worker isolation, provider account and billing attestation, native execution and Windows approval storage remain unverified. The broker denies every harness dispatch. Adoption and task binding confer no execution permission.

Integration verification exposed a transient failure on a second Compass recommendation
request. The workspace journal now explicitly unlocks at scope exit and allows a short
wait for a concurrent writer. An inherited descriptor regression keeps a second copy
open while acquiring the same journal for the next action.

## 2026-12-05 · New workspace setup and existing workspace adoption

A new folder can start the project survey from the existing folder finder. Standard
creation and Git initialization remain available. **Adopt harness** opens the same
survey for the active workspace from Compass or the command palette. The survey
names its working directory, previews the proposal and asks separately about saving
and tracking. Reopening an existing proposal preserves it and the workspace's files.

Verified with guarded picker and Compass App tests, real PTY tests for cancellation and
existing proposals, and real terminal tour scenes 107, 200–201 and 238–239. Independent
visual review checked the default selection, workspace scope and cancellation prompt.
Lead initialization and approved worker dispatch remain separate features.

## 2026-12-05 · Activate the reviewed survey in its workspace

The survey now offers activation alongside save-only and ordinary Compass
tracking. Activation reenrolls idempotently and validates both the displayed
contract and approval head. An already pinned To-do keeps its original revision.
The PTY scenario covers interactive activation, standard Compass project reading,
repeat adoption and a proposal edited during the confirmation prompt.
The guarded PTY scenario passed against the actual terminal survey and Compass CLI.

## 2026-12-05 · Manual project leadership and handoff

- The Unix workspace approval record now preserves operator-reported leadership changes and provider availability. The CLI and live broker can read the same approved contract, current lead, coordination sequence, pinned work and blockers. A retry retrieves its original handoff. Marking a provider available leaves the lead unchanged.
- The real CLI/PTY test `manual_leadership_moves_in_both_directions_without_dispatch_or_automatic_failback` passed using deterministic provider labels. It exercises both transfer directions, stale and competing requests, an unavailable provider, edited work, original receipts and a real broker restart. `handoff_keeps_live_work_visible_among_retired_pins` passed with 70 retired pins and open, in-progress and legacy mirrored work. The approved-contract PTY also passed its new cross-source collision and hard-linked journal checks.
- Independent review led to work ordering that keeps in-progress items ahead of retired pins. Historical receipts resolve their pinned proposal even after a repository edit. These checks cover logical coordination and recovery. No provider session received a task, no account was billed, and native worker authorization remains pending.

## 2026-12-05 · External review of a pinned work item

A local operator can assign a review of a pinned workspace To-do to a named
external participant. A real Cellix binary on a PTY approved the fixture, and
separate stdio processes claimed, retrieved and reported on its evidence. The
test passed for a wrong actor, a concurrent claim, retry after reconnect,
changed evidence, a native To-do marked done and cancellation. The reported
finding stayed unverified as an acceptance judgment. The fixture used a protocol
client. It did not use a paid provider or an authenticated Claude Desktop chat.

## 2026-12-05 · Acceptance evidence on pinned To-dos

The terminal now collects evidence against the exact task, contract criteria and
methodological gates. Work completion, external review, and operator acceptance
remain distinct. Reviews declare their scope. Changes requested or inconclusive
findings require explicit follow-up, and the proof includes those findings.
Reopening the work or changing a file triggers revalidation.

The guarded engineering, publication and external-review PTY cases passed through
real local CLI and stdio processes. Scientific inputs were deterministic fixtures.
The scenarios covered changed files during confirmation, missing independent
review, review by the implementer, wrong gate, pending and adverse findings,
and idempotent approval. The larger integration still requires its release gate.

## 2026-12-05 · Survey activation and outcome evidence

The project survey and acceptance commands now use the same local approval
history. The survey integration scenario follows a newly activated UI project
through pinning its first To-do and retrieving its exact visual acceptance
criterion. The broader fixtures exercise independent scientific review and
recorded execution evidence.

## 2026-12-05 · Declarative Architect strategies

The project survey can select named strategies. A native Architect can read a
project-scoped draft, submit an edited set of roles and stages, and compare the
result with the saved proposal. The CLI regression covers a custom future
provider, a scientific review condition, separate and native-delegated sessions,
changed project state, malformed graphs and preservation of the reviewed
contract. It uses synthetic data. Executing these proposed stages requires
broker integration with the approved revision and work assignments.
Activating a candidate for an existing project is pending integration with the
revision store's human confirmation and compare-and-swap operation.

## 2026-12-05 · Roll back an approved harness strategy

The terminal previews and restores an earlier strategy against the active
contract. The guarded PTY regression passed with a changed project objective,
an already pinned task, a concurrent approval during review, and a repeated
restoration. It also checked that the portable proposal retained its bytes.

## 2026-12-05 · Activate a candidate execution strategy

A real terminal test rejected a changed objective, a missing methodology
gate, a stale base and a candidate edited during confirmation. A reviewed
provider preference activated with the original acceptance criteria. The
rollback regression exercised existing work pins and restoration races.

## 2026-12-05 · Approved context in native sessions

The real hook command received native-format session fixtures for Claude
Code, Codex and Gemini. The regression checked a changed draft, a foreign
workspace, an unsupported client and an unnamed session. The test establishes
the hook output and workspace boundary. It did not start a hosted model turn.

## 2026-12-05 · Read-only native provider discovery

`cellix harness discover` now reports supported account modes and model declarations
with their sources. `--limits` explicitly requests available ChatGPT rate-limit
windows. The fixture passed through the real CLI, including pagination, rejected
workspace executables, private-field filtering, missing and oversized responses,
and descendant cleanup. Independent review identified a nested-workspace PATH hole
and a surviving helper on successful exit. Both have regression coverage.

The installed Codex and Claude clients answered the guarded metadata smoke test.
Codex reported ChatGPT authentication, eight model entries and capacity windows.
Claude reported `loggedIn: true` and claude.ai authentication. These probes made no model turn. Live
task execution, enforced billing and Desktop participation require separate evidence.

## 2026-12-05 · Conditional workflow stages

A terminal regression exercised a completed dependency, a conditional review finding and restart. Task completion alone left the successor waiting. The survey activation and strategy replacement regressions also passed.

## 2026-12-05 · Compass Research table on long projects

Metric and source labels stay visible inside the results table as it scrolls. A
disclosure marker opens the full model name, recorded values and source. Manuscript
sections have their own open marker. The header leaves when the manuscript comes
into view. Narrow tables give the number of hidden metrics and explain how to
open them.

The App regression scrolled to the 29th of 48 synthetic references at 100 and
170 columns, opened its evidence, checked header hits and scrolled beyond the
table. Real-terminal scenes 207–210, 229 and 241 exercised the research views in
pixels. Scene 242 selected the same deep reference on the cell tier and checked
the actual rendered text. The headless terminal now follows negotiated SGR mouse
coordinates when switching between cells and pixels. Independent visual review
checked the chart, paper, narrow table and expanded deep selection. The generated
architecture figure remains open pending an explicit model topology source.

## 2026-12-05 · Compass preview for untracked workspaces

An untracked workspace can open its project Brief from the existing Compass sidebar.
The preview reads local evidence once, supports manual refresh and opens referenced
files in the editor. Tracking remains an explicit action. The App regression checks
that opening and refreshing the preview leaves the portfolio, journal and To-dos
untouched. Real terminal scenes 200 and 240 exercise the sidebar and expanded evidence.

## 2026-12-05 · Inspections of harness effectiveness

The terminal scenario exercised repeated changes requested at one gate,
distinct task identities and historical acceptance. A separate acceptance
scenario checked its outcome projection. The tests use local workspace
evidence and record no provider cost.

Integration verification exposed a transient failure on a second Compass recommendation
request. The workspace journal now explicitly unlocks at scope exit and allows a short
wait for a concurrent writer. An inherited descriptor regression keeps a second copy
open while acquiring the same journal for the next action.

## 2026-12-05 · Local client setup and workspace identity

Install, check and disconnect edit one named entry in the selected client's JSON
settings. Other settings and the values of other integrations survive, including
unknown numeric precision. Ambiguous names, redirected files, and conflicting
grants are refused. Installation uses atomic replacement under the settings lock.
Close the external client while changing its file because it has its own writer.

The check starts the actual Cellix stdio process and reads the selected workspace
identity. Generated Unix configurations pin the directory's device and inode.
The nine local MCP integration tests passed on macOS, including a replacement
directory at the old path, configuration collisions, duplicate member names and
the real handshake. A client reload and actual conversation are separate checks.

## 2026-12-05 · Approved harness context in a local MCP session

A launcher can grant one participant the approved project contract, reviewable
work requests and assigned reviews. A guarded PTY test approved a project,
changed its portable draft, then attached a real stdio client. It returned the
approved revision, withheld the unshared draft, listed exactly the three
granted tools, and refused inconsistent participant identities.

## 2026-12-05 · External acceptance and review progress

A real local stdio reader retrieved the revision, task and SHA-256 from the
operator decision made in the acceptance PTY scenario. A client with only a
harness grant was denied. The regression checked that local evidence file
contents did not appear in the report. The MCP review and task request tools
also passed against this combined approval history.

## 2026-12-05 · Grant access to a project document

The stdio integration scenario verified scoped document reads, multibyte page boundaries, changed files, unrelated paths and filesystem links. It used the real local server and a protocol test client.

## 2026-12-05 · Evidence for rendered journeys

The PTY scenario presented a capture drawn from the Cellix Grid and checked rejection of text disguised as an image and a truncated capture. The check proves the input was a decodable image at acceptance.

## 2026-12-05 · Task-specific methods

The CLI test checked a built-in module, project selection and a portable project extension.

## 2026-12-05 · Provider incidents and leadership fallback

A real CLI and PTY test simulated exhaustion, an outage, a model-specific
limit and ambiguous execution. It exercised both transfer directions, skipped
an unknown provider, preserved one To-do across retries and confirmed that
restored availability alone left leadership in place. The incident reports
were fixtures entered through the operator interface.

## 2026-12-05 · Pinned native handoffs and durable run control

A local operator can bind a pinned To-do, its dependencies and checkout to
existing named sessions. Each session discovers its own assignments through the
broker. The lead delegates, the worker pulls once, acknowledges and reports.
Reconciliation retains previous attempt events. The shared run control pauses
new delivery and permits the outstanding session to report or relinquish work.
Independent review found a rework dead end and a broker-frame/resource issue.
The revised implementation preserves reported attempts, supports reopened
tasks and performs bounded native handoff work outside the PTY desk loop.

Two guarded PTY tests passed using the real CLI, broker, held PTYs and operator
terminals with deterministic provider stand-ins. Each stand-in calculated
3 hits in 4 fixture cases after pulling its task. The tests covered both provider
directions, a single-session topology, Compass and external-request task IDs,
accepted dependencies, invalidated evidence, concurrent ownership, paused and
resumed delivery, rework, same-name process replacement, and an ambiguous offer
across a broker restart. An actual provider turn, paid execution and an external
MCP worker grant were outside this test.

## 2026-12-05 · Native provider configuration boundaries

Metadata probes now check the native config location as well as their executable
and working directory. An override inside the project, a symlink into it or a
relative override returns an unavailable observation before the native process
starts. The reusable resolver returns the absolute installed executable and the
helper search path to callers. It assumes the user trusts native configuration
kept outside this workspace.

Three guarded CLI checks passed, covering project-local and valid config paths,
the existing bounded protocol/privacy fixture and both installed providers.
Codex again reported ChatGPT authentication, eight catalog entries and rate-limit
windows. Claude reported `loggedIn: true` and `authMethod: claude.ai`. No provider
turn ran.

## 2026-12-05 · Approved operator evidence in Compass

The native Brief, Plan view, Compass CLI and synthesis selection resolve the same
workspace contract. A changed draft is visible beside the approved objective.
Current leadership and availability come from the runtime's receipt history.
A historical outcome links its checklist, experiment and review files and retains
the original digests, including differing versions of the same reviewed path.

A guarded real-PTY regression exercised a live approval, chmod and recovery,
operator handoff, availability, adverse review, amended evidence, acceptance and
stale synthesis rejection. The project and evidence files were test fixtures.
Independent source review identified the need to preserve per-review digests
and to invalidate cached trust on permission changes. Both cases are covered.
Three headless tour scenes exercised the proposal, a standard engineering Brief
and a real operator-approved project. The render review caught an incorrect
empty-project statement next to an approved handoff and a duplicated period.
The rerender shows the recorded transfer, changed proposal and source receipts.
The config-derived architecture figure remains open until explicit components
and edges can be rendered with their source.

## 2026-12-05 · A standard workspace’s default project Brief

Choosing an untracked workspace by name or Open brief on All projects opens its
read-only project Brief. The window selects the existing workspace for that path.
Track it continues to enroll independently. The native App test opened a second
workspace's documented objective, returned to the portfolio and verified that
viewing it created no harness, To-do or Compass journal.

## 2026-12-05 · Assign Compass recommendations to an approved revision

A real terminal approved a combined UI and production project. Two selected recommendations became two pinned To-dos, each with its displayed criteria in the acceptance checklist. Repeating the request created no additional work. A stale head was rejected before To-do creation. Neither request launched a model turn.

## 2026-12-05 · Parallel work in separate checkouts

A CLI and broker test bound two held processes to independent stages in distinct Git worktrees. It rejected the wrong role, missing capability, checkout contention and attempts beyond the approved limit. The sessions were deterministic fixtures. No hosted model turn was requested.

## 2026-12-05 · Scoped external workers and native result retrieval

A local operator can grant a configured stdio client one role and checkout on a
specific approved revision. External and native participants share the same
pinned To-do, delivery attempt, checkout claim and pause control. The worker
can report a short implementation result with workspace-relative artifact
references. The lead can retrieve that result after a reconnect. The acceptance
service still verifies the actual evidence.

Two guarded PTY tests passed in the feature checkout. One used real stdio client
connections to verify scope across workspaces, task IDs, roles, revisions and
revoked generations. It kept a connection open through revocation, retried an
uncertain pull, and checked that config disconnect preserved another server. The
other delegated from stdio to a held native worker through the live broker and
retrieved its result for a four-row scoring fixture. Provider programs were
deterministic stand-ins. Authenticated Desktop chat, the Code tab and a real
model executing assigned work still require their own validation.

## 2026-12-05 · Worker reports update unchanged native leaf To-dos

Reporting implementation now records an intent for the existing To-do before
conditionally closing a matching leaf. A grouped or reassigned item keeps its
state. An interrupted append can be retried through the worker's existing turn or
`harness native sync-todo`. A reopened item stays open after receipt replay.

Three guarded tests passed. The journal fixture covered restart, a lost reply,
a competing append, a grouped item and replacement with a byte-identical file
on another inode. The real broker/stdio fixtures exercised the shared Finish
path, confirmed that a measured leaf was done while its acceptance remained
unverified, and continued to accept it only after the existing evidence checks.
The rework fixture now explicitly reopens both reported tasks before authorizing
a replacement attempt. The provider programs were deterministic stand-ins.

## 2026-12-05 · Native lead opening from survey activation

Implemented the optional interactive native-lead choice, scoped broker grant, provider
login preflight, generation receipt and explicit recovery of ended sessions. The CLI
and workspace action share the existing approval path. Pinned configurations currently
require a matching manual native launch. The operator’s first model turn remains in
the native client. Tests use real Cellix processes and simulated provider CLIs.

The focused Unix PTY gate passed both native fixtures. Claude exercised a missing broker,
wrong lead choice, API login, repeated requests and a restart after process exit. Codex
exercised an inherited endpoint override and a response lost while its account probe ran.
The broker opened one Codex tab, and the next request recovered its durable receipt.
The combined three-case guarded PTY check also exercised pause, reported provider
availability, historical SessionStart context and the session's actual hook output.
A restart initially raced the host's final terminal output. Restart now waits for
process termination and retirement of the original socket. Scene 247 rendered the
survey choices in the real Cellix terminal. These tests used simulated provider CLIs;
production provider turns and real-client launch compatibility were not exercised here.

## 2026-12-05 · A standard workspace’s default project Brief

Choosing an untracked workspace by name or Open brief on All projects opens its
read-only project Brief. The window selects the existing workspace for that path.
Track it continues to enroll independently. The native App test opened a second
workspace's documented objective, returned to the portfolio and verified that
viewing it created no harness, To-do or Compass journal.
A workspace with only a documented objective leads with that objective once and
links the source separately from the evidence needed for acceptance. The headless
tour exercised the portfolio at two widths and this read-only entry in scenes
202, 215 and 244. The App assertion for the evidence requirement checks both
parts of the sentence because the Findings column wraps it over two rows.

## 2026-12-06 · A repeated review finding becomes a Brief recommendation

When the Harness Evaluator finds independent reviewers requesting changes at the
same gate on separate tasks of the approved revision, the project Brief now says so
as a finding and recommends investigating it, citing the review receipts and their
evidence files. The recommendation keeps the approved gate; it asks whether an
earlier targeted check would reduce the repeat corrections. Approving a newer
revision clears it, since its receipts belong to the old one.

The PTY regression `revision_evaluation_links_repeated_review_findings_without_counting_task_activity_as_acceptance`
now also reads `cellix compass brief --json` and checks the recommendation's gate,
revision, task count, receipts and evidence, and its absence after re-approval.
Tour scene 257 renders it. Codex drafted this before its quota ran out; Claude
finished, integrated and gated it.

## 2026-12-05 · Independent review of reported work

The survey now proposes independent-review v2 for science and other modules
requiring an independent gate. A reported implementation can reach its separate
reviewer while its acceptance status remains unverified. Ordinary UI work keeps
a single lead and its rendered-validation gates. Operators can select a different
workflow. Portable imported workflows retain their original conditions.

The native PTY regression drives two held sessions, exercises review and ordinary
acceptance-dependent branches, checks a plain To-do closure and invalidates a
report after reopening. The CLI regression covers default science and UI surveys
and importing the older independent-review workflow. These fixtures simulate
providers and exercise Cellix's actual broker.

## 2026-12-05 · Configured architecture in Compass Research

A model configuration that declares components and directed edges supplies a Research
figure. Each path displays real connections from a workspace-root model.json or
config.json and opens that source. Files declaring only a model name produce no
diagram. The reader bounds the input and accounts for forks, joins, cycles and
isolated components. Replacing a source invalidates the cached projection.

The App regression opened the source at 100 and 170 columns. Real-terminal scene
209 retained the manuscript plot and caption. Independent review read scene 250’s
three paths and their shared metric destination. Scene 251 displayed the same
edges and source action on the narrow cell tier, verified from the ANSI screen
record. The cell capture’s PNG records only the background.

The cache test `replacing_model_source_with_preserved_length_and_mtime_invalidate_cached_edges`
was wrong as Codex left it: `body.replace("one", "two")` also rewrote
"comp*one*nts", so the replacement was invalid JSON and the figure vanished for that
reason rather than through invalidation. It now replaces only the component's id,
which keeps the file's length, as the test intends. Claude integrated and gated this
on 2026-12-06.

## 2026-12-06 · Scheduling Brief recommendations from Compass

On an approved harness, a recommendation's action reads Schedule work and the bulk
button Schedule selected. Both open `cellix harness schedule-brief` in the
workspace's terminal: the recommendations become (or rejoin) their To-dos, the
lead and any separate worker are chosen from live broker sessions by the role's
provider preference and reported availability, and the operator confirms the
assignment with its acceptance checklist before a single transaction binds and
schedules it for the worker to pull.

The PTY test `a_scheduled_brief_recommendation_reaches_its_bound_session_with_its_criteria`
drives a real Cellix approval, a Codex lead transfer, the Brief's recommendation and
a held worker shell that pulls its own assignment; the task is offered with its
criteria and its acceptance stays unverified. A unit test covers worker choice by
preference and the stated fallback when the preferred provider is unavailable.
Tour scenes 252 and 253 render the Brief's Schedule buttons wide and narrow. The
held worker is a shell standing in for an open provider turn; no model turn ran.
Codex built most of this before its quota ran out; Claude finished, documented,
integrated and gated it.

## 2026-12-06 · Managing a project's harness from the palette and the Brief

Harness: Manage project and the Brief's Manage harness button open
`cellix harness manage`: one screen with the objective, lead, run state, provider
availability and approved revision, and one action at a time (pause, resume,
transfer, available, unavailable, evaluation) through the existing control and
coordination commands. Codex drafted it and never compiled it; the palette entry
was conditionally compiled inside a fixed-size array, which didn't build, so it is
now listed on every platform and the command itself says it needs Unix.

The PTY test `managing_the_project_uses_its_approved_head_for_pause_resume_and_leadership`
pauses and resumes with reasons, transfers the lead twice and restores a provider,
checking each through `harness control` and `harness leadership`. Tour scenes 254
and 255 render it wide and narrow.

## 2026-12-06 · Brief, figure and Manage screen after visual review

The ui-expert review of the thirteen harness and Brief scenes found that a picked
recommendation looked like an unpicked one and nothing marked the main action. Each
recommendation now has one filled action: Schedule work (or Request work), or
Schedule selected is the only filled button in the bulk bar; a picked recommendation
says "✓ Selected" in a quiet button, so solid fill always means an action. Keyboard
focus inverts a button so it still shows. Revision IDs in the Brief are
12 characters, a quoted gate that ends with its own stop gets no second one, and an
approved project whose saved proposal changed, went missing or no longer validates
now gets a "Review the changed proposal" recommendation rather than only a finding.
The second review caught that the Brief's existing filter, which withholds evidence
from a drifted file, removed that recommendation too; it is exempt now, and the
operator PTY test asserts it, citing the file and the 12-character revision.

The configured architecture figure stands nodes in columns by their depth along the
declared edges, so a node shared by paths lines up under itself, with connectors from
each chip's painted end (box lines on the cell tier). A cycle or a figure wider than
the page falls back to the path in words. Its Open button stands a row below the
figure. Drawing one node per name with fan-out and fan-in, as the reviewer asked, is
left for later. New App test:
`a_declared_model_figure_lines_up_shared_nodes_by_depth`.

The Manage screen shows the workspace by name and a 12-character revision, reads the
approved head rather than the last revision, and lists its actions on short lines of
their own, so none breaks across the pane's edge.
Tour scene 257 now runs before the scheduling scenes approve a newer revision; it had
failed pinning against a stale head.

Left for later, all older than these features: the All projects timeline's change-of-
plan branch floats under its lane, in-page tab underlines are placed by cells, the
status bar shows editor details on a Compass page, the welcome page's "Click a file on
the left" with the sidebar closed, "0 of 0 runs done" in Research's sidebar, the
terminal pane's bottom inset, the setup survey printing the proposal's JSON, "View evidence" as a button rather than
a link, and one gap and padding for every button row.

## 2026-12-06 · The preview's Fit button stays inside its chip

You reported the Fit button's background overflowing it. While fit was on, its word
was written with the chip's fill as its cells' ground, and a cell's ground is the
row's whole height, so the colour stood above and below the rounded chip. The panel
is the fill now; the word keeps the bar's ground, is in the accent (which the cell
tier shows too), and is centred in the chip. `the_zoom_bar_says_fit_once_and_a_percentage_when_zoomed`
now checks the word's cells keep the bar's ground and its colour; it fails on the old
code. Scenes 90 and 91 were shot again.

## 2026-12-06 · Typing a space in a table cell stays in that cell

You reported that a space typed in a Markdown table's third cell went into the first.
A cell's words are shown trimmed, and a table row's layout ended at its last cell's
last letter, so a caret just after a space typed at a cell's end had no place: `snap`
moved it before the next keystroke, into another cell or the row below. Each table
row now records where every cell's trailing spaces end (its closing bar), and
`locate`, `snap` and the caret's column treat those positions as inside the cell,
the caret standing a space further on. App tests
`a_space_typed_in_a_tables_third_cell_stays_in_that_cell` and `…_on_pixels` type
" and more" after the last cell's words and " too" after a middle cell's; both
failed before. HTML tables, laid out by another path, aren't changed.

## 2026-12-06 · `cellix reply` takes `#N` and says where it looked

You reported agents (Claude Code) unable to reply, told there is no comment #N. A
reply from this workspace's Claude Code tab did land (Claude answered #11), so the
failing case wasn't reproduced. Two ways it fails were fixed: the id as Cellix shows it,
`#3`, was refused as not a number; and only the first Cellix serving the folder was
asked, so a reply reaching a subfolder's or another workspace's Cellix said "no comment"
with nothing to go on. `cellix reply` now takes `#3`, tries this folder's Cellix and then
its repository's, and where none has the comment says which Cellix it asked and which
comments are open there. `pty_an_agent_says_it_addressed_a_comment` now replies to `#7`
(missing; the message names `#1`) and then `#1`. Unverified: your exact case. If it
recurs, the new message says which workspace the agent's reply went to.

## 2026-12-05 · Release 0.26.0

- The Runs tab, its status line, the live history reading and the shared settings
  lock merged to main (one merge, sixteen commits, each reviewed and gated), with the
  README re-focused on the standalone strengths and a "Training, watched" bullet. The
  rebase over 0.25.5 left the plugin manifests conflicted once; their versions are the
  release's own.
- CI flaked once on the Linux runner (`a_catch_up_whose_start_never_answers_offers_the
  button_and_never_sends_on_a_guess`, passed locally every time and on the re-run) —
  the same class as 0.25.5's.
- The release workflow made v0.26.0, the archives, the tap and crates.io, all green.
- After the release: the merged worktrees' target folders cleared (~100 GB); disk back
  to 308 GiB free.

## 2026-12-06 · Release 0.27.0 the project harness and Compass Brief

Codex built the adaptive harness and Compass Brief work on 2026-12-05 across several
worktrees and ran out of quota at 23:04 with 30 commits on local main, three
finished branches unmerged and five changes half done. Claude took it over from
Codex's own transcripts: committed the two changes whose gates had passed after it
stopped, merged the external-assignment, leaf-report and lead-start branches
(history schema 8, 10, 11 and 12 now coexist), and finished, documented and gated the
repeated-finding recommendation, independent review of reported work, the model
figure, Brief scheduling and Manage harness, one commit each. Two ui-expert reviews
of the new scenes led to the polish commit; what they raised that predates these
features is listed there.

Unverified: real provider turns (every native and external test uses stand-in
processes); Claude Desktop beyond an MCP handshake in a disposable profile; the
`harness/x verify` runs here unset Cellix's own session variables
(`CELLIX_HELD`, `CELLIX_NAME`), because `hook::tests::nothing_breaks_with_no_cellix_running`
reads them when the gate runs inside a Cellix pane, a test isolation gap to fix.

Next: zoom for open files (To-do #14): Markdown and LaTeX pages first.

## 2026-12-06 · The external work journal's lock is released explicitly

0.27.0's CI failed `external_work_can_be_recovered_at_the_journal_and_pending_limits` on
Linux and macOS with WouldBlock, though it passed here. `Participant::task` took the
journal's flock with one `try_lock` and released it by closing the file; the other MCP
tests start `cellix mcp serve` from parallel threads, and a child forked between our
open and its exec holds a copy of the descriptor, and with it the lock, which belongs to
the open file. The lock is now released explicitly on every way out, and a request that
meets it still held waits up to 250 ms, as the Brief's journal lock already did for the
same reason.

## 2026-12-06 · Line numbers on Markdown and LaTeX pages

Asked for during the 0.27.0 release. **View: Toggle Line Numbers on Pages** numbers a
typeset page's source lines in a column at the pane's left edge, kept machine-wide as
`page_line_numbers`. Rows that show nothing (blank lines, `\end{abstract}`) aren't
numbered: the first picture numbered them too and read as stray numbers. App tests
`a_page_numbers_its_source_lines_when_asked` and `…_on_pixels` check the numbers beside
a heading, a paragraph and a list item, that the page moves over, that a press on a word
still lands on its letter, that the choice is saved, and that it switches off. Tour
scenes `52-paper-line-numbers` (LaTeX, light) and `50-note-line-numbers` (Markdown,
dark) were looked at; each clears the setting from the tour's home after.

The ui-expert review of those scenes found the numbers larger than the text (the cell
font at the terminal's size), 240 px from the words in a wide pane, and the caret's row
brightened by its page row though the status bar counted the caret's own line. They're
now in the page's font at 90%, set right just before the page's margin, and the bright
one is the caret's source line. Left for later from that review: a number stands on its
row's baseline, a few pixels under a large heading's and above a display equation's
axis; labels such as "Abstract", "References" and a folded preamble carry no number;
and the light theme's quieter numbers share the code gutter's grey (6.2:1).

## 2026-12-06 · Release 0.27.1

Line numbers on pages, asked for while 0.27.0 was going out. 0.27.0 itself needed two
fixes before CI passed: a range loop CI's newer clippy refused, and the external work
journal's lock (see above).

## 2026-12-06 · A catch-up finishes when its agent does, and closes its tab

You reported that a Compass catch-up whose agent had done its work stayed open, and closing
its tab made Compass say it hadn't finished. A catch-up ended only on a turn Cellix counted,
which takes hearing the agent start working and then stop. Given its work as it starts
(Claude Code's first prompt, since 0.25.5), the agent is at work before its tab joins the
window, so that start went unheard and the turn never counted. A "Finished" (or "Stopped…")
heard from the agent after its work went in now ends it too; "Ready" and a question don't.
Finished, its tab closes on its own, since its notes wait in Compass.

`a_catch_up_whose_start_never_answers_offers_the_button_and_never_sends_on_a_guess`, which
failed on CI and twice in the gate here, pressed "Send instructions now" where the button
had been on a screen read before a poll; run beside other tests, a notice moved it and the
press missed. It now presses the button where it is. Five runs of the catch-up tests together
passed. New test: `a_catch_up_whose_start_of_work_went_unheard_finishes_and_closes_its_tab`.

## 2026-12-06 · Claude Code inside Cellix opens no second Cellix

You saw this session (Claude Code in standalone Cellix's side pane) try to open a Cellix pane
inside Claude Code; it stayed on its "Cellix" title. The Claude Code mod starts `cellix pane`
at every session start and opens its pane when Cellix asks for attention, without asking
whether Claude Code itself runs inside Cellix. Now the mod reads `CELLIX_HELD`, which Cellix's
side-pane agents and terminals carry: inside Cellix it starts no bridge and opens no pane,
`/cellix` says Cellix is already on screen, and `/cellix <file>` and `/cellix-open` go
through `cellix open`. `cellix pane` also exits quietly when `CELLIX_HELD` is set, as it does
for a side question. Tests: the mod's `inside Cellix the mod starts no second Cellix…`
(`claude plugin test`, 15 of 15) and `a_side_question_leaves_every_hook_quiet`, which now
runs `cellix pane` with `CELLIX_HELD` too.

## 2026-12-06 · Setup you can steer, and the Harness Architect

The approved plan's third item. Setup shows the harness in words and takes numbered changes
before `yes` saves it; a saved draft reopens, and an approved harness goes straight to its last
step, where the lead starts (sending it to Manage, as first built and planned, cut off
`start claude` and `restart` from setup, which three lead-start tests caught).
`setup --from` opens an agent's proposal with its reasons, `harness offer` opens it in the
running Cellix, and the built-in Harness Architect role reads a project and offers its proposal.
The plan said Enter would save; it still cancels and `yes` saves, so nothing is saved by a
stray Enter and scripts keep working.

Tests: `setup_reviews_and_changes_a_proposal_before_saving` (PTY: no JSON shown; each change;
a wrong number; save; the draft reopens and Enter leaves it byte for byte; an approved harness
goes to its last step; `--from` with reasons; an invalid draft refused) and
`an_offered_proposal_opens_in_setup_in_the_running_cellix` (outside the workspace and invalid
files refused). `harness_setup_previews_inferred_modules…` now checks the transcript shows the
proposal in words, not JSON, and `pty_adopt_harness_reopens…` walks through the reopened
draft, as do the two lead-start tests (`reach_activation`). Unverified: a real agent
running the Harness Architect role end to end (the role's commands are each tested).

## 2026-12-06 · HARNESS and ROLES in the Agents tab

The Agents tab now has the roles the + menu starts, and the project's harness. Above START,
HARNESS has one row: "Set up a harness" (none yet), which runs Harness setup, or for an approved
harness its workflow in words, running or paused, a Manage button, and the lead and revision
under it. Under START, ROLES lists the project's, the person's and the built-in roles, two rows
each, saying where each lives; a press starts one as the + menu does. New Role… asks This
Project or All My Projects and writes a template under a free name, then opens it. A right-click
offers Start, Edit (a built-in is copied first, to the place picked), a copy to the other place,
and Delete…, which asks first and only ever removes the role's own file. App tests in
`app/roles_ui.rs` drive each by presses on the rendered grid, with a temporary home for the
person's roles; the harness rows run a stand-in for Cellix, as a test's own binary would take
`harness setup` for test names.

Tour scenes `14-agents-roles` (dark, light, cells, narrow), `14-agents-role-menu`,
`14-agents-new-role` and `14-agents-harness` (wide, narrow; an independent-review harness
approved in the tour's home) were looked at and reviewed by ui-expert; see below for what it
found. The cells scene's PNG comes out blank in the tour; its screen text was read instead.
Unverified: the approved row's paused state is only drawn in a test, never in a picture.

The ui-expert's two passes: fixed are each description drawn 0.2 row up so a two-row item
holds together (it stood halfway to the next name), a not-installed role dimmed in its mark,
name and place with its "not installed ·" line left readable, New Role…'s menu dropping from
the row's mark clear of the row, a hairline before New Role… so it doesn't read as a role, "+"
as its cell-tier mark, and second lines cut at the trailing column. Kept as the approved board
has them: "yours", "Set up a harness" and "none yet", and HARNESS above START. Left for later:
the shared menu's ragged detail column, uneven padding and faint highlight; the light theme's
disabled colour (2.6:1, shared with the + menu's greyed rows); New Role…'s menu not reaching
the pane's right edge, so "8 changed" stands beside it; the docked pane's list has no scrollbar
when it overflows; the gap after a two-row group is 13 px more than after others; the Manage
button's top is 7 px over its capitals and its right edge 6 px short of the trailing column.

## 2026-12-06 · A harness writes its project's roles

Approving a harness, by `harness approve`, the survey's activate or start, or a strategy's
activation or rollback, writes `.cellix/roles/<role>.md` for the lead and each workflow role,
never over a file already there (`harness_revisions::roles`). Each says which agent runs it, its
stages, the approved revision and how to take assigned work through `cellix harness native`, and
no task. The PTY test `approving_a_harness_writes_its_roles_and_keeps_edited_ones` approves an
independent-review harness in the real binary, finds `lead.md` (Codex, the proposed lead) and
`reviewer.md` (Claude Code, its first preference Cellix starts), approves again and finds an
edited reviewer kept byte for byte and a deleted lead written back, then opens the real binary's
Agents tab and sees both as the project's under "Lead + reviewer". The unit test
`each_role_says_its_stages_and_how_to_take_work` checks the text. Tour scene `14-agents-harness`
now shows the roles the approval wrote. Unverified: activate-strategy and rollback write roles
through the same call, but no test drives them.

## 2026-12-06 · Zoom for a page, per tab

To-do #14, asked for as "add zoom functionality to the files (md, tex, code files, etc.)".
**View: Zoom In**, **Zoom Out** and **Reset Zoom**, Ctrl+= and Ctrl+0, and Ctrl with the wheel
set a Markdown or LaTeX page's words larger or smaller in its own tab, in a browser's steps
from 50% to 200%. Ctrl+- stays Go Back, so Zoom Out is the palette's and the wheel's. The page
is laid out that many times narrower and scaled after (`rendered::scale_row`, the card's
`scaled` moved there), so margins, markers, tables and code boxes grow with the words;
formulas are typeset at the zoomed size; a heading that no longer fits a row stands two tall;
a task's box grows with its words; the reading width widens with the letters as far as the
pane has room. Rows keep the window's height, so words go as large as a row holds them with
its air: 125% on Airy rows, 110% on Comfortable ones, none on the terminal's line, and a press
past that says so and names Settings' row height. The zoom is kept with the tab in the
workspace's session, and the status bar says "Zoom 125%" while a tab isn't at 100. On the
cell tier a press says the terminal's own zoom is the one. On code a press says it's next,
which is the next commit.

App tests in `app/zoom_tests.rs` check larger words and more rows, a third-level heading
standing tall, the press stopping at the cap, Ctrl+0 giving the same paint as before, a press
on a zoomed word typing there, formulas growing, a wide pane widening the page, zoom out, rows
the terminal's height, the session, the cell tier and the wheel; `keymap` checks Ctrl+= and
that Ctrl+- is still Go Back. Tour scenes `50-note-zoom` (dark and light), `50-note-zoom-out`
and `52-paper-zoom` were looked at beside `52-paper` and `45-note-dark`, and the ui-expert
reviewed them. Its review lowered the cap from 150% on Airy rows (an inline formula reached
14 px into the next line, a table's words came 3 px from its rules), made the task box grow,
and had a press say only that Ctrl+0 resets, since the bar already says the size.

Left from that review: a zoomed page in a pane narrower than its widened reading width keeps
only the page's 4-column margin, as a narrow pane always has; the ▸ on a paper's folded
preamble and the heading's `#` keep their size; zooming out narrows lines but fits no more of
them, since rows keep their height. Seen at every size, not from zoom: a LaTeX `~` isn't a
no-break space, a table's last row is a few pixels short, a gathered display's lines nearly
touch, and the light theme's caret-line band is faint.

Unverified: a real terminal's Ctrl+= and Ctrl+0, which reach Cellix only with the Kitty
keyboard protocol (Ghostty, Kitty, WezTerm); a trackpad's Ctrl+scroll, which some terminals
keep for themselves. Images and diagrams keep their size in pixels.

## 2026-12-06 · Zoom for code, per tab

The user's "work on code zoom". Code is cells, and a cell is the terminal's, so zoomed code is
laid out in columns of its own, each a letter's width at the zoomed size (`zoom::code_scale`),
as many as fit: `Editor::text_area` gives that area, so rows, wrapping, scrolling, folds,
pinned headers, hints and the caret's moves are worked out as they always were. It's drawn
into a grid of those columns and moved onto the screen's (`zoom::blit`): grounds as exact
fills, letters as runs of JetBrains Mono at the zoomed size, guides as hairlines, paint with
its places and sizes multiplied. Presses, popups and bars over the code (`position_at`,
`cell_of`, `fold_spot`, `row_inks`, `code_layout`, `text_start`) go through the same
multiplication both ways. At 100% none of it runs and code is cells as before. Code goes to
110% on Airy rows, no larger on shorter ones, where a press says Settings' row height gives
room; it zooms out on any. Painted JetBrains Mono now has its contextual alternates off, as
Inter's are, so zoomed code and a page's code show "->" and "==" as typed and not as joined
arrows and bars, which the first pictures had.

App tests `code_zooms_and_everything_lines_up_with_its_letters` (larger letters, a press on
the "t" of a word putting the caret at its painted edge and typing there, a selection's fill
and Find's marks covering exactly the letters they hold, Ctrl+0 back to cells),
`zoomed_out_code_is_smaller_and_presses_land` and
`code_on_rows_the_terminals_height_only_zooms_out`. Tour scenes `02-code-zoom` (dark and
light), `02-code-zoom-find`, `02-code-zoom-out` and `02-code-zoom-cells` were looked at beside
`02-code` and `03-page` at 100%, and the ui-expert reviewed them: its 6 px of air
round 125% code's letters lowered the cap to 110%.

Not checked by a test: fold chevrons on hover and the chips of inlay hints at a zoom (they go
through the same paint move as Find's ring), a merge conflict's cards over zoomed code (their
rows' painted letters are taken away under the label, as cells would be covered), and the
minimap, which doesn't zoom. Zoomed code is painted, so the screen's text under it is blank,
which a scene waits on by the status bar instead. Bold code is semi-bold zoomed, as painted
words are.

## 2026-12-06 · The Compass Brief says where a project stands, and an agent's summary leads it

After catch-ups on a 200-run science project and on Cellix itself, the Brief opened with a
progress heading written as commit shorthand ("Docs(reviews): Codex C106f — …") or the
latest release line, then one card per record with its hash and `.cellix/compass.jsonl` as
body text, and kinds said twice ("Plan changed: plan changed: …"). The synthesis that
existed only let an agent pick findings to show, and nothing asked for one.

- **Deterministic layer.** The headline is composed from the evidence: objective, releases
  counted with the latest in plain words (or progress counted, or commits), runs by state
  with the comparison that holds or why none does, decisions, dropped approaches and open
  questions counted. Findings group: What shipped / Progress, Decisions and trade-offs, Not
  pursued (latest two with reasons), Validation, Experiments (says why nothing is compared
  without a designated candidate). Ids, hashes and files moved behind each finding's
  **Sources (n)**. `note_title` says a note's kind once on every surface.
- **Written summary.** `cellix compass brief prompt` gives an agent the kind-adaptive
  instructions (science vs product, publication vs production), the rules and the facts by
  id; `synthesize` takes version 2 paragraphs and keeps them only when each cites existing
  facts and every number it writes is in those facts, 40–400 words, no ids in the prose.
- **When it's asked for.** The catch-up's last step (the skill's step 7); a finished
  catch-up that left none asks its agent once more; **Write summary** / **Update summary**
  on the Brief runs the default agent once per revision and stops it after. Refresh stays
  free of model turns. The revision ignores to-dos, a test's time, running runs' numbers and
  note confirmation, so routine work doesn't make a summary stale.
- **Freshness.** A stale summary keeps the paragraphs whose cited facts still read the same,
  under "Earlier summary by … · the evidence has changed since".
- The skill now documents `role`, `evaluation_protocol` and `primary_metric` in a run's
  `results.json`: without them no real project could get a baseline comparison.

Tests: `a_product_brief_tells_where_it_stands_and_groups_its_decisions`,
`a_science_brief_counts_runs_and_compares_only_what_is_comparable`,
`a_written_summary_is_checked_against_the_facts_it_cites`,
`a_request_is_kept_once_per_revision`, and App tests
`a_finished_catch_up_asks_its_agent_for_the_summary_once`,
`write_summary_on_the_brief_runs_the_agent_once_and_shows_what_it_wrote`,
`without_an_agent_the_brief_is_the_facts_and_says_a_summary_needs_one`. Tests changed:
the `since` test expected "Dropped: dropped the CRDT approach" (the bug); the Brief tests
that found a file link in a finding's body now open its Sources first. Tour scenes
`258-compass-brief-science-facts`, `259-compass-brief-summary` and
`260-compass-brief-summary-narrow` are new; 235–237 were re-shot.

The ui-expert review of those scenes found the same facts said several times, flat type and
loud controls. Fixed: the headline is hidden while a current summary is shown, *Summary* is a
heading beside *Recommendations*, finding titles are bold with "recorded" no longer repeated
on each, *Comparable results* sits at the finding-title level, summary paragraphs are a row
apart, a progress file of commit shorthand gives no empty finding, and the sidebar's standing
no longer quotes such a line. Left from that review: Sources and Select all as quiet text
buttons on their heading rows, the comparison table's file links behind one Sources, button
padding (a recommendation's sixth button wraps in 243), one filled primary per screen,
Recommendations before Findings in a narrow pane, half-row paragraph gaps and a tighter prose
line, mixed date formats, and the subtitle's "3 decisions and changes" against the headline's
2 decisions plus 1 dropped approach. These touch every Compass page or the shared button, so
they want their own change and a wider tour.

Unverified: no real model has written a summary through the new prompt yet (tests use
fixtures); how often an agent's numbers fail the check on a large project, and whether the
40-fact event cap leaves out something a summary needs, will show in use. Next: run a
catch-up on gensr and read what it writes.

## 2026-12-06 · Harness setup leaves Compass; catch-up tabs close after the summary turn

The person agreed setting up a harness belongs in the Agents tab, not Compass. Compass's sidebar
no longer offers **Adopt harness** or **Review harness proposal**; the Brief says **No harness
yet** or **Harness drafted, not approved** under its freshness line, with **Set up** or **Review**
beside it, and says nothing once one is approved. On the Brief of the project the workspace is
in, the button sets up the workspace's own harness, as the link did. Tour scene 239 now goes
through the Brief, and clears the proposal scene 240 leaves in the same folder first.

Integrating the Brief's summary follow-up with the catch-up fix: a finished catch-up asked its
agent once more for the summary, which kept its tab open again. It now closes when that turn is
over, summary or not; a summary started from the Brief's button still stops its own agent.
`compass_brief_refreshes_narrow_project_without_launching_an_agent` is four rows taller, since
the harness line pushed the recommendation it waits for out of view.

Unverified: the Brief's line on the cell tier draws the button over the words' tail in the
screen text dump (the pixel picture is right); the App test's measure keeps them apart.

## 2026-12-06 · The Project setup page

The approved plan's fourth item: setting up a harness is a page, a tab of its own as Settings
is, from the Setup and Adopt boards, in place of the terminal tab. Set up project, Adopt
harness, New Workspace's "Create it and set up a project harness" and `cellix harness offer`
open it; `cellix harness setup` stays the terminal's, unchanged, for SSH and scripts.

An existing project first picks Scan with an agent (the built-in Harness Architect, started in
the side pane as the +'s Roles start one, "reading…" while it runs) or Answer the questions
(filled from `assess`). The questions are the outcome (objective, kinds, criteria) and the
team (lead, workflow). The Review says the harness in words and changes every part in place
through `harness_setup::apply`, the typed change the terminal's numbered changes now parse
into, so the two stay one. An offered proposal shows its reasons under each choice, a guess in
the attention colour. Save draft saves a new draft or over the one read (`harness::replace`);
Approve approves through `harness_setup::activate`, which `cellix harness approve` and setup's
`activate` now call too, and with Start the lead on opens the lead as `start claude` does. An
approved harness opens read-only with Manage harness. Decisions, with the ones the boards
didn't settle (Experiments beside Publication/Production/Both, no "Saved in .cellix/roles"
line, Cancel in place of Back on a draft's Review), are in DESIGN.md, "The Project setup page".

Tests (App, on cells unless said): `a_new_project_is_set_up_on_the_page_saved_and_approved`,
`a_saved_draft_reopens_on_the_review_and_an_approved_one_only_shows`,
`an_offered_proposal_opens_on_the_review_with_its_reasons`,
`adopting_offers_both_ways_and_a_scan_starts_the_harness_architect`, `cancel_writes_nothing`,
`a_narrow_page_keeps_every_control_reachable` and `the_page_draws_on_pixels`. Approving in a
test writes under a home of the test's own (`settings::TEST_HOME`, per thread). The PTY tests
that drove the terminal setup inside Cellix now drive the page
(`pty_harness_setup_from_the_palette_saves_in_the_open_workspace`,
`pty_new_workspace_harness_previews_in_its_folder_and_can_cancel`,
`pty_adopt_harness_reopens_the_saved_contract_and_preserves_existing_work`,
`an_offered_proposal_opens_in_setup_in_the_running_cellix`). Tour scenes 230, 239, 247 and 256
now show the page, and 270–279 add each screen wide and narrow, the Review in both themes and
an offered proposal.

Unverified: a real agent running the Harness Architect through to its offer, and Start the lead
against a live broker (the page's path to `lead_start::request` is the setup's own, tested
there; the page's thread and its reply are not exercised against a broker). Next: the Agents
tab's "Set up a harness" row can open this page, and Compass's Adopt link moves to it.

## 2026-12-06 · The setup page joined with the roles and the Brief

Integrating the Project setup page with the roles work and the Compass change: approving on
the page now writes the harness's roles into `.cellix/roles` and says which (the page's
end-to-end test checks `lead.md` and `reviewer.md`); `cellix harness approve` keeps writing them
through the shared `harness_setup::activate`. The Brief's **Set up** and the Agents tab's **Set
up a harness** open the page on Adopt's first screen (a new `WorkspaceRequest::AdoptHarness`),
which the page's builder had left going to step 1 while the Compass link was moving. The Agents
tab's test now finds the page instead of a terminal setup. Tour scene 239 waits for "Answer the
questions".

## 2026-12-06 · Release 0.28.0

Roles in the Agents tab, harness-written roles, the Project setup page with the Harness
Architect, the steerable terminal setup, page and code zoom, the Brief that says where a project
stands with an agent's summary, the harness moved out of Compass, and the catch-up and nested
Cellix fixes, integrated on one branch and gated together (1491 of 1491). Unverified: a real
agent running the Harness Architect through to its offer, Start the lead against a live broker,
a real model's summary through the new prompt, and Ctrl+= / Ctrl+0 outside terminals with the
Kitty keyboard protocol. Next: the shared-component review items the agents logged above.

## 2026-12-06 · The README leads with Cellix as the place development happens

At the person's request the README no longer opens as a companion inside an agent. It opens as
an agentic development terminal: the editor, the agents beside the code, roles and a harness,
review, Compass; sections reordered to follow (Start, the side pane, agents among themselves,
the harness, then review, Compass, documents), and "Inside your agent" and "Inside Claude Code"
moved to the end. New pictures, from the tour of 0.28.0: `hero.png` (new scene `00-hero`: code
open and an agent's finished turn beside it; the agent is a script that prints a turn and says
it's scripted), `roles-and-harness.png` (14-agents-harness), `project-setup.png`
(275-setup-review), `brief.png` (259-compass-brief-summary), `task.png` (152-task-turn) and
`zoom.png` (52-paper-zoom). `agents.png`, the old start menu, is gone. The comments, source
control, to-dos and inside-Claude pictures are still from earlier releases.

CI on the 0.28.0 release commit failed on the known timing flake
`an_agent_typed_at_a_shells_prompt_is_named_by_its_conversation`; gh here can't rerun (no admin),
so this commit's CI run is the one that releases 0.28.0.

## 2026-12-06 · The Add Agent dialog's works-like choice as a list

From the person: the Edit Agent dialog, "especially Works like", should look better. Three boards
on the canvas (`AgentDialog.dc.html`: a two-column list, a menu, even chips); they picked the
list. Built as drawn: each agent a choice with a ring, its mark, its name and its program; the
picked one washed and outlined in the accent; two columns from 66 columns, one below; a line
saying what the choice gives; small labels; "on PATH" on the command; Cancel before Save. New
icons `Radio` and `RadioOn`. Test
`the_add_agent_dialog_lists_what_a_runner_works_like_and_picks_by_a_press`; tour scenes
`17c-edit-agent` (dark, light, narrow), reviewed by the ui-expert.

The ui-expert's review, fixed: columns of one width with the spare cell in the gap; the dialog
66 columns at most and a cell inside a narrow window; labels and program names smaller; "on PATH"
green, as a status; the program name in the words' colour on the picked row (3.9:1 before).
Left, as they reach every dialog or every light screen and want the whole tour: the light theme's
quiet text is nearly the words' colour (about 7:1 against 7.9:1; suggested (108,111,133)) and its
unpicked outlines as strong as a field's; dialogs share the cards' fill, so nothing dims the page
behind them, and the page's focused field keeps its ring under a dialog; labels sit nearer the
field above than their own; fields are drawn 3 px inside the list's edges; the four tile marks
are a little smaller than Claude's, Gemini's and Codex's.

Unverified: keyboard choice of the works-like agent (Tab still moves between the two fields only;
a press picks).

## 2026-12-06 · Delete in the To-do dialog

The design the user approved: a to-do that exists has a quiet red Delete (a new `Icon::Trash`,
Lucide's trash-2, and its word, no chip until pointed at) at the left end of the dialog's foot,
Cancel and Save staying at the right. Pressed, the foot asks in place, "Delete #12 for you and
every agent?" (a parent's counts its sub-tasks), with a red-edged Delete and Keep it; Keep it, Esc
or a press elsewhere puts it back. Delete goes through the same path as the list's Remove, now
shared (`App::remove_todo`: by id, read afresh from the log; the log's remove takes a parent's
sub-tasks, as before), closes the dialog and says "Deleted #12" on the status bar; one an agent
removed meanwhile is said so and nothing is removed. The foot's buttons are now Tab stops after
the priority (Cancel and Save weren't before), with the arrows along them and Enter or Space to
press; the question's default is Keep it. Narrow, Delete drops its mark then shortens to "Del",
and the question shortens from its end. Five App tests (`harness/features.json`, milestone 15),
four tour scenes (`172-todo-delete-ask`, `-ask-light`, `-ask-narrow`, `-focus`); the clicks there
are half a row up, where the foot's buttons are drawn. The ui-expert's review moved the focused
Delete's ring in to 8 px past its ink with a quiet fill inside it (it read as the outlined
Delete), and toned the question's Delete edge to 55% red. Left as the approved brief has it:
Delete rests in red (the reviewer read the board's pixels as grey and would rest it grey, red on
hover); the question's Delete stands where Cancel stood, as on the board; the narrow question says
"for everyone?". Unverified: hover pictures, and the question on a light focus.

## 2026-12-06 · Release 0.28.1

The Edit Agent dialog's works-like list (picked by the person from three boards) and Delete in the
To-do dialog (built by an agent from its board; the reviewer's points it left are in its entry
above), gated together. The two new icon sets collided on number 101: Radio and RadioOn are 101
and 102, Trash 103.

## 2026-12-06 · The "flaky" shell-agent test was a race

`an_agent_typed_at_a_shells_prompt_is_named_by_its_conversation` failed on CI's macOS runner on
two release commits in a row (0.28.0's and 0.28.1's), always at "a Terminal again": the tab read
"Terminal" but still held the agent's conversation. Cause: after Ctrl+C the tab forgets the
agent as soon as the foreground is empty, but `follow_transcripts` reads the foreground group
live (`front_pid`), and the stopped agent can lead it for a moment longer; Claude Code's record
of that pid then linked the tab again (`take_registered` → `hold_conversation`), and nothing
unlinked it, since the foreground had already been seen empty. Fixed in `take_registered`: a
shell with nothing running in front takes no registration. The dock unit test now feeds a
registration after the prompt returns and asserts the tab holds nothing; it held "conv-1"
before. Earlier notes called this test a load flake; it was this race, which a loaded runner
widens.

## 2026-12-07 · The sidebar's button on a page's tab row

Reported: with a project's Compass page in front, the button at the start of the tabs that
shows the sidebar (or hides it, in a window too narrow for the one at the views' end) wasn't
drawn and didn't work, though the pointer still named it. Cause: the pages that draw their
own tab row, Compass's (`draw_compass_tab`) and Settings' and the setup page's
(`draw_page_tab`), reserved its columns but never drew it, and their mouse handlers ran first
and took the press as one on the page. Now every tab row draws it through `draw_tabs_button`,
and a press on it is taken before any page's handler. App test
`a_project_page_keeps_the_sidebars_button_at_the_start_of_the_tabs` (wide with the sidebar
hidden, 72 columns with it shown, and Settings); tour scenes `261-compass-page-sidebar-hidden`
and `262-compass-page-narrow`, reviewed by the ui-expert with 271 and 15: the button matches
the file tab row's to the pixel. Unverified: hover and light-theme pictures of it on a page.

## 2026-12-07 · The harness moves into .cellix

The person asked why `cellix-harness.json` sat at the project's root when its draft, reasons
and roles are all in `.cellix`. The root was chosen as the place for portable, committed
content, but `.cellix/roles` is committed from `.cellix` already, so the reason no longer
set it apart. It's now `.cellix/harness.json` (`harness::FILE_NAME`); `harness::path` reads
the root's `cellix-harness.json` (`LEGACY_FILE_NAME`) while only that one exists, and
`save` or `replace` writes into `.cellix` and removes the root's. Every reader goes through
`path`. A `.cellix` that's a link is refused for writing (`harness_dir`) and for the MCP
preview (`dir_is_own`), as a link in the file's own place already was. Tests that wrote the
file directly now make `.cellix` first; the PTY screens wait for "Saved .cellix/harness.json".
Unit tests `the_harness_is_kept_in_cellix_and_one_at_the_root_moves_in_on_save` and
`a_linked_cellix_folder_is_refused`. Unverified: a real project's old root file moved by the
setup page's Save (the same `save`).

## 2026-12-07 · Manage harness is a page

The person pressed Manage harness on the approved harness's Review and landed in a terminal
prompt asking them to type `pause`, `resume`, `transfer`… They asked for it as a page; the
board (canvas `Manage.dc.html`: running, Pause asked in the foot, paused while moving the
lead) was drawn first and approved with "manage thru dialogue". It's now a step of the
Project setup page (`Step::Manage`), opened by Harness: Manage project, the Review's Manage
harness, the Brief's and the Agents tab's (all through `ManageProjectHarness`). It reads the
approved history in `harness_revisions::manage::read`: running or paused and why, the lead
and first fallback, each agent with its reported availability and last reason, and the
revision's evaluation (reviews, accepted pinned to-dos, cost, suggestions). Pause…, Resume…,
Move to … and an agent's switch each ask in the foot (question beside its mark, what it
does, a box labelled Why, Cancel and the action), and `manage::record` writes through
`run_control::record` or `leadership::record` against the revision and sequence read; an
empty reason is refused. An agent nobody reported on counts as usable, so its switch rests
on. App test `manage_harness_is_a_page_whose_changes_are_asked_in_its_foot` (open from the
Review, pause without and with a reason, resume, move the lead, mark Claude Code unavailable
by its switch, Escape, Open its review, the command). Tour scenes 254 and 255 now show the
page; 263 (Pause asked), 264 (72 columns) and 265 (moving the lead at 72) are new. The
ui-expert's review found the reason box painted half a row off its cells by the foot's lift,
"Open its review" not reading as a link, the Agents block a cell off the page's columns,
a loud question with no label on the box, and 72 columns splitting every label from its
value; all fixed and retaken. Left from the board: no Full evaluation button (the
evaluation's suggestions are listed instead), and no icons on Pause… and Move to …
(the page's buttons carry none). Unverified: the light theme, and Last change and Fallback
rows with real data in a picture (the test covers Paused's Why). The Agents tab's test
`the_harness_group_sets_one_up_or_manages_the_one_approved` asserted Manage started
`cellix harness manage` in a terminal, the behaviour this replaces; it now asserts no terminal
starts and, its harness only pretended there, that the page says there's no approved one.

## 2026-12-07 · Release 0.29.0

The person's three reports of the day, released together on their word ("update the harness
setup as a new release including manage thru dialogue and position of the file"): the
sidebar's button on a page's tab row, the harness moved into `.cellix/harness.json`, and
Manage harness as a page. README's harness section describes the page and the new file.

CI's Linux job then failed `a_window_replaces_a_broker_whose_program_an_upgrade_took` at "the
old broker ended" (Linux only, never run here; it passed on 0.28.1's CI). `route::retire`
waited for `/proc/<pid>/exe` to stop reading "(deleted)", but Linux drops that link part-way
through a process's exit, before it's a zombie, so `attach` could return while the old broker
was still ending. It now waits for `/proc/<pid>/stat` to say Z or X, or for the process to be
gone (`route::ended`). Unverified here: only CI's Linux job runs the test.

## 2026-12-08 · 0.29.0 released from the Mac, and a copied binary's start retried

GitHub Actions stopped starting runs on the 0.29.0 fix (startup_failure, "a workflow file
issue" with ci.yml unchanged; its re-run sat queued with no jobs), so on the person's word
0.29.0 was released by hand from `e89042c2`, the release workflow's steps: the CI check job
in a Linux container (OrbStack), the four builds (Mac arm64 and Intel here, Linux musl in
containers), `gh release create` with the archives, checksums and formula, the tap, and
crates.io. On Linux every test binary ran, which CI never reached on 0.29.0: 2321 passed and
all 1501 features in the ledger, the broker test the fix was for included. Three failures
were the container's: as root, the paste tests' read-only folder isn't; without an init,
`hold.rs` saw a zombie as running. The third was the test's own:
`a_folders_broker_starts_agents_after_an_upgrade_took_its_program` failed once with "Text
file busy", a Linux race in copying a binary and starting it while another test forks
(rust-lang/rust#114554); `cli` then passed three times. Both tests that start a copied
binary now go through `spawn_copied`, which retries that start for up to five seconds.
Unverified: the retry itself on Linux, which only hits the race by chance. Next: CI on main
once Actions runs again.

## 2026-12-08 · Manage harness replaces or removes the harness

The person asked for Manage harness to reset the harness and start from scratch (the agent
re-reading the project, or the questions) and to remove it completely. Its last section,
Replace or remove, asks in the foot with a required reason as its other changes do. Both
move the approval record aside into `harness-revisions/removed/` with the reason (kept, not
deleted), and delete `.cellix/harness.json`, the Architect's draft and reasons, and the roles
still exactly as an approval wrote them; a role the person edited stays. Replace then opens
setup's first screen; Remove closes the page. Compass tracking and running agents are left
alone. Tests: `manage_harness_starts_the_harness_over_from_the_first_screen`,
`manage_harness_removes_the_harness`; tour scenes 266 to 268.

The ui-expert's review of the first pictures was applied: descriptions that wrapped read as
extra rows (now one row each), labels that didn't match their buttons ("Replace or remove",
Replace…, Remove…), the asks' wording, and Remove's confirm button now in a wash of the error
colour. Open from that review: about 90 px of empty space under the foot's buttons on every
ask, Pause's included, older than this change. Unverified: the light theme and hover states,
which no tour picture shows. There is no way yet to restore a removed record.

## 2026-12-08 · The Agents tab opens without waiting on git

The person found the Agents tab too slow to open after 0.29.0. slow-frames.log had one input
that took 16.5 s, all of it in events. Opening the tab ran `refresh_agents`, whose
`worktrees()` ran `git worktree list` and then one `git status` per worktree, one after
another on the main thread. This repository has 108 worktrees, about 1.2 s warm, far longer
cold or under memory pressure. No 0.29.0 commit changed it: the list grew, by 38 worktrees
since 2 December. The listing now runs on a thread of its own through `wake::channel`, one at
a time. A refresh asked for during one, as after New Worktree or Remove Worktree, lists once
more after it, so a change the running listing missed still shows. The list already shown
stays until the new one comes, and `poll_rest` takes it in. The test of Remove Worktree now
waits for the listing before it right-clicks a row.
Test: `the_agents_tab_opens_before_its_worktrees_are_listed`; tour scenes 13, 14, 39 and 51
and the worktree menu still reach their screens. Unverified: the delay on the person's machine
after the change, since slow-frames.log has no timestamps to tie to a click. Next, if it's
still slow: count changes in the background a few worktrees at a time, and skip prunable ones.

## 2026-12-08 · Manage harness's Team opens the roles with one press

The person found starting each role by hand too much work and asked for one button over
ticked roles, each with its agent. Team, on Manage harness, lists the approved workflow's
roles (the lead first, ticked) and the other roles one can start (not ticked), with the
agent each opens in, kept in `team_agents`. Open N sessions opens the lead through the broker,
as Approve does, and the others in side-pane tabs with their role files' words; a role open
already shows running and isn't opened again. It assigns nothing: that's the next change, to
assign work from the page instead of `cellix harness native schedule`'s terminal prompt.
Built without a Claude Design board, on the person's word to build it; the ui-expert reviewed
it twice and its findings are fixed (checkboxes in place of toggle buttons, one description
column shared with Agents it can use, the lead's agent shown as Who leads shows it, a
description that doesn't fit beside its role on a line of its own). Test:
`manage_harness_opens_the_ticked_roles_with_one_press`. Unverified: the running state and
the lead started through a real broker, which no tour picture or App test shows (the test
proves the lead goes to the broker, which isn't there in a test); the light theme.

## 2026-12-08 · Work is given out from Manage harness, not a terminal prompt

The second half of the person's request: with the roles open, each stage still needed
`cellix harness native schedule` and a typed confirm. Manage harness's To assign lists the
to-dos pinned to the approved harness that nobody has, and Assign… asks in the foot which open
session takes each (the recorded lead's, or for a stage of its own the role's tab Team opened),
naming any capability the role needs; its button records the binding as the CLI does once
confirmed. It still needs the lead recorded and open (starting it from Team records it), and it
sends the worker no turn: the worker takes it from its inbox the next time it looks. The
Brief's Schedule work, which opened a terminal tab asking for confirm once a to-do, now pins
the recommendations and opens this page on them. Tests:
`manage_harness_asks_who_takes_the_work_pinned_to_it` (App), and the real binary's
`a_pinned_to_do_is_given_to_the_lead_from_manage_harness` and
`scheduling_brief_work_in_the_app_pins_it_and_opens_manage_harness`; tour scene 269. Not
covered by a test: a stage given to a separate session in a git worktree, where the scheduler
reserves checkouts, which `parallel_stage_assignments_…` covers for the CLI. Open: choosing
among several sessions that could take a stage (the page picks one by the rule above), and
whether to nudge the worker's tab when work is assigned, which the scheduler's record of
"0 additional provider turns" rules out today. The ui-expert's review of To assign was applied
(a send icon for the question, not one like a checkbox; one layout for all of Team's
descriptions; the lead's agent shown as Team shows it); left open from it: a focused button's
ring stands 30 px from the button before it where two cells are 34 px, as on every page.

## 2026-12-08 · Release 0.30.0

The person asked to push and release the day's four changes to test them: Replace and Remove
on Manage harness, the Agents tab's worktrees listed off the main thread, Team, and To assign
(with the Brief's Schedule work opening it). README already describes them. GitHub Actions
still left yesterday's CI runs queued, so the release goes out from the Mac as 0.29.0 did if
CI doesn't start.

## 2026-12-08 · The harness's lead finds the work, and is told when it's given out

The person ran the harness from Manage harness and nothing happened: the reviewer said its
inbox was empty, and the lead sat in a blank Claude Code tab, on this machine and another.
Two causes. The broker opened the lead with no first turn, by design, so it didn't know it
was the lead until someone typed; and nothing was pinned to the harness (every to-do here is
done), so there was nothing to give out. On the person's pick: the broker now opens the lead
with its role as its first turn (`roles::first_turn`: the role file's words, the person's if
changed, then "Start now: run `cellix harness native inbox`"). A lead whose inbox is empty
reads the plans, progress notes, open to-dos and contract and pins one to three pieces of
work with `cellix harness pin`; other roles wait to be told. To assign says where work comes
from while none is pinned or out ("Open the lead above; it pins work here.", or with the lead
open, "The lead pins work here; you assign it."); the page reads the harness again every two
seconds while it asks nothing, so what the lead pins shows as it's pinned; and Assign types a
note into the lead's tab, as `cellix agent send` would, so it takes the work at once (and,
for a stage of its own, hands it on and tells that session). The test
`survey_opens_one_subscription_lead_without_sending_a_model_turn` asserted the old rule and
is now `…_with_its_role_as_its_first_turn`, asserting the turn is the role and never the work;
the Codex lead's test asserts the same. Tests: those two, `a_pinned_to_do_is_given_to_the_lead_from_manage_harness`
(the fake lead now records what's typed into it),
`manage_harness_says_where_the_next_work_comes_from_and_shows_it_as_it_is_pinned`; tour
scenes 270 and 271 (nothing pinned, wide and 72 columns). The ui-expert's wording findings
were applied (lines under 60 characters, naming the button above, Team's foot and To assign
no longer saying the same thing). Left open from it: Team's foot sits a row lower when it
has a button than when it doesn't. Unverified: a real lead's first turn on a real account,
and whether what it pins is worth doing; role files written before this still say "say so and
wait", which the first turn overrides but a role started by hand from + doesn't.

## 2026-12-08 · The Brief's summary is a status

The person compared the Brief's summary with asking an agent "what is the status, where are
we against the plans, paper readiness?": the agent's answer was far more useful. The summary
could cite only Compass's facts (runs, commits, notes), had to copy numbers exactly as stored
(0.03831275552511215), and was plain paragraphs; the plan, deadlines, review rounds and
manuscript state never reached it. Version 3, which `cellix compass brief prompt` now asks
for, is laid out as the agent answered: a bottom line against the plan and deadline, a
section per deliverable, Blocking, and Next, as headings over bulleted points. Each block
cites fact ids or the project's files by path; a number may be rounded from what's cited.
Versions 1 and 2 are still accepted and shown as before. Tests:
`a_status_cites_facts_and_the_projects_files_and_rounds_their_numbers`,
`a_number_may_be_rounded_from_one_cited`,
`the_brief_shows_a_status_as_a_bottom_line_and_sections_of_points`; tour scenes 259 and 260
now show a status. Unverified: a real agent writing one for gensr, the case the person
raised; an existing project keeps its version 2 summary until the evidence moves and
Update summary is pressed. The ui-expert's review: Evidence (n) now stands a row below the
last section, so it reads as the whole status's. Left open from it, all older than this
change: "Summary", "Findings" and a section's heading look alike, so Findings can read as a
fifth section (a rule above Summary and Findings would part them); Findings' text is a size
smaller than the summary's; narrow, Recommendations falls below Findings, off the first
screen. Next: those, whether the catch-up's own summary step should read the plan files more
deliberately, and whether "Summary" should be called "Status".

## 2026-12-09 · Release 0.31.0

The person asked to release the two changes to test them on another machine: the harness's lead
given its role as its first turn and finding the work, To assign's empty state and live reread,
Assign's message to the session, and the Brief's summary as a status. README describes both.
Unverified until that test: a real lead pinning work, and a real agent writing a version 3 status.

## 2026-12-10 · Interface size

The person asked for "a size option in settings where I can increase and decrease the whole,
text, icons, etc. of Cellix, something like zoom in from the terminal but Cellix specific".
Settings' Appearance has Interface size under Row height, 80% to 150%, and the palette has
View: Larger Interface, Smaller Interface and Reset Interface Size. It's a cell of Cellix's
own, the terminal's times the size, so columns as well as rows are Cellix's now: a tile stands
so many pixels across a terminal's column (`X=`) as it already stood so many down a line, and
presses in pixels are counted in those columns. Kept machine-wide as `interface_size`.
Tests: `interface_size_is_chosen_on_appearance`, `the_palette_steps_the_interface_size`,
`searching_settings_for_zoom_finds_interface_size`, `a_saved_interface_size_is_one_offered`,
`interface_size_sizes_cellixs_own_cell`, `a_wider_column_stands_between_the_terminals_columns`;
tour scenes 280 to 285 (chosen on the page, code at 125% with a press landing on its letter,
code at 80%, a page at 125%, Settings at 90%, 150% in the light theme). term.py now places a
tile's `X=` and presses by the `.cols` width Cellix writes beside the screen's text.

The ui-expert's review found the new row itself sound (labels centred, track on the title's
middle, rows spaced as the switches are). What it raised at other sizes is how a narrower or
wider window in columns is laid out, which a larger size makes: at 125% of 120 columns the
sidebar keeps its 26 columns and its button stands at the start of the tabs, as at 72 columns
(by design: SIDEBAR_WITH_BUTTON); Settings' sections across the top are spaced by letters, not
by their words' width; Appearance leaves a part that doesn't fit whole undrawn, a band of up to
2 rows at its foot; the foot's labels give way by columns, not by free pixels ("+ New
Workspace" a bare "+" at 80% and 90%); the theme cards stop short of the page's right edge at
90%; at 80% what's under a column is left at the window's right (20 px where other sizes have
10 to 13). All left open: each also shows in a window that many columns wide at 100%.
Unverified: a real Ghostty window (the tour's terminal stands for it; whether Ghostty takes
`X=` as it takes `Y=` is untried), and kitty or WezTerm.

## 2026-12-10 · Release 0.32.0

The person asked for Interface size to be implemented, tested through the UI and released
without waiting. README and CHANGELOG describe it. Unverified until it's used in a real
Ghostty: tiles placed by `X=` (the tour's terminal stands in for it).

## 2026-12-10 · Stop and Quit keeps agents to resume

A user quit with Stop and Quit to restart his machine for an update, and next time had to
resume every agent with `claude -r`. It wasn't only the wording: Stop forgot them. Each host,
asked to stop, took its job, log and the agent's session id away with it, so the Resume a
restart offers had nothing to read. Now, before Stop and Quit stops them, each agent whose hooks
left its session id, of an agent that can be told which to resume, is put aside as a restart
leaves it (`hold::keep_to_resume`), marked as stopped by quitting: the next `cellix` in that
folder shows its tab "Stopped when you quit" with Resume, Start Fresh, Close and Resume All.
A terminal (even with an agent in it), a closed tab and a workspace closed from its tile stay
forgotten. The dialog now says "Keep Running lets Claude Code and Codex go on working while
Cellix is closed; Stop and Quit stops them now. Either way they're here next time, with their
conversations." (the ui-expert's point: "ends" read as ending the conversation, and the first
wording lost Keep Running's "here next time"). Left open from its review, as they're every
dialog's and card's, not this change's: the dialog's default is Cancel at the left where the
card's is Resume at the right; wrapped body lines a full row apart; button padding that varies
with whole cells (27 to 39 px); the dialog's and card's padding differ, heavier at the foot;
the card's Close and Start Fresh don't say what happens to the saved conversation; the card's
Resume All is the bar's "Resume 2 Sessions".
Tests: `agents_stopped_by_quitting_are_offered_back_to_resume_their_own_conversations` (PTY:
stand-in Claude Code and Codex leave their ids through the real hook, quit with Stop, Cellix
started again offers Resume All, which starts each on its own id),
`an_agent_stopped_by_quitting_says_so_and_closing_it_forgets_it`,
`names_are_listed_once_each_with_and_before_the_last`. Tour scenes 286 (the dialog) and 287
(the card, dark and light). Unverified: real Claude Code and Codex, and a workspace closed
from its tile forgetting its agents (no test reaches a held session there).

## 2026-12-10 · Assign gives out the work the lead pinned

A person on 0.30/0.31 opened his harness's seven roles with Team, and the lead pinned a to-do,
but Assign said the to-do already had an owner, so nothing was given out and no session had
anything to do ("I like the harness. I just can't assign."). The cause: the lead's role tells
it to make work with `cellix todo add`, which names the agent running it, `CELLIX_AGENT`
("Claude Code"), the to-do's owner; the scheduler took any owner but "you" or the worker
session's own name (`harness-lead-…`) as someone else holding it, and nothing can change a
to-do's owner, so every to-do a lead made was refused, from the page and from
`cellix harness native schedule` alike. Pinning gives a to-do to the harness, so the owner it
had when pinned is who made it, not who has it: `Pin::taken_by` refuses only an owner that
changed after the pin (an agent's mirrored list written again under another tab's name),
naming who took it, and finishing a leaf uses the same rule, where it would have left the
to-do open as `todo_owner_changed`. The rest was already in place in 0.31.0: Assign types a
line into the lead's tab, and `native inbox` lists the work to it; the other roles' files
say to wait to be told, and the lead's note tells it to pass separate-session work on with
`cellix agent send`. Tests: `work_the_lead_made_and_pinned_goes_to_the_session_it_is_given_to`
(fails before: "To-do already has another owner"), and the real binary's
`a_pinned_to_do_is_given_to_the_lead_from_manage_harness`, whose to-do is now made by
`cellix todo add` with `CELLIX_AGENT=Claude Code` and pinned by number, as the lead does.
Nothing on the page looks different, so no tour. Unverified: a real lead taking the work
after the note, and a stage given to a separate session after the lead made the to-do (the
same check, untested end to end). Open: the page shows nothing once work is out, so there's
no press to remind a session that sat on it.

## 2026-12-10 · Agents resumed in Terminal tabs report

A user on macOS and Ghostty opened seven Terminal tabs and resumed a conversation in each with
`claude -r`: the Agents list had only one of them, which said idle while it worked, and no tab
said which was working, idle or waiting on them. The cause: a Terminal tab's shell started with
nothing of Cellix's, so a `claude` typed there loaded Cellix's plugin only if the person had
installed it for every session (Settings, `cellix setup claude`); Cellix's own agent tabs get it
by `--plugin-dir`. With no hooks, nothing reported: the tabs only turned, as a command does, and
nothing was listed. A Terminal tab's shell now starts with the plugin in
`CLAUDE_CODE_PLUGIN_DIRS`, after the person's own folders there, unless it's installed already,
and with `CELLIX_BIN`. DESIGN says so under "An agent typed at a shell's prompt".

Tests: `pty_each_agent_resumed_at_a_terminals_prompt_is_listed_as_its_hooks_say`, the real
binary and its hosts with three Terminal tabs, a stand-in `claude` that loads plugins as Claude
Code does (`--plugin-dir`, `CLAUDE_CODE_PLUGIN_DIRS`) and runs their `hooks.json` commands
through `sh -c`, with `cellix` off the shell's PATH; it failed before the fix (no hook ran, the
list empty) and passes after. `each_of_several_agents_typed_at_shells_prompts_is_its_own_tabs`
(App test: three shells, resumed conversations, each listed and marked working, asking or done
by its own news) passed before the fix too: with hooks, routing by process already held, so it
guards that rather than reproducing the report. Also
`a_terminal_gives_claude_code_the_plugin_after_the_persons_own`. Tour scenes
`m1-agents-in-terminals` and `m1-agents-in-terminals-list`, reviewed by the ui-expert: the
marks (idle, needs you, working) and the list's rows read right. What it raised was there
before and is left open: with three agent tabs the ones behind shrink to their icon, so which
one needs you shows only in the list (keep an asking tab's name before the others when names
are cut, or name it in the bar's "An agent needs you"); a Terminal's text starts a cell left
of the tab row's icons and the list; its block cursor is a whole row tall; an agent row's
detail line sits 9 px lower under its name than other lists' details; the bell counted 2
beside "needs you (1)", the other a turn finished in front.

Unverified: a real Claude Code typed in a real Ghostty (only stand-ins ran). Why exactly one
agent was listed for the user isn't explained by this: with no hooks none should be; one of
their sessions may have had the plugin another way. If it recurs with the plugin loaded, what
the hooks send (`pid`, `session_id`) against `tcgetpgrp`'s leader is the next thing to look at.
Codex, Gemini CLI and the others typed at a prompt still report only once their hooks are
installed.

## 2026-12-10 · Side pane on the left

A user wrote that agents on the right and the editor on the left felt like writing with the
wrong hand; the owner keeps Right as the default and asked for Left as an option. Settings'
Appearance has Side pane under Interface size, Left and Right, kept machine-wide as
`side_pane`. On Left the window reads pane, sidebar (and the rail on cells), file: the sidebar
stays beside the file it opens (DESIGN.md says why). The pane's edge is its right one, a
crowded window's drawer runs from the pane to the window's right, a stacked pane goes back on
the left edge, the status notes say "left". The icons stay at the window's top right, and the
pane's own hide button stands after them in the corner (where the show button stands once it's
hidden) instead of at its row's end, as Lucide's panel-left-close and panel-left-open, so it
isn't the sidebar's panel-left beside the sidebar's own; maximized too. Inside, the pane is laid
out as on the right; a column of the frame parts the two sheets where nothing else does.
Tests (`app/side_pane_tests.rs`): `side_pane_is_chosen_on_appearance`,
`searching_settings_finds_side_pane`, `on_the_left_the_pane_comes_first_then_the_sidebar_then_the_file`
(cells), `on_the_left_with_pictures_the_frame_parts_the_sheets_and_the_buttons_mirror`,
`the_panes_edge_at_the_left_drags_from_its_right`, `the_pane_at_the_left_maximizes_and_comes_back_there`,
`presses_in_the_pane_at_the_left_reach_it`, `a_crowded_windows_drawer_stands_after_the_pane_at_the_left`,
`a_stacked_pane_goes_back_to_the_left`. Tour scenes 290 to 295 (wide, light, narrow, drawer,
maximized, hidden, sidebar hidden, Settings).

The ui-expert's review of the first pictures: the two panel-left toggles side by side (the
pane's at its row's end, the sidebar's), maximized keeping the right layout's glyph, an icon's
gap at the top right, and with a crowded window's drawer open the pane's frame column painted
in the sheet's colour (the right layout had the same 7 px strip). All four fixed as above; the
drawer's frame column is now painted in both layouts. The description now says "left or right"
as the choices stand. Left open: the frame's column between the sheets is a whole column on
the left (17 px) where the right layout's is half (8 px), since the file's sheet starts at its
first column's edge; and, already there on the right too, a program's text 7 px from the
pane's sheet edge, the narrow Settings page's section tabs unevenly spaced, and "dev-box" alone
on a 100-column status bar's second row.
Unverified: a real terminal (the tour's stands in for it), the cell tier only through the App
test, and how it merges with the Settings icon moving to the foot bar.

## 2026-12-10 · More than one row in the Explorer

The person: "Selecting multiple files folders from the tree not possible - it should be similar
to VS code." Ctrl+click puts a row in the selection or takes it out, Shift+click selects the
range from the row last pressed without Shift, and neither opens anything; a plain click and
Esc (after a press in the tree) leave one row. Every chosen row has the wash, rows side by side
joined into one shape, the focused one outlined in the accent; on cells the rows' cells take
the wash. A right click in the selection acts on all of it, outside it on that row alone (VS
Code's rule), and the menu then names how many: Delete 3 Items (one question, naming them),
Copy and Cut n Files (one paste moves them all), Copy Path and Copy Relative Path a line each.
Rename, Save to Local and Receive Files grey out for many. Tests in `app/tree_select_tests.rs`;
tour scenes 286 to 291.

The ui-expert's review: a run's ends stood 3 px from the row's edges where a lone chip's
stand 6, so the focus outline didn't fit (fixed: each row is the chip and a band joins them);
the outline was the pale focus grey in the dark theme (now the accent); the menu didn't say it
acts on several (it names how many now). Left: the menu opens at the pointer and covers part
of the selection (the menu rule everywhere); the outline is a hairline, not 2 device pixels;
the light theme's icons are faint on the wash and the dark wash is faint (both were so before).
Not done, since the tree has neither for one row: dragging rows onto a folder (Cut and Paste
move them), and Shift+Up/Down (the tree takes no keys). Unverified: Cmd+click, which most macOS
terminals keep for links and don't send; the cell tier's look in a real terminal (the tour's
terminal can't picture cells; the test reads the cells' colour).

## 2026-12-10 · Settings on the bar at the foot

The person: "Settings should be bottom right icon since it's an overarching settings among all
the workspaces." Settings left the views across the top of the sidebar (and the rail on cells)
and is a button on the bar at the foot, after the bell and before the rule and the power mark:
the sliders, the bell's size and kind of chip, named "Settings" on the row over the bar, on the
tint and in the accent while the page is open, the gear ⚙ on cells. A press opens or closes
the page in the workspace in front; the palette's Preferences: Open Settings still does. It
stands wherever the status bar does: sharing the workspaces' row, over their own row, narrow,
inside Claude Code's pane. Under 40 columns it goes with Quit (`pty_follows_a_resize` waits for
the hint "Ctrl+P open" at 30 columns, and the button's four columns cut it to "Ctrl+P ope"). The first screen has no bar and no workspace in front, so only Quit.

The views' row is seven icons now. The narrowest sidebar stays 26 columns (its lists are laid
out for 26) and those now hold the views and the Hide Sidebar button, so at 72 to 115 columns
the button ends the views' row instead of standing at the start of the tabs; it still stands
there for a drawer narrower than 26. Two tests named in the ledger described the old layout
and were changed to say what holds now, with their ledger entries:
`settings_is_lit_among_the_views_and_not_underlined` is
`settings_is_lit_at_the_foot_and_no_view_is_underlined_for_it`, and
`the_narrowest_sidebar_holds_every_view_and_its_button_starts_the_tabs` is
`the_narrowest_sidebar_holds_every_view_and_its_button`. `the_gear_opens_settings_and_they_apply_at_once`
presses the gear on the foot; `a_project_page_keeps_the_sidebars_button_at_the_start_of_the_tabs`
hides the narrow sidebar from the views' row. New tests: `settings_stand_on_the_foot_between_the_bell_and_quit`,
`settings_are_the_gear_on_the_foot_where_there_are_no_pictures`, `settings_stay_on_the_foot_of_a_narrow_window`,
`settings_stand_on_the_foot_in_one_row_and_in_two`, `the_palette_still_opens_settings`.

Tour: every scene that opens Settings presses the gear on the foot by its text
(`FOOT(SETTINGS_MARK, 0)`) rather than (23, 0). New scenes 13-settings-hover,
13-settings-hover-narrow, 147-settings-foot-workspaces and 147-settings-foot-two-rows. The
ui-expert's review found the button's chip, centring, pitch and tip sound; fixed from it: the
lit state in the light theme (the words' colour is the bar's grey there, so it's the accent
now) and the rule before the power mark, now half way between the chips either side. Left
open, none of them new with this change: Quit's tip ends 2 to 3 px from the pane's border;
Hide Sidebar's tip covers the top of the "main" chip; at 72 to 100 columns Hide Sidebar stands
at the views' pitch with no gap, so it can read as an eighth view (as Settings beside it did at
29 columns); the foot's two rows end at different right edges; New Workspace and Resume touch.
The button takes four columns of the status bar, which two tests sat at the edge of: a dragged
tab's landing words, whose cells (a column a letter, under painted words) were cut short at
150 columns while the painted words were whole: `dropping_a_tab_beside_a_pane_splits_and_moves_it`
reads the painted words there now; and
`a_running_task_turns_in_its_tab` runs at 124 columns, since at 120 the task's wait gives way
to the 81-letter message its tab brings, as waits are meant to (it fit by a column before).
13-stacked-pane fails to show WORKTREES; it hasn't been written by a tour since 16 November, so
it isn't this change's. Unverified: the gear on a real cell-tier terminal (the tests read it),
and a real Ghostty window.

## 2026-12-10 · Release 0.33.0

The person passed on a new user's notes from a week of use, with two of their own (Settings on
the foot, choosing several rows in the Explorer), and asked to release the fixes. Six agents
built them in worktrees; each branch was brought onto main with its own verify: Stop and Quit
keeps agents to resume, Assign gives out the lead's pinned work, a Terminal tab gives Claude Code
Cellix's plugin, the side pane on the left, several rows in the Explorer, Settings on the foot.
Seven scenes across them were taken together and look right. Unverified: real Claude Code in a
real Ghostty for the Terminal tab's plugin and for resuming after Stop and Quit.

## 2026-12-10 · 0.33.0's CI

CI held 0.33.0 back twice. First, CI's newer clippy refused two index loops in a test of the
Terminal tab's agents (fixed in 3f746e32). Then `pty_a_catch_up_agent_notes_with_dates_and_sources`
failed on Linux and macOS: its repository took the machine's default branch, `master` on CI's
runners, two columns longer than `main` here, and with Settings' four columns now on the bar the
message it waits for lost its last letter ("2 note"). The test now makes its repository on
`main`. Left open, for the person: in a window of about 100 columns the bar cuts a message
mid-word before the right group gives way; Compass's word or the needs-you count could go first.

## 2026-12-10 · Ctrl+- zooms out, and the bar's zoom is a button

The person: "I can zoom in with CTRL+ but CTRL- is not working; also we show the zoom level in
the bottom bar but that part should be actionable". Ctrl+- is Zoom Out now, as in VS Code and
browsers; Go Back moved to Ctrl+Alt+- (VS Code's on Linux and Windows) and Go Forward stays
Ctrl+Shift+-. Ctrl+_ stays Toggle Comment: without the Kitty protocol it's what Ctrl+/ arrives
as. The palette shows the new keys, and Settings' Keyboard page reads them off the key map. The
bar's "Zoom 125%" takes the hand, lights and has a tip; a press opens a menu over it, Reset to
100% then every step, the one shown checked, those past what the rows hold greyed with "needs
taller rows: Settings" on the first of them, and Reset shows Ctrl+0. The bar keeps where it
drew the words, since a message can move them. The ui-expert's review found the menu's panel
on the sheets' foot line (it now stops 8 px over it, a new `Menu::over`, on the chip's left
edge), the chip 6 px off centre on the words' ink, the open chip invisible in the light theme
(now the tint, as Settings'), and the note said three times naming nothing to do. Left, as not
this change's: the light theme's greyed rows are near its live ones, a menu's rule is as dark as
its border, and on the cell grid a painted menu's note is cut short at its cells (a cell-only
terminal measures it in cells, so fits). The tour clicks "Zoom 125%" eight columns into its
words: the bar's details are right-aligned by their painted widths, so their cells stand left
of the painted words.
`zoom-keys` names the renamed keymap test (`ctrl_minus_zooms_out_and_ctrl_alt_minus_goes_back`,
which asserted Ctrl+- was Go Back). Scenes `50-note-zoom-minus`, `50-note-zoom-menu` and its
light twin. Unverified: what a terminal without the Kitty protocol sends for Ctrl+- and
Ctrl+Alt+- (most send 0x1F, read as Ctrl+7, Toggle Comment; Ctrl+Alt+- may be taken by the
system on a Mac); a real Ghostty window.

## 2026-12-10 · Release 0.33.1

The person found Ctrl+- didn't zoom out and asked for the bar's zoom to be pressable with preset
sizes and a reset, then to release it without waiting. Unverified: what a terminal without the
Kitty keyboard protocol sends for Ctrl+- (likely Ctrl+_, which stays Toggle Comment there).

## 2026-12-11 · A document an agent wrote opens from its output

The person: "When I click a created local doc in the agents view even though I see the hand
cursor, it's not opening the file (its relative path)". Two causes. The hand with Ctrl came
from a check of the word's shape alone (`path_at`), so it showed over any word, while the click
needed the file to be there, read only from the project's folder: the hand promised what the
click didn't do. And a path was taken with what ended its sentence ("docs/plan.md." named no
file), and read only from the project's folder, so one an agent in a worktree named from there
was never found. Now a terminal's path is read from the folder its program is in now (the
agent's process, or the one in front of a shell; `hold::folder_of_process`, by proc_pidinfo on
a Mac and /proc on Linux), then from the folder it was started in (kept on the session, or the
held job's), then from the project's; the disk is asked each time, so a file written a moment
ago is found. A sentence's ". ; ! ?" after it are dropped, and curly quotes and `│` end it.
The hand, the click, the right-click menu and peek all ask one `session_file`. Tests:
`a_document_an_agent_wrote_opens_from_its_output` (a stand-in writes docs after it starts and
prints them after Claude Code's marks, ending a sentence, in curly quotes, with `:2`; the hand
and Ctrl+click on each, and no hand over a plain word or a missing file) and
`a_document_named_from_an_agents_own_folder_opens` (a session started in a subfolder, and one
that `cd`s after). Nothing drawn changed, so no tour scene. Unverified: whether Claude Code's
process itself changes folder when it enters a worktree (its Bash tool's `cd` doesn't move the
process; such a path is still found from the folder the tab started in or the project's, but
not from a worktree entered mid-session unless the process moved); a path Claude Code wrapped
itself onto the next row with an indent (not the terminal's soft wrap) is still read as two
words; a real Ghostty window; and that the person held Ctrl, not Cmd, which a terminal
doesn't send with a press and which Ghostty may take for its own links.

## 2026-12-11 · Release 0.33.2

The person reported that a document an agent wrote didn't open from its output though the hand
showed; the fix was released at once on their standing word. Open question for them: which key
they held (Ctrl assumed; a plain click or Cmd would be another matter).

## 2026-12-11 · A file copied in Finder and pasted over SSH

The person, over SSH in Ghostty on a Mac: "when I copy the file and paste it's pasted as its
path rather than the file itself (within Ghostty a png file copy)". What a Finder copy offers:
Ghostty's source (`macos/Sources/Helpers/Extensions/NSPasteboard+Extension.swift`) lists
`text/plain` (the escaped path), `text/uri-list` (a `file://` address) and whatever UTType maps
of the rest; a private, named pasteboard on this Mac given a file URL, its name and an icon as
`com.apple.icns`, as Finder writes them, showed the system adds `public.tiff`, so Ghostty lists
`image/tiff`, the icon (4 MB of it), and no `image/png`. kitty's Cocoa code lists `text/plain`
(the paths, a line each), `text/local-path-list` and the same. The picture's bytes never cross,
so: a file list is never read as a picture; over SSH it's read by its list. In kitty each file is
fetched by its path with the file transfer into `.cellix/pasted` and its path here pasted; in
Ghostty and elsewhere the path is pasted as before and the bar says "That's a path on your
computer: open the picture and copy it" (short enough beside an open file's details). A copied
file that's here, and any run locally, pastes as before. Tests: `clipboard` unit test of the
kinds and the list's parsing, a PTY test as Ghostty, and one in `tests/transfer.rs` as kitty,
whose simulated terminal now answers paste events over SSH and reads paths under a stand-in Mac
home. That test found an older bug: with paste events on, the OSC reader took every kitty file
transfer reply (`ESC ] 5113 ;`) for a clipboard message, since a byte was checked against both
starts afresh and both end in `;`; so in kitty 0.44.1+ Receive Files and Save to Local timed
out. A ruled-out kind now stays out (`a_transfer_message_is_the_transfers_with_paste_events_on`).
Unverified: a real Finder copy's types (not run, to leave the person's clipboard alone:
that Finder puts the icon there is from the long-known Preview "New from Clipboard" behaviour);
a real Ghostty and kitty over a real SSH link; where the paste lands if focus moves while kitty
asks to accept the file.

## 2026-12-11 · Release 0.33.3

The person's second report of the day, a Finder-copied PNG pasted over SSH as its Mac path, was
fixed as far as terminals allow and released on their standing word. Unverified: a real Finder copy
in a real Ghostty and kitty over a real SSH link.

## 2026-12-11 · A failed run isn't "needs you", and a test run is its program

The person: a workspace said "needs you" while its Claude Code was idle with background tasks,
and the Notifications row was a raw shell command they could do nothing about. Cause:
`hook::is_test_command` took any command holding a test program's words anywhere for a test run,
so an agent's tectonic build ending in a `grep` that found nothing was a failed run, and a failed
run stood under NEEDS YOU titled with its whole command. Now a test run is a command part that
starts with a test program (`hook::test_part`), a failed run is news under FINISHED (Clear
finished lets it go) and marks no tile, and it's said by its program, "cargo test failed". The
Notifications test expected a failed run under NEEDS YOU; changed with the rule, as the person
asked. Unverified: the person's own session in a real Ghostty.

## 2026-12-11 · Release 0.33.4

The false "needs you" and the raw-command notification, released at once as the person asked.

## 2026-12-12 · Desktop client and broker identity

Desktop opens just the requested project, controls appearance and leaves CLI preferences
alone. A broker checks its per-process ID on the attachment socket before promoting a
returning client. The broker and Settings regression tests passed. Windows local sessions
do not have persistent brokers. Next check a real SSH interruption and platform packages.

Desktop runs in a separate Rust package on the cell tier, with a launcher, tabs,
Spaces, profiles, terminal, text clipboard and a cross-workspace notification inbox.
System notifications use generic text. The 28 desktop checks passed with the CLI
smoke feature. Disposable SSH reattached the same held shell 100 times, rejecting
mismatched and missing brokers. An early series of Retina captures reached the
GPU guard limit. Individual captures passed with the original limit. Live WAN,
native Windows and Linux GUI behaviour, OS notification delivery and Kitty graphics
remain unverified. Next integrate the CLI changes and check release archives.

## 2026-12-12 · Manage harness changes the next role launch in Agents

Team saved its pick, but Agents and the + menu kept reading the original role file.
Both now use the installed pick and follow the approved workflow's lead when it moves.
The rendered App test changes Reviewer with a live session, checks the marks and lead
summary, reopens Agents and checks the new program and prompt. The first test draft
toggled Agents closed before its final click, so it now closes and reopens the pane.
Seven headless scenes captured. The cell PNG was blank, so I checked its text.
Next, check the change with live providers in a real terminal.

## 2026-12-12 · Interface size through 200% in a narrow Settings sheet

Settings wraps its categories and puts choices below their titles when space runs short.
Compact theme choices replace previews there. The same layout drives search, clicks and
keyboard scrolling. Code and agent terminals use the UI's base font size within a column.
Rail and footer icons follow the scaled line. The palette and saved-size tests now use the
new 200% limit. The tour covers seven sizes at two widths, plus three panes at
150% and 200% with the editor's code repeated in a stand-in terminal. Still unverified in
Ismet's own terminal. Next, check the layout there with his agent running.

## 2026-12-12 · Layouts for side pane sessions

Added draggable splits, zoom, built-in layouts and keyboard switching. Agents
puts workspaces and agents beside a grid. Named layouts keep the sizes and
optional starters. Appearance manages layouts and the default for new workspaces.
README and DESIGN cover the choices and compact fallbacks.

The original 100-column PTY case exercises the narrow window. A separate
172-column run proved that both stand-ins returned in their splits after
Stop and Quit and Resume. The Motion test needs a taller window to show the
switch below Layouts. The Review test now measures the five toolbar buttons
by their actual spans. Both keep their original interaction and fit assertions.

The seven layout ledger tests passed. Reviewed scenes 245–252 in
`target/tour-layouts`. The retakes show the centered drop label, keyboard
focus in one split, workspace selection, urgency and saved layout controls.

The lead owns integrated verification. Real mouse interaction over SSH and
physical keyboard encodings remain unverified. No push or release.

## 2026-12-12 · 0.34.0 integration

Combined layouts, adaptive scaling, harness agent changes and the Rust desktop preview.
Desktop owns workspace navigation, appearance and notifications in every embedded layout.
The desktop suite passed 28 checks on macOS and loopback SSH retained the same broker
through 100 reconnects. Cross-machine and sleep recovery, OS alert delivery and hands-on
Windows and Linux GUI checks remain for preview testing.

## 2026-12-12 · Homebrew Desktop

Generate a macOS cask from the Intel and Apple Silicon archives alongside the CLI
formula. Desktop installs as Cellix.app and leaves the standalone CLI intact.

## 2026-12-12 · Desktop installation and release checks

The first release run stopped before publishing because the Windows CLI compiled
Unix-only route types. Added a Windows CLI check to the desktop CI matrix.
The README now shows real macOS captures of the sample Orchard project, a shell
and the SSH form. The detailed instructions live in GUIDE.md.

SSH, Vitrine and Linux command connectors select the matching release on the host.
Desktop Settings includes automatic updates, a manual action and a stored opt-out.
Interactive custom commands keep their own login and launch flow. Live Vitrine,
real WAN and upgrading from a previous desktop release still need field testing.

## 2026-12-12 · 0.34.1 Desktop visual revision

Rebuilt the launcher, sidebar, connection center and quick switcher from the
visual guide. Added Global Compass for open workspaces, resizable split view,
a docked shell and mouse access to leave focus mode. The guide's illustrative
editor content is replaced by the real client. Native OS title bars remain.
Tests drive keyboard search, the narrow drawer, focus exit and real PTYs.
macOS visual review used Orchard sample data. The shell capture hit the GPU
guard once. Limited the visual-only wait to clients needing a redraw and
spaced out captures. Live remote split recovery remains unverified.

## 2026-12-12 · 0.34.2 Desktop application icon

Added the original Cellix mark in SVG and platform sizes. Reviewed the launcher
capture and the 32-pixel icon. Covered transparency and signed-resource staging.
Older standalone macOS builds need a manual download for this resource change.
The macOS Homebrew cask installs the entire bundle.

## 2026-12-12 · Graphical workspaces, machines and layouts

Desktop on Unix now presents Cellix pixel tiles and forwards pixel mouse events.
The previous text smoke test exercises the explicit cell fallback. The graphical
smoke test resizes the real CLI, opens a file by mouse and copies its contents.
The dock and editor share cell metrics. Reviewed eight layout tour scenes including
Agents, the picker, save and settings. A second native capture exceeded the shared
GPU guard once. The spaced retry completed within the same limits.

Replaced the Space controls with machine groups, folder selection and passive local
session discovery. Updated the retired Space switch and notification tests to check
keyboard selection and labels across machines, retaining legacy bookmark data.
Tested the folder picker with real directories and a local connector fixture.
Live remote browsing and Windows GUI behavior remain to be checked. ConPTY keeps
the cell fallback. Older local brokers allow explicit open without auto-reconnect.

## 2026-12-12 · Shared window bar

Moved the workspace actions into one draggable window bar. Kept native macOS
traffic lights and added Linux and Windows caption buttons and edge resizing.
Updated the focus test to click the visible exit button on each platform.
Headless clicks exercise maximize, minimize, close and Settings. Mac framebuffer
captures show the application area only. Verify native control placement,
dragging and resizing on each window manager during hands-on testing.

The live Desktop shortcut check exposed a second fallback at 96 columns. Agents
now keeps its four groups at 80 columns and up when tall enough. Added empty
group actions, a width sweep and native pair and Agents scenes. Reviewed both
after switching from the editor. An initial capture hit the shared GPU guard.
Removing redundant intermediate waits let both complete within the budget.
Fixed a race in the custom runner test fixture. It published started.args before
writing started.agent. It now publishes the marker after both values are ready.

## 2026-12-12 · Shell editing and desktop actions

Verified Option word navigation and deletion against real Bash and zsh
prompts. The embedded shell and full-screen programs have separate key
routing tests. Desktop owns the bell, settings and close controls. Verified
the editor settings shortcut against the live CLI, including cell fallback,
and reviewed the Mac editor and dock captures. Custom key bindings and
other shell line editors remain unverified.

## 2026-12-12 · Desktop controls, Vitrine and shared appearance

The window gear owns Desktop settings. Each machine has a Cellix gear,
a folder button and a close action. Desktop asks about jobs across the
selected scope and waits for each verified editor to finish its save
questions. Real PTYs confirmed both quit choices, cancellation, separate
and docked shell exit, and a live graphical dark/light/dark transition.
The original reported whole-app crash did not reproduce. The macOS
captures in the desktop guide show the actual editor and dialogs.

Vitrine prefers the interactive console. This Mac's 0.4.3 connected to
the running Linux console, with no SSH server available. Command execution
still needs a capable connector or SSH. Tested the optional keychain
helper with a synthetic one-use request. Real vault prompts and live SSH
password sign-in remain unverified. Only local external sessions are
discovered. New machine settings and close actions operate on open clients.

Updated exact palette expectations for the shared violet and slate colors
and retained the contrast checks. Corrected the resize PTY fixture to use
an isolated home and exercise both 100% and 110%. The user's 110% setting
changed the fitted row boundary at its fixed click. Three repetitions passed.
The tour now clicks the intended stopped workspace, isolates helper sockets,
opens the seeded remote file directly, locates Ask by surrounding text,
and checks visible agent actions in the short stacked pane. The Worktrees
group is below its fold. Review caught a collision between New and Resume,
a clipped long worktree preview and a separator through the layouts caption.

The tour selects the formatting grid and emoji actions by context and
scrolls to the addressed comment in the narrow dock. Retakes passed.
Added a pixel-mode gap between problem icons and line numbers and checked both
the task and TeX captures. Live multi-editor close and shell exit tests
passed. The original crash remains unconfirmed. Verify live credential
prompts and remote provisioning on a command-capable guest next.
Updated the graphical spacing test's two exact row expectations to reflect
the new gap after warning and error icons. The cell test still requires a
single space and the cell renderer keeps its original column positions.
All 563 tour scenes captured. The Compass review heading is fully painted,
but its text grid shares columns with the evidence label. The fixture now
checks the heading prefix, provenance and separate-task count together.

## 2026-12-12 · 0.34.5 — Agent panels, toolbars and saved workspaces

Explicit prompt colors and their blank padding survived theme changes.
Replaying both launch palettes now checks history, composer, dim and
indexed text, ordinary shells and colored fills. The focused tour adds
both restored panel colors. These are replay fixtures, not a live vendor
session. Changed the old top-right size assertion from 13 to 16 pt to
match Desktop. Wide controls use the same pitch and responsive hit areas.
The title stays clear of the native buttons. A saved workspace can be
removed and re-added without deleting its folder. Check persistence and
late discovery, then verify the installed package on a restored session.

The terminal button on a machine opens its shell without saving a workspace.
The same shortcut is on saved launcher rows and in machine search. The
local click test opens a real shell twice, checks reuse and exits with the
original tab still selected. Remote tests inspect profile routing without
contacting a server. A multi-window capture reached the shared GPU guard
limit after three scenes. The guard saw no GPU reset. Check remaining
windows separately with the original budget and allow resources to drain.
All nine targeted tour scenes reviewed, including the two new panel
replays. Individual Mac captures passed at the original limits. Desktop
tests passed (81 including CLI smoke). The resize smoke test failed once
on the settings shortcut and passed on subsequent runs. The visual check
uses the app framebuffer, which omits native traffic lights.
A subsequent machine capture hit the GPU budget during startup. The final
action row is covered by a headless paint test at 396, 680 and 1080 points.
All 82 Desktop checks passed. The old selected-icon test counted transparent
parts of the icon box as ink. Widened the highlight for the larger glyph
and retained the 8 px horizontal and 3 px vertical minimums against the
actual painted strokes, with an explicit nonempty assertion.

## 2026-12-12 · Desktop views and Vitrine workspace launch

Global Compass uses one connected editor per machine and its tracked projects,
timeline, briefs and Manage actions. Notifications gained cards and an empty
state. Repeat the action or use Escape to return. Reviewed four Compass tour
scenes and both inbox captures. The resize smoke check sometimes sent the
settings shortcut before the client repainted. It now also checks the right
toolbar after each resize and keeps the panel size steady for the shortcut.

Vitrine workspace launch defaults to home for old blank bookmarks. A console-only
guest needs an explicit Start Cellix click at an empty signed-in shell prompt.
The installer starts the editor after updating. Folder discovery and unattended
recovery still need command execution. All 85 Desktop checks including CLI smoke
passed. Verified the update and reuse with a simulated Linux archive and shell.
The live guest reported console only. Its interactive session was left alone.
Next verify console launch on an available guest with the published archive.

Linux and Windows CI exposed a Mac-only position assumption in the Desktop
dismissal test. Find the gear by its shape in the right half of the title bar
and run the full click and Escape sequence for all three window layouts.
The 85 Desktop checks including the revised test pass locally.

## 2026-12-12 · Command+Backspace in Desktop

Forward the Mac shortcut as Ctrl+U to embedded Cellix and terminal programs.
The 79 Desktop checks passed, including clearing a pending command in Bash
and zsh and preserving the suffix in a Desktop text field. The shortcut
follows the receiving program's Ctrl+U binding. Physical keyboard input and
remote shell customizations remain unverified. Include in the next release.

## 2026-12-12 · Recover an attached local workspace

A real PTY handoff kept taking input after the original terminal hung up.
Killing the test folder's broker separately produced exit 78. Desktop now offers
Reopen folder for missing or changed local sessions, clears the discovery ID
on that action and keeps ordinary retries pinned. The CLI smoke test clicked
the banner and reached a live editor. Checked the Compass and connection rows
in native screenshots. The exact Ghostty freeze remains unconfirmed. Earlier
verification hit a missing profiler file in the blinking caret test and a
subsequent run passed unchanged. Next, finish Vitrine console launch.

## 2026-12-12 · Vitrine workspace launch

At an integrated shell's fresh prompt, automatically launch the workspace
after sign-in. Plain text, replayed prompts and terminal-only connections
do not trigger a launch. The simulated console PTY test covers login,
startup and receiving a live inbox. No live guest or SSH login was used.
Next, separate saving machines from opening workspaces.

## 2026-12-12 · Keep machine registration independent of workspace state

New machine now persists a transport and optional machine name without a
workspace. Folder selection supplies the workspace title. Tested adding
Workstation for Vitrine guest Linux, reloading and removal. Compass lists
machines before editors report status. Reproduced a dismissal leaving the
embedded layer visible after resize. Desktop repeats an unacknowledged
hide and cancels that retry on reopen. A two-editor smoke test reopened
Compass while the second reconnected. Reviewed native screenshots.
Next, check the remote CLI and discover running sessions on registration.

## 2026-12-12 · Check new machines and discover their running workspaces

Adding or selecting a saved machine checks the exact CLI, installs a verified
build when necessary, then lists live brokers without opening a workspace.
The list is in memory and opening a row uses its reported identity. The real
CLI PTY tests cover standalone and embedded editors. Local fixtures exercised
missing and old CLI versions, cached reuse, a failed checksum and discovery
through a connector. Reviewed the machine status screen. Live guest access
and remote logins are unverified. Console-only guests still need sign-in at
workspace launch. Next, preserve agent slots and tighten the layout header.

## 2026-12-12 · Keep selected agent layouts when a session ends

The Agents header groups Files, Changes, the optional filename and Layouts
by their visible widths. The icon shares the sidebar's centered hover chip.
Changing layouts also clears editor completions that could eat the first
click. Closing an agent or letting it exit keeps the selected layout and its
empty panes, including the last one. Manual splits in the single strip still
close with their last tab. The workspace test now clicks the displayed Files
label because its old fixed column is empty space. The focused tests cover
closing and restarting from an empty slot, saved dividers, narrow windows
and header clicks. Next, check the launcher icon at small sizes.

## 2026-12-12 · Keep the icon rim inside the launcher outline

Made the vector tile square with matched corner curves and inset the bevel.
Regenerated macOS, Windows and Linux assets. Checked the decoded macOS
sizes beside Chess and added a test for equal padding around the opaque
tile. Live launcher effects on other systems remain unverified. Next, release.

## 2026-12-12 · 0.34.6 — Machines, session recovery and agent layouts

Prepared matching CLI and Desktop versions. All nine layout scenes and the
packaged icon were reviewed. Desktop smoke tests passed, including a lost
local broker and a second visit to Compass. No live sign-in on a remote
guest or forced close of a user's Ghostty window was attempted. Next,
verify the release build and check the Homebrew installation.

The release notes now link Desktop and CLI downloads for every build,
including Windows. The ten generated filenames match the archive matrix
from 0.34.5. The versioned CLI and Desktop checks passed locally.

## 2026-12-12 · Choose a folder in the signed-in guest

Vitrine now uses the guest Cellix folder palette on the same console through
sign-in, completion, creation and opening. Cancelling leaves the machine saved
without a workspace. The old transport test assumed SSH won for an interactive
workspace when both channels were up. It now checks console preference for
interactive opens and retains SSH coverage for pinned reconnects and discovery.
A missing release download reports the requested version. Local and connector
pickers support Tab and explicit creation. Checked five tour scenes and four
Desktop screens. PTY and Desktop tests covered live folders, creation, cancel
and an unavailable download. The guest transport was simulated. Next, verify
the published Linux downloads and the Homebrew installation.

## 2026-12-13 · Save separate Vitrine console and SSH logins

Desktop offers a guest username and password in Keychain for Vitrine,
with a separate SSH username and password for fallback. The console checks
the guest ID and offers each field at its own prompt. Tested the forms,
guest replacement, explicit clicks in both terminal and workspace PTYs,
manual input, legacy SSH entries and forgetting logins. Reviewed four
Desktop screens and corrected the sign-in status and field alignment.
The tests used a mock vault and a simulated guest. Next, check a fresh
sign-in with the real guest and macOS Keychain.

## 2026-12-13 · Find local agents when starting Desktop from Finder

Reproduced the empty Agents list with a system-only PATH. Desktop now adds
user and Homebrew tool directories on macOS for local opens, reattachments
and shells. The same visual check then showed Codex, Claude Code and a
custom runner. An isolated PTY test reattached to a running agent after a
terminal hangup and started another from a fresh Desktop workspace. The
test used stand-ins. Next, check a real conversation after reopening Desktop.

## 2026-12-13 · Open multiple workspaces over one Vitrine console

Desktop now keeps the signed-in connection and starts a guest PTY per
picker, editor and shell. A busy external console gets a specific message.
The guarded Desktop suite used the 0.34.6 CLI with a simulated guest and
verified two live folders, picker cancellation, duplicate selection, shell
exit, dock location and resize, and reattachment while the second editor
responded. The helper uses guest Python 3. Next, check a real Vitrine Linux
guest with SSH disabled, including suspend and resume.

## 2026-12-13 · Gap above the Cellix client in Desktop

A local Cellix workspace's top row touched the bottom line of Desktop's top bar. Desktop now
leaves 8 px above the client's grid (`client_area`), filled with the grid's own first-cell
background so light, dark and custom themes blend. Rows, pixel size and mouse mapping all use
the shrunk rect. Looked at the dark `cellix` and light `exit` scenes. Left, right and bottom
edges unchanged. Unverified: custom themes by eye. Desktop's clippy has two older
`chunks_exact` lints unrelated to this.

## 2026-12-13 · Taller Desktop top bar

The selected bell's highlight filled the bar's full height. The bar is now 36 points on every
platform (was 32 on macOS) and action tiles are 24 high, so a highlight keeps 6 points above
and below, and the unread dot lies inside the bar. A test covers both. AppKit's traffic lights
stay 16 points down, 2 above the bar's new centre; eframe has no way to move them. Looked at
workspace (light and dark), notifications, launcher.

## 2026-12-13 · Dragging a divider in Desktop keeps up with the pointer

Cause: a macOS pty hands over about 1 KB per read, so one full Cellix frame
(300 KB for a resize or a divider move in pixel mode) is some 300 messages, and
Desktop took 32 messages a frame. A frame therefore took about 10 UI frames to
arrive, Cellix sat blocked writing it, and slow-frames.log showed `present`
at 100 to 200 ms with draw at 0. Measured with the packaged CLI through
`Terminal` at 1400 by 800 points, release build: 303 reads averaging 1021 bytes,
13 UI frames (about 215 ms) to take in one resize, now 3 frames (about 50 ms).
Decoding and painting were not the cost: 46 full-width tiles feed in 3 ms.
Fix: the UI takes in output for up to 8 ms a frame instead of 32 messages, and
the reader queue holds 1024 messages instead of 64. Test:
`one_tick_takes_in_a_whole_frame_of_small_reads` counts ticks, not time.
Unverified: a real hand drag in the packaged app, and GPU texture upload for
tiles, which the headless runs skip.

## 2026-12-13 · Resume a lost Codex on its own conversation

Investigated a Codex lost while moving a Ghostty workspace into Desktop.
The person remembers quitting Ghostty normally and choosing to stop
background work. The logs show Ghostty's exit at 12:27:09 as the trigger.
The Dock logged "Calling force quit" and "Did force quit" for Ghostty.
6 ms earlier, Codex's server got a shutdown signal while still connected
to the TUI. Then the TUI and Codex's updater ended, and Cellix's host with
them. A Cellix Stop signals only the agent's process group, and would have
cut the TUI off before any server signal. The live updater runs in its
own session and group, where a Cellix Stop can't reach. A normal Ghostty
quit on 12 December at 15:52:45 shows the same pattern, so Ghostty's exit
signals what it started. How it reaches detached processes is unverified:
a probe app killed three ways left its children alone. Codex had no
session id because Cellix's Codex plugin isn't installed, so Start Again
ran a blank `codex`. Cellix now finds the conversation in Codex's records:
the person's latest in the folder, written while the tab ran and begun
before it stopped, one per tab. Resume then runs `codex resume <id>`.

The stuck "Reconnecting to server" was on Codex's side. Its server
entered "graceful restart drain" on that signal and rejected new turns
until the old turn finished. The new TUI reached it on the same socket.

Quitting a terminal's Cellix while Desktop shows the same workspace now
says "Cellix Desktop is also showing this workspace". The first choice,
Close Here Only, leaves the agents running there; Stop Everywhere stays
on offer. The broker counts attached windows and Desktop's says it is
Desktop as it attaches. PTY tests cover that quit, Desktop joining a
terminal's Codex, and resuming it after its host is killed. Two Codex tabs
in one folder can be matched the wrong way round. Next, decide whether
hosts should start outside the terminal app's process family.

## 2026-12-13 · A lead that doesn't start, and asks that time out unseen

From a report on a remote Linux machine: Start harness failed for the lead but
opened the Codex reviewer; the lead started by hand couldn't get reviews to it;
its ask to start a helper timed out after 90 s unseen. Team's Open now starts the
lead first and opens the other roles only once it has. A failure is said under
the button, with the cause in plain words and the next step
(`lead_start::explain`: the credential variable set, by name; a sign-in that
isn't a subscription; the program not on the PATH), and the same button retries,
superseding a check that never finished. Who leads is recorded before the model
pin check, and a lead opened from the lead's role counts as the lead in Team and
in Assign. The lead's first turn says a review reaches the reviewer through To
assign, not by message. A consent ask now outlives its call: the agent hears at
90 s that it's still asked, the card, Notifications and needs-you marks stay,
asking again is the same card, and a late answer is typed into the agent that
asked. Tests: `a_lead_that_does_not_start_leaves_the_other_roles_unopened`,
`an_ask_unanswered_past_its_wait_stays_and_can_be_allowed_later` and the PTY
`a_lead_that_failed_to_start_is_retried_and_its_review_reaches_the_reviewer`.
Unverified: the remote machine's actual lead error and Cellix version. Next,
match the user's error text to `explain` once they send it.

## 2026-12-13 · Every quit asks Stop or Keep Running, and Keep Running reopens

On macOS, Cmd+Q, the app menu's Quit and the Dock's Quit end the process through
`-[NSApplication terminate:]`. winit 0.30's delegate has no
`applicationShouldTerminate:`, so AppKit closed the windows itself and exited:
eframe saw no `close_requested` and the dialog never showed (read from winit's
`app_state.rs` and `menu.rs`). Desktop now adds that method to winit's delegate
(`desktop/src/quit.rs`), holds the quit back and asks as the close button does,
raising the window first. Logout, restart and shutdown (the Apple event's
reason is not plain `quit`) are deferred, not blocked: editors are asked to keep
running and the system gets its answer when they reply. Before, quitting with
Keep Running emptied the saved workspaces, so a relaunch started fresh. Now a
Keep Running quit of the window keeps them saved with their session tokens and
the next launch reopens them attached, once. Keep Running is also offered when
nothing is busy but a session is held by its host, and a dialog with no jobs
says so. Tests cover the quit path reaching the dialog, a system quit that
needs no person, and (with cli-smoke) a real Cellix kept, then reattached by a
fresh Desktop with the same session. Unverified: a real Cmd+Q, Dock Quit and
logout in the packaged app. Next, try them by hand.

## 2026-12-13 · A logout never waits on a silent client; the quit dialog reviewed

A system quit (logout, restart, shutdown) now waits at most 3 seconds for each
editor, then counts a silent or lost one as kept, since its session is hosted
outside Desktop, and lets the termination go on. Only an editor refusing over
unsaved files stops it. A test drives a client that never answers. Rendered
the quit and close dialog in 16 `quit-{scope}-{jobs|nokeep|idle|idlekeep}-{light|dark}`
scenes (visual.rs). Text, buttons and air were fine; shortened the Keep Running
line so it no longer leaves "ends them." alone on a third line. Real logout is
still unverified.

## 2026-12-13 · Merge fixes for Desktop

Merging the divider-drag fix onto the shared Vitrine console left Desktop not
building: the shared console's branch of `tick` still counted reads by index,
and the drag test reached `output` on a session that is now an enum. The
shared console now drains on the same 8 ms budget as a direct PTY. The pixel
test `desktop_pixels_render_resize_and_copy_the_file_opened_by_mouse` was
wrong after the 8 px gap above a Cellix client: it clicked a fixed spot meant
for a 600 px grid, while the gap left the grid 592 px, so Cellix's layout and
the file row moved. It now keeps its grid at 600 px and hands the click the
same shrunk rect `show` does. `harness/x verify` doesn't build Desktop; run
its tests with `--features cli-smoke` after a merge that touches it.

## 2026-12-13 · Agent pane header buttons stand from the right end

In the agent layout the + in a pane header was a text label placed 8 columns from
the end, so an empty pane left a gap where the maximize icon only shows with a
session. The + and the maximize icon are now three-column cells counted from the
row's right end: an empty pane's + takes the last place, a pane with a session
has + then the icon. They draw as the side pane's tab row does (larger plus sign,
hover chip, 16 px icon, same chip) and one function places both for drawing, the
overflow marker and clicks. App test
`agent_pane_plus_stands_at_the_right_end_and_starts_a_session` checks positions
and clicks in both cases. Unverified: pictures in a real terminal beyond the tour
scenes. Next, none.

## 2026-12-13 · Agent layout in a narrow window

At about 96 columns the left list took 40% and four panes of 26 columns wrapped
every few words. The list now shrinks to 30% of the window, never under 26 columns
(`App::agents_rail`). Where two panes would each have under 60 columns
(`PANE_LEAST`) the groups stand in one column, one above another, keeping their
numbers; dividers don't drag there. Each pane's program is drawn, sized and
mouse-mapped one column in from the border at both sides (`program_rect`), so its
rules and prompt keep clear of it. The strip cuts the tab short of the + instead
of touching it. The black triangle at the window's corner is not painted by
Cellix: the narrow tour pictures show nothing there, so it is probably the
terminal's own window corner. Tests: three in `app/layouts.rs`; new tour scenes
`253-layout-agents-narrow` and `-light`. Unverified: a real terminal at 1670 px.

## 2026-12-13 · Review of the narrow agent layout

The design review found a regression and several problems; fixed. Stacking now
needs two columns under 40 each (`PANE_LEAST` 40), so 150 columns keeps the grid.
The cell tier's list no longer overwrites names (state words need 28 columns of
list; "by what needs you" gives way before the title). The status bar keeps the
whole needs-you message (drops waits, line count, indent, encoding; "1 needs you"
last). The gap down is the gap across, the sheet taking back the extra of a row. A
lone tab has no "|", an unfocused pane's tab no grey line, an idle agent shows its
dot, the pane's + and icon end where the header's layouts icon does, the list's
quiet words keep 4.5 to 1. The program's inset is the side pane's. Not done: a gap
under the header row above the top panes, which needs the strip's paint lowered
with the sheet. New tour scenes 254 (long name, 150 columns light and dark) and 255
(empty pane under a session, light and dark).

## 2026-12-13 · Validate and Polish on replies

## 2026-12-13 · Validate and Polish on replies, and undo for comment actions

A reply of the reviewer's had neither action: the buttons lived on a comment's
card only, and a reply drew a row only while it was an unposted remote draft.
Now every reply of theirs, on a page, a remote doc, code review or a paper,
shows Validate and Polish in one row under its words, with the same boxes and
Use This and Keep Mine. The agent is told the thread before the reply and keeps
its stance. Use This changes the reply's words as Edit's Save does. A posted
remote reply keeps Validate alone and says why: no tool here edits a posted
reply, so Polish is for drafts. Other people's replies have neither.

Comment actions that lose something (Dismiss and Keep on a suggestion, Resolve,
Reopen, Delete on a comment or reply, Edit's Save, Use This, Keep Mine,
Validate's Dismiss, Resolve Addressed) are now undoable: a row at the top of the
Comments pane and the status bar say what happened, Undo or Ctrl+Z puts it back
exactly, newest first, twenty deep. Ctrl+Z is the comments' only until a key or
press goes to the document. Nothing in these reaches a remote doc's service, so
there is nothing to reverse there. Accept and Reject of a change are edits to
the document and use its own undo. Checked tour scenes r4, r6, r9, r10 and
50-comments in dark and light. Unverified: code-review and paper formats are
covered by the shared thread code, with tests on a page and a remote doc only.

## 2026-12-13 · Start hosts and brokers apart from the terminal app

Looked for how Ghostty's quit reached detached hosts. `launchctl print
pid/<pid>` shows every Cellix process, broker, hosts and agents, in the
starting app's launchd job and resource coalition, setsid or not. The 12
December quit sent Codex's detached daemon a catchable signal in the same
millisecond as LaunchServices' "exited including subordinate processes"
for Ghostty. On 13 December a Dock Force Quit ended Codex's updater, but
the daemon it had started drained and ran on. No stand-in reproduced the
kill: a Cocoa probe app quit normally, SIGKILLed, `launchctl kill`ed or
booted out, a plain launchd job booted out while running or after, and a
`login` session ending all left a setsid'd child alive. Running the real
Ghostty was refused in this session. So the coalition is the remaining
link, not a proven cause.

Hosts and the broker now start through `apart.rs`. On macOS each is a
launchd job of its own in the GUI domain, from a property list deleted
once loaded, with the starter's environment and open-file limits. It
unloads its job as it ends; a sweep unloads ones killed first. Without a
GUI domain it falls back to setsid. On Linux, with lingering on and a
user systemd reachable, each runs in a `systemd-run --user --scope`;
otherwise setsid, which survives logout unless KillUserProcesses is on,
and then nothing does. `CELLIX_APART` forces a way. Windows is unchanged.
Tests: the held program's and the broker's coalitions are their own jobs,
not the test's, and the jobs go on Stop and on the broker's end (fails
with `CELLIX_APART=session`). The Linux choice has unit tests only; no
OrbStack machine with systemd was run. Unverified: a real Ghostty Quit
with an agent running, Desktop's Keep Running then Quit, an SSH logout on
the remote Linux machine, and macOS privacy prompts for `cellix` in
protected folders.

## 2026-12-13 · 0.35.0 — One console per machine, agents apart from their terminal, quit and comment fixes

Integrated on one branch from the day's worktrees: Codex's shared Vitrine
console, the Desktop top bar and gap, the drag fix, Codex resume and Close
Here Only, Desktop's quit dialog on every macOS quit with Keep Running
reattaching, the harness lead-first start and lasting start asks, the agent
layout's buttons and narrow reflow, Validate and Polish on replies, undo for
comment actions, and hosts and brokers in launchd jobs of their own. Desktop's
suite (122 tests, cli-smoke) and verify (1578 features) passed on the release
tree. Unverified by hand: a real Ghostty Cmd+Q and Force Quit with an agent
running, Desktop's Cmd+Q and Dock Quit in the packaged app, a real Vitrine
guest without SSH, an SSH logout on Linux with and without lingering, and the
harness start on the remote machine. Next, those checks on the installed
release.

## 2026-12-13 · Desktop notice rows share one banner

The offered-copy, warning, Find, interactive-session and remote-login rows above the
terminal sat flush under the top bar with no margin. They now share one banner frame
(panel fill, 1 px line, 9 px corners, 10/8 px inner margin, 10 px inset from the pane
edges, buttons 28 px tall with centred words). BANNER_GAP is 8 px above the first row,
between rows and below the last; a Cellix client keeps its 8 px CLIENT_GAP instead of
adding a second. Test `notice_rows_keep_eight_pixels_from_the_bar_and_the_grid` covers
plain terminal and client. Scenes `notices-{shell,cellix}-{light,dark}` were read in
light and dark. Unverified: Find and remote-login rows by eye. Next: none.

## 2026-12-13 · Browser socket taken back

terminal-browser's socket path is one per folder, and the newest window binds
over it. When that window closed it removed the file, and an older window on
the folder still held the socket open with no file: terminal-browser said
nothing was listening. A window now looks for its file once a second from its
poll (one `symlink_metadata`, no connection) and rebinds when nothing is
there; another window's file is left. Tests: a unit test of the check and
rebind, and a PTY test with two real windows (the second closes, the first
answers `hello` again). Stale sockets: the tests' Cellix windows put their
`cellix-<uid>` sockets in the person's own `$TMPDIR` (one test run leaves
them, and a killed window can't remove its own), so `harness/x test` and
`check` now give each run a `TMPDIR` of its own under its cache, removed at
the end. Sockets already in the person's folder are theirs to clear. Unverified: Ghostty with Cellix Desktop.

## 2026-12-13 · 0.35.1 — Browser socket taken back, Desktop notice frames

Two fixes from the person's use of 0.34.6 and 0.35.0: a window takes its
terminal-browser socket back when a newer window on the folder closes, and
Desktop's notice rows share one framed banner with 8 px gaps. Test runs now
keep their sockets in their own TMPDIR. Unverified: the real Ghostty plus
Desktop case on one folder.

## 2026-12-13 · Desktop: no "choose an application" dialog before the first notification

After the person started a harness, macOS asked them to choose an application,
then asked whether Cellix may send notifications. The first agent alert while
Desktop wasn't focused went through notify-rust, which on macOS looks up an
app called "use_default" with AppleScript when none is named, and macOS
answers that with a "Where is use_default?" dialog. Desktop now names its own
bundle, `com.quill27f.cellix` as packaged, once before the first notification.
The permission prompt that follows is macOS's own, asked once; Settings'
"System notifications for agent activity" turns them off. Test: the bundle
named matches the packaging script's Info.plist. Unverified: a real first
notification from the installed app (the dialog only shows once per app).

## 2026-12-13 · Desktop: Clear finished on Notifications, as the terminal has

Desktop's Notifications kept every finished turn and update under Updates and
Earlier after Mark all as read, while the terminal's Notifications has Clear
finished. Desktop now has Clear finished beside Mark all as read: it dismisses
every row but a current request that needs the person, and a cleared row
stays cleared when the next snapshot repeats it. Test: a unit test of the
alert centre (an earlier row and an update cleared, the ask kept, nothing
back after another sync). Unverified: the button in the packaged app.

## 2026-12-13 · Needs-you counted once, and notifications that say what's asked (to-dos 65, 28, 63)

Every count of what needs the person now reads one list, each workspace's inbox: the status
bar's "An agent needs you (n)", the Agents icon's dot, the workspace's tile, the bell and the
Notifications tab. `App::square_asks` keeps the inbox's asks square with the agents' news and
the tabs' marks on every poll (an ask for each asking agent or tab, none for one that went on,
ended or closed), and what was heard since is counted as it will be noted. The bell and the tab
show `inbox::count`: how many need the person while any does, else how much news. Compass's
NEEDS YOU says the bar's number, every tracked project's, with the other projects' as one row
that opens All projects, and a note whose event wasn't read counts nowhere. A × on an ask keeps
it out until that ask is over. What's asked is said: a notification that only says "needs your
permission" is told with the call the transcript ends on that no result follows ("Claude Code
asks to run cargo publish"); a row of an agent's question says Go to Tab and brings forward the
very tab that asked; Cellix's own ask to start another agent has Allow and Deny on its row; a
burst of the terminal's notifications leads with the ask and counts the rest. Desktop's
notification says a workspace on this Mac's ask, and stays general for a remote one. Tests:
`needs_you_counts_agree_everywhere`, `compass_counts_what_needs_you_as_the_bar_does`,
`a_vague_permission_says_what_it_asks_from_the_transcript`,
`the_card_in_front_is_answered_from_notifications`, the notifier's burst test, Desktop's
`a_local_ask_is_said_and_a_remote_one_is_not`. Unverified: a real Claude Code permission
prompt's transcript at the moment its notification comes, Desktop's banner on a real Mac, and a
click on an OS notification: neither the terminal's OSC notifications nor Desktop's say where a
click goes, so a click there still only brings the window forward. Next: Desktop's rows could go
to the exact tab, which needs a way for Desktop to ask the client to attend one item.

## 2026-12-13 · A waiting agent says so in its tab and its pane; the hint fits its key (to-do 64)

An agent's tab's tip says Running, Needs you, Done or Failed first; Failed is a turn the API or an
error cut short, until the agent goes on. A word on the tab itself was tried, after the name in the
context's room, and broke the tab's approved spacing (four pane-tab tests: the spinner half a cell
after the name, the × not moving between states, the row's fit): left for the person to place.
The context's percentage on the cell tier was never drawn (its stop was its start); it is now. While the agent in front asks, a line on the
attention wash stands on its terminal's first row, as the Find bar does: "Claude Code is asking to
run cargo publish". The first start's hint is "Ctrl+` back to the file · typing goes to Claude
Code", its key first so a short bar cuts the name and never the key. Test: `a_waiting_agent_says_so_in_its_tab_and_its_pane`,
`the_asking_line_says_what_is_asked`. Unverified: the tip by eye. Next: the person's call on
a word on every tab.

## 2026-12-13 · Usage per agent and a warning before compaction (to-do 27)

The Agents list has a USAGE section: each agent's context percentage and what its session took in
and gave out, orange with "compacts soon" from 80%, and "This project" adding them up with more
than one. As an agent's context passes 80%, Notifications warns once that it will compact soon
(news, not needs you), gone when it's under again; Claude Code's PreCompact hook (`cellix hook
compact`, new in the plugin's hooks.json) says it's compacting as it starts. Tests:
`usage_shows_per_agent_and_a_compaction_is_warned_of`, `compacting_is_told_as_it_starts`.
Not done: quota left in a plan's window, since no agent writes it anywhere Cellix can read; and
Codex and Gemini have no transcript meter here, so their rows aren't under USAGE. Unverified: a
real Claude Code PreCompact. Next: a quota source if Claude Code exposes one.

## 2026-12-13 · Agent audit trail (to-do 29)

Agents' hooks log, with the agent and the name Cellix knows it by, each file a tool call that
worked changed (Edit, MultiEdit, Write, NotebookEdit, Gemini's write_file and replace, a patch's
files) and the commit a `git commit` it ran made, as `change` events in `.cellix/tasks.jsonl`
(`tasks::trail`). Blame adds "committed by Claude Code (pricing page)" or, for a line not
committed yet, "changed by …"; the Timeline names the agent beside each commit it made. Tests:
`an_agents_changes_and_commits_are_logged_for_the_audit_trail`,
`blame_names_the_agent_that_made_the_change`, `the_trail_says_who_changed_a_file_and_made_a_commit`.
Not done: Compass's map and Source Control's graph don't show it yet. Unverified: Codex's real
apply_patch hook input (written from its documented shape). Next: the agent in Compass's events
and on Source Control's commit rows.

## 2026-12-13 · Cellix framed evenly in Desktop, notices that say what they're about

The person's 0.35.1 screenshots: no gap between Desktop's sidebar and Cellix's explorer, 8 pt
over it, a lighter band under Cellix's status bar, "New machine" off the status row, and a
full-width copy banner holding two buttons and no words. Causes: `client_area` only moved the
top; the gap's colour came from the grid's first cell, which in pixel mode is the terminal's
default ground (#22242b), not Cellix's frame (#17191e); what whole rows left over showed that
same ground under the last row.

Scheme, after the way Ghostty pads a window and VS Code's banners read:
- Desktop keeps the client 8 pt (`CLIENT_GAP`) off its top and sides, in Desktop's own content
  ground, which is Cellix's frame in both themes, so it reads as window padding. Sides also
  split what whole columns leave over (`client_margin`); everything starts on a whole point.
- What whole rows leave over (under 18 pt) goes under the grid, below Cellix's status row,
  where the frame has no edge (`client_spare`). Putting it on top made the top gap 8 to 26 pt,
  which the ui-expert rejected. A client's grid is now exactly its cells, so the terminal's
  ground never shows round it.
- The sidebar's foot ("New machine") stands 4 pt over its margin plus the same spare, worked
  out from the window height and font, so its baseline is level with Cellix's status row at
  Cellix's default row height (measured level in the `cellix` scene) and doesn't jump between
  pages.
- Notices: words first, then actions at the right end (`notice`), the first of two a filled
  primary; 24 pt buttons (the bar's tile height), 16 pt padding so the words start over
  Cellix's icons, sides over the grid's left edge and Cellix's sheet edge (6 pt inside the
  grid, `CELLIX_SHEET_INSET`), each on a whole point. The copy notice says who asked and
  what: "Cellix asked to copy “cd ~/dev/orchard” to this computer's clipboard" (a shell's
  says "A program in this terminal"), first line, 40 characters, control characters dropped.
  The custom-command notice says what it's for.

Tests: `client_grid_keeps_even_sides_and_its_status_row_level_with_the_sidebar_foot`,
`a_clipboard_notice_says_who_asked_and_what`, `notice_rows_keep_eight_pixels_and_line_up_with_the_grid`
(sides and words-before-actions too), `the_sidebar_foot_stands_level_with_a_client_status_row`;
the cli-smoke render test now clicks and checks inside the margin. Desktop isn't built by
verify, so these aren't in features.json, as with Desktop's earlier changes. Scenes looked at
before and after: cellix, notices-cellix-{dark,light}, notices-shell-dark, dock, exit; the
ui-expert reviewed twice.

Left, with reasons: the spare under the status row is up to 18 pt of empty frame. Removing it
needs Cellix to take Desktop's leftover as padding and stand its foot in it (as it does for
Ghostty's `Bleed`), reported on each resize; scaling Desktop's cell instead would blur Cellix's
1:1 tiles. While a notice shows, the client is shorter than the sidebar reckons, so the status
row and "New machine" can be up to a row apart. Cellix's own row fitting moves its status row
a few points with height. The sidebar's rule over its foot can come within 10 px of a sheet's
bottom edge. Dismiss keeps Desktop's plain button (faint border in light), and notices have no
icon. Unverified: custom themes, other row heights and Interface sizes, Windows (text mode).

## 2026-12-14 · Cellix's rows take what Desktop's pane leaves at its foot

After the even frame, up to 18 pt of empty frame (25 pt in the scene) lay under Cellix's
status row in Desktop: what whole lines left over, plus the 8 pt margin. Desktop now tells
Cellix the pane's height in the PTY's pixel size, in the 16 by 36 lattice Cellix draws in
(`pixel_height` = the pane down to `CLIENT_FOOT`, 4 pt over its foot; `pixel_width` = its
columns). Cellix, inside Desktop with pixels, reads it on every poll (`desktop_under`: what's
past the lines, under two lines, nothing from a Desktop that reported points), fits its own
rows into the lines and that (`fitted_in`), counts its rows in them, and lets its last tile
run into it (`Bleed` with that padding, as Ghostty's padding is used). Its foot stands evenly
in what the rows leave (`drops` now counts what lines and padding leave together, so rows
that already reach into the padding aren't given it twice). Desktop paints tiles and takes
presses down to that line. Tiles stay 1:1; the cell isn't scaled.

Result in the `cellix` scene: the status words stand 11 pt under the sheets and 15.5 pt
(baseline) over the window's foot, where there was 33 pt; Desktop's own margin there is
4 pt, and the status row's own air does the rest. The sidebar's foot row now stands on an
8 pt margin (`SIDEBAR_FOOT`), and the two baselines are level within 1 to 2 px in the
cellix, notices (dark and light) and exit scenes, with or without notices, since the
status row no longer moves with the leftover. The earlier sidebar lift by the spare is gone.
The cli-smoke test's press moved to the middle of the first file row (96 pt), which is in
it for any row from 48 to 64 px: fitting rows to the pane gave 57 px rows there.

Tests: `in_desktop_rows_take_what_is_left_under_the_last_line` (cellix),
`rows_that_reach_into_the_padding_leave_the_foot_only_what_is_left` (cellix-term), both in
features.json; Desktop's `notice_rows_keep_eight_pixels_and_line_up_with_the_grid` checks
the reported pixel size. Before: scratchpad `after3`; after: `after5` (cellix, notices
dark and light, dock, exit). Unverified: an older Cellix behind a new Desktop (it ignores
the pixel size, so the leftover stays empty, as in 0.35.1's layout) and a new Cellix behind
an older Desktop (points, so nothing taken); SSH and Vitrine passing the pixel size on;
other row heights and Interface sizes; the sidebar's rule over its foot still stands about
13 px from the editor sheet's bottom edge across the divider.

## 2026-12-13 · First run, icon names, agent input, narrow pages, VS Code import

To-dos 69, 70, 73, 74 and 76, in one change since they share `app.rs`.

The welcome page has a Get started walkthrough whose steps are buttons (open a folder, start an
agent, comment, set up a harness, track in Compass), a one-press Start row for each agent found
on the machine, and Import VS Code Settings where VS Code's folder exists (palette: Preferences:
Import VS Code Settings and Keybindings). An empty folder's Explorer says so and offers New
Document and Start an Agent. The layouts button has its own icon, the bar's Workspaces, Compass and
bell icons are named under the pointer, and the Agents tab's How it works shows with agents listed
too (at the foot). Pages (Review, Settings, Project setup, Compass) lay out compact under 90
columns. A file pressed in the Explorer and dropped on an agent's tab or screen is typed to it as
`@path`, and messages sent while an agent works show as Queued chips over its screen.

Changed tests, because the requirement changed: `a_project_page_keeps_the_sidebars_button_at_the_start_of_the_tabs`
now checks the 72-column page has no sidebar and runs its hide-and-show steps at 92 columns; the
two agents-panel tests expect How it works with agents listed or docked; two layouts tests look for the
new layouts glyph; the Kiro and Copilot/Cursor PTY tests skip the welcome page's own "Start ..." row when they pick the agent to click. Not done: the other icon-only controls without a tip (the sidebar and pane headers
beyond those listed) were not audited one by one; the queued chips come from the keys Cellix saw typed,
so a message typed in a terminal Cellix does not host is not shown, and chips cannot be cancelled;
dropping a picture from outside the terminal still arrives as a pasted path. Unverified: the tour and
ui-expert review of the new surfaces, real VS Code folders on Windows, dragging in a real terminal.
Next: run `TOUR_ONLY` on the welcome, agents and narrow scenes and have ui-expert look.

## 2026-12-13 · PRODUCT-REVIEW to-do P0 races checked

Both P0 rows (the row menu's stale index, Save overwriting an agent's rename) were already fixed in
the code with a test each; `docs/PRODUCT-REVIEW.md` now says so and names the tests. Nothing else
needed fixing. Not tested separately: a restart between two writes, which a new to-do no longer has
(its description is part of one log line). To-do 44.

## 2026-12-13 · Research scoreboard: target, published, production, and a bar that moved

To-dos #50, #51 and #54, for "are we able to beat them". `compass::scoreboard` (new) reads
`runs/targets.json` and sets, per metric, dataset and protocol, the best finished run of the
project's own against the target, the best published row and production, with the gap to each,
the runs' trend, and a run still going as live, never the best. Production is a reference row
of its own kind (`"kind": "production"`), or a run measured here (`"role": "production"`), and
the row's first sentence says whether the best run beats it. A newer paper past the row the
target was set against, or added since the target or the best run, flags "The bar moved" in the
attention colour; a scout check over 60 days old says the rows may be behind. Rows without a
dataset and protocol are left out and counted. The model for the paper check, the scout's
suggestions and the ledger lands here too (pure functions over the files, unit-tested), shown
by the commits after. Tests: the Research view's scoreboard, production's verdict both ways,
the bar moved and the stale check, and the model's own. Unverified: a real project with many datasets (the board keeps twelve rows). Next: the paper
check.

## 2026-12-13 · Paper-worthiness check

To-do #52. Research's "Paper-worthy?" checks the files on the deciding rows (primary targets,
else the runs' primary metrics): past the best published row, the seeds asked for in
`runs/targets.json` (3), a 95% t-interval for the difference that excludes zero (paired by seed
with a baseline run where every seed has one, else against the bar's number, and it says
which), ahead on two datasets, an ablation, and the deciding run's config with its commit or
command. The verdict lists what's missing: "Not yet: 1 more seed on Beauty and one more
dataset." The Brief gains a Scoreboard finding with each row's lead verdict, a moved bar and
what a paper still needs. Tests: the view's checklist, the interval, the Brief's finding.
Unverified: the wording on a project that passes every point. Next: the literature scout.

## 2026-12-13 · Literature scout and experiment ledger

To-dos #53 and #55. Scout the literature (Try next's button) starts the person's default agent
in the side pane with the skill's new "Scouting the literature": read the papers' tables, add
comparable rows to `runs/reference.json` with source, link and `added`, and write
`runs/suggestions.json`. Cellix reads no web page. A suggestion carries no numbers: its
reported number is its reference row's, and Compass works out what that would beat and the gain
over your best. Plan a run makes it a to-do naming the paper and what it should beat, its
description asking the run for `"idea": "<id>"`; a second press doesn't plan it twice. Ideas
tried lists each suggestion and each idea a run names, with its runs and whether it held,
measured from the results files or as the run records it (`outcome`). The catch-up's prompt now
ends at the next `###`, so it doesn't run into the scouting steps. Tests: plan a run, the scout
started with a stand-in agent whose files fill Try next, the prompt, the ledger. The tour's lumen
is now on Amazon Beauty with a target, production and a suggestion: scenes 300-302 are new, and
the research scenes scroll past the new sections to the table; they were read, and the ui-expert's
review led to marks before the verdicts, rules between metrics and a spaced checklist. Unverified: a
real agent's scouting run (its search quality and whether it keeps to comparable tables).
Next: live numbers from remote runs.

## 2026-12-13 · Live numbers from runs training elsewhere

To-do #56. A run with `runs/<name>/remote.json` is copied here by Compass's own thread, at most
every two minutes, while it isn't finished: over SSH (`{"ssh": host, "path": folder}`, the
person's SSH config, `BatchMode`, one connection printing the results and the history past what's
here), or from SageMaker (`{"sagemaker": job, "region", "s3"}` through their `aws` CLI:
`describe-training-job` for state, times and final metrics; the trainer's S3 `results.json` and
`history.jsonl` for numbers as it goes). Only whole new history lines are appended; a remote
history that doesn't continue the copy is left alone and said. Each pull is kept in
`.cellix/compass-remote.json` and shown under the live number ("Copied from gpu-box 2 min
ago"). Tests use stand-in `ssh` and `aws` programs that leave a mark. Unverified: a real SSH
machine and a real SageMaker job; SageMaker's own mid-run metrics live in CloudWatch, which this
doesn't read, so without S3 a job shows its state until it ends. Next: the lead's review.

## 2026-12-13 · One name for the Default agent

Settings › Integrations said the Default agent answers Ask, Polish and Validate, while
Compass used the same choice for its summaries and catch-ups and never named it. The row
now says "Answers Ask, Polish, Validate and Compass.", the Brief offers a summary from
"Claude Code, your Default agent", and the catch-up card says "Your Default agent reads the
history". GUIDE and DESIGN call it the Default agent throughout. Test:
`the_default_agent_has_one_name_in_settings_and_compass`. Unverified: nothing beyond the
words. Next: none.

## 2026-12-13 · Brief recommendations as rows: a box, one button and More

A recommendation had six equal buttons (Select, Request work, Defer, Ignore, Discuss, Hide
details), and Defer and Ignore did the same thing. Now it's a list row: a box before its
title picks it for the bar above, one main button (Request work, Schedule work, Restore or
Open To-do) and More, which opens Not now, Not useful, Discuss, a line saying which is
which, and the details. Not now hides it for seven days and then it's back by itself
(`DEFER_DAYS`); Not useful hides it until its evidence changes. While the sidebar shows this
project's Compass, the Brief leaves out what its cards already ask (the open decision, a
note, the catch-up's notes) and the page's Catch up button while the catch-up card is up;
Select all picks only what's shown. Tests: `a_recommendation_row_is_a_box_one_button_and_more`,
`not_now_comes_back_after_a_week_and_not_useful_stays_out`; three Brief tests follow the new
words. Unverified: a deferred recommendation coming back after a real week. Next: none.

## 2026-12-13 · Compass keeps its summary current, within a cap the person sets

The summary was written only on a catch-up or when the person pressed Update summary, so
they still asked agents for the status. Settings › Integrations has Compass summaries under
the Default agent: Off (the default), 1, 3 or 6 a day. On, the window keeps the summary of
its tracked project current: once the evidence revision has moved past the saved summary
and stood still for five minutes, the Default agent is asked once for that revision, and
stopped once it saved one. Only a project with a summary already; a revision already asked
for is never asked again; the day's cap counts `brief_request` lines marked `auto` in the
project's log, so windows share it. Under the summary a quiet line says which way it's kept
("Updated when you ask." / "Kept current by itself as work lands, up to 3 times a day.")
with a link to the setting, and over the Brief a line says what changed since the person
last looked. Test: `the_summary_keeps_itself_current_within_the_days_cap`. Unverified: a
real agent writing the automatic summary, and the cost over a working day. Next: refresh a
tracked project that isn't open in any window (today only the window's own project is kept
current).

## 2026-12-13 · Ask Compass

A field at the top of the Brief ("Where are we on…? Why did we…?") with Ask, and Compass:
Ask about this project in the palette. A question is kept in the project's log and the
Default agent starts in the side pane told to run `cellix compass ask --question <id>`,
which gives the question, the Brief's facts (releases, runs, decisions, notes), the
decisions linked to files, the rules and how to submit. `cellix compass answer` keeps an
answer only when each point cites facts or the project's files, has no ids or paths in its
words, and every number in it is in what it cites; otherwise it says why, so the agent can
fix it. The Brief shows the two newest questions with their answers as points, who wrote
them and when, and Sources. Agents in a tracked project are told at SessionStart, and in
the skill, to run `cellix compass ask` when the person asks them for status or a why.
Compass: Why is this file like this? asks it about the file in front. Tests:
`ask_compass_answers_on_the_brief_with_its_sources`,
`compass_ask_keeps_the_question_and_only_a_cited_answer`,
`an_answer_cites_the_projects_facts_and_files_and_refuses_a_number_not_in_them`.
Unverified: a real agent answering end to end (the tests use a stand-in that saves the
answer as an agent would). Next: older questions beyond the newest two.

## 2026-12-13 · Decisions noted where they're made

In a tracked project, a plan the person approves in Cellix's plan review and their answer to
Claude Code's AskUserQuestion now become decision notes waiting for their yes, written by the
hooks, so "why" exists without anyone writing DECISIONS.md. A plan's note is its first
heading with the paragraph under Context, Why, Goal or the like as its reason; an answer's
is the question's header and the answer, with the chosen option's description. The note
keeps the agent's session, and what that session changes next is linked to it (`link`
lines): each file an Edit or Write writes, and each commit made after the decision with its
files. The sidebar's card says "Your answer" or "A plan you approved"; the map's detail
lists Changed and Commits; `cellix compass why <file>` lists the decisions whose work
changed a file, and Ask Compass's prompt carries those links. Tests:
`a_hook_notes_the_persons_answer_and_links_the_work_after_it`,
`an_approved_plan_is_noted_by_its_title_and_its_reason`,
`a_decision_noted_from_your_answer_says_so_and_what_it_changed`. Unverified: the plan path
end to end (it needs a window approving a plan; the note it writes goes through the same
code as answers), Claude Code's real PostToolUse payload for AskUserQuestion (the test uses
`tool_response.answers` keyed by the question, as documented), and Codex's and Gemini's
questions, which aren't captured. Next: those agents' question tools.

## 2026-12-13 · Review: Keep and Discard, with Undo (to-do #67)

A working-tree hunk in Review says Keep (filled) and Discard (quiet), where Accept and Reject
didn't say that Accept stages, nor let a rejected hunk back. Keep stages and says "Kept: staged
for the next commit". Discard asks why, as Reject did, then leaves a one-row card over the
cards, "Discarded “…” in <file>", with Undo; Undo or Ctrl+Z in Review writes the file back and
takes the note for the agent away, only while the file is as the discard left it. An agent's
proposed edit keeps Accept and Reject. Test `a_discarded_hunk_comes_back_with_undo`; scenes 13,
35 and 36 wait for Discard. Unverified: the Undo row by eye in a real terminal. Next: #66.

## 2026-12-13 · Comment cards: one Send, the rest under ⋯ (to-do #66)

The reviewer's own card on a project page had eight equal buttons. It now has one filled button,
"Send to Claude Code" (the agent it goes to by name, "Send to Agent" with none, which offers
one), then Reply and Resolve, and a ⋯ with Validate, Polish, Copy, Edit, Delete and Make a
To-do; the ⋯ is a quiet button in the words' colour, and Send is quiet once sent, while the card
waits on the answer. The waiting hint names the same Send. The kinds' pills show only kinds with comments.
Remote-doc cards keep their decks (37 tests describe them). Validate and Polish keep their names:
"Check" would read as Check My Review. Tests `a_cards_buttons_say_what_the_palette_calls_them`
(rewritten for this) and a deck unit test. Unverified: the card in a real terminal. Next: #20.

## 2026-12-13 · Undo one agent turn's own writing (to-do #20)

Undo Turn put the whole tree back to the turn's checkpoint, taking later turns with it. It now
takes back what that turn wrote, from its checkpoint to the next (`history::undo_turn`): a file
untouched since goes back as it was, one changed since has the turn's change taken out with git's
three-way file merge, and one whose later changes touch the same lines is left and named. It
checkpoints first, so it can be undone. The step's menu keeps Undo From Here, the whole-tree
rewind, with its warning about other agents' turns. Tests `undo_turn_takes_back_only_what_that_turn_wrote`
and `undoing_one_turn_keeps_what_came_after`. Unverified: binary files and renames, which are
left untouched when changed since. Next: #19.

## 2026-12-13 · A reviewer pass before commit or push, one press (to-do #19)

Source Control's buttons have Review after Commit, and the palette Git: Review Before Commit or
Push. It starts the Reviewer role on what's staged (`git diff --cached`), else every change
since the last commit, else the commits not pushed yet, in the agent last picked in Review
with… (kept as `review_agent`), else the first installed; with none it drops Review with…'s
menu. Findings land as suggestions, as Review with…'s do. Test
`one_press_beside_commit_reviews_what_is_staged`. Unverified: the unpushed range against a real
remote, and the button in a narrow sidebar, where it drops before Push. Next: #16.

## 2026-12-13 · What waits on your review (to-do #16)

Review's list starts with TO REVIEW and a count: each agent turn since the last commit that
changed a file and hasn't been read, oldest first, "Codex · Bound the queue" with its file count.
A press opens that turn's changes and logs it `reviewed` in the task log; Review Turn on the Task
page does too, and a commit clears what came before it. Agent: Review Waiting Turns opens the
oldest, and the side pane's + offers "Review 3 Waiting Turns First" while three or more wait.
Built on the task log rather than a new list; Notifications (another agent's) still gathers
finished turns across workspaces, and its rows don't yet open a turn's diff. Not done: a count
across machines, and on the bar. Tests in reviewer.rs and tasks.rs. Next: #18.

## 2026-12-13 · Several agents' changes reviewed together (to-do #18)

Once more than one agent changed things since the last commit, Review's CHANGES becomes MORE
THAN ONE AGENT (attention colour, files two or more changed), then a heading per agent with its
own files, then NOT IN AN AGENT'S TURN. A shared file has a row over its cards naming who changed
it. Who changed what comes from the task log's turn spans (`tasks::authors`); agents working at
the same moment share spans, so a file can go to the one that prompted last. Tests in reviewer.rs
and tasks.rs. Unverified: a long agent name in a narrow list (it's cut at the list's edge). Next: #17.

## 2026-12-13 · Proof of work beside the diff (to-do #17)

`cellix evidence <file> [what it shows]` copies a test log or screenshot under `.cellix/evidence`
(ignored by git) and logs it under `CELLIX_AGENT` for the turn under way. Review lists EVIDENCE
after TESTS: a turn's own beside that turn's changes, or all since the last commit, with who
attached it; a press opens it. The cellix-agents skill tells agents to attach proof before
handing back. Not done: Cellix taking browser screenshots itself, and the Task page showing
evidence on a turn. Tests: a CLI test, an App test and a unit test.

With it, the ui-expert's review of Review's list: a row of air over every heading but the first,
CHANGES kept over the agents' groups, which are sub-headings a column in (the shared one with a
dot of the attention colour, no longer a whole heading in it), the queue's count at the row's
end, a waiting turn's words before its agent, and the shared-file row a tinted strip with a bar
and the words in the words' colour. The #16 and #18 tests changed with it. Unverified: these by
eye in a real terminal (seen in `harness/x snapshot` pictures only). Next: the lead's integration.

## 2026-12-13 · To assign in the order work was made, and Assign's answer where it was pressed

The person, in adpilot: the lead pinned #1 (merge M8.6) and #2 (build M8.7, which
needs #1), said "Assign #1 first", and Assign "did nothing". The harness record
shows #2 bound to the lead three minutes after that answer, and #1 never bound.
To assign listed pins in their id order (`History::pins` is a BTreeMap), so #2's
id, `2e550b04f0`, stood above #1's, `ff6f8ec83c0`, and the top row gave out #2,
which the lead wouldn't start before #1. #1 then couldn't go out beside it: the
revision allows one at a time, the scheduler refused with "project native
concurrency conflict", and that was said in red at the page's top while the press
was at To assign. To assign now lists work by the to-do's number and shows it
("#1 Merge…"); what an Assign came to, given out or refused, is said under its
rows and the question in the foot goes, scrolled into view (the PTY test's short
window first showed the press doing nothing at all: the note was laid below the
last row shown); and a refusal for work already out names
it and says to tell the lead in its tab instead ("Not assigned: #1 “…” is out,
and this harness takes no more at once.").

And the given-out work has to start: the person said assigning a to-do must have
the session start on it right away. Assign types a note into the lead's tab, but
a message waits while the person types in that tab (in the screenshot they were
writing to the lead), and one still waiting after 120 s was dropped with nobody
told. The note now says to start on it now, waits up to ten minutes, and its
answer is heard: under To assign, "Told harness-lead-… to start on it.", or that
telling it didn't reach it, why, and to tell it in its tab to run `cellix harness
native inbox`. Tests:
`to_assign_lists_work_as_it_was_made_and_says_under_it_what_assign_came_to`
(App, with adpilot's ids); the PTY
`a_pinned_to_do_is_given_to_the_lead_from_manage_harness` now sees the lead told
to start and the page say so, then pins a second to-do and sees the refusal; tour
scene 297 shows the note. In adpilot, `cellix harness native reconcile
2e550b04f0 "assigned before #1"` lets #2 go. Unverified: the tell that doesn't
reach the tab (no test types into the tab for ten minutes), and Desktop's pixel
view of the note.

## 2026-12-13 · Harness work starts two ways: typed to the lead, or a to-do assigned

The person: "Why it depends on tasks? … we said explicitly that they should not
depend on tasks", and then "if I want a task to be covered I can assign it
explicitly or I can prompt the lead to work on it". Since 8 December the lead,
finding its inbox empty, pinned work and waited for the person to assign it; in
adpilot it said "Assign #1 first … once one reaches my inbox, I'll start" and sat.

What others do (read 13 December 2026):
- Claude Code agent teams: the person describes the work in natural language to
  the lead, which spawns teammates and writes the shared task list itself; the
  list is coordination, not the trigger (https://code.claude.com/docs/en/agent-teams).
  Subagents are delegated from the prompt, no list (https://code.claude.com/docs/en/sub-agents).
- Codex orchestrates subagents from the prompt or AGENTS.md, with no board
  (https://learn.chatgpt.com/docs/agent-configuration/subagents).
- OpenAI Agents SDK: the user's message goes to a triage agent, which hands off
  (https://openai.github.io/openai-agents-python/handoffs/).
- AutoGen Magentic-One: the orchestrator takes the user's task and keeps its own
  task and progress ledgers
  (https://microsoft.github.io/autogen/stable/user-guide/agentchat-user-guide/magentic-one.html).
- Task-first, the minority: Vibe Kanban (issues, then workspaces; sunsetting,
  https://github.com/BloopAI/vibe-kanban) and CrewAI (tasks defined in the crew,
  a manager for the hierarchical process, https://docs.crewai.com/en/learn/hierarchical-process).
  claude-squad has no lead: each session is prompted by the person
  (https://github.com/smtg-ai/claude-squad). Conductor's page says nothing on
  orchestration (https://www.conductor.build/), not checked further.
So a prompt to the lead, which delegates, is the common start, and a board is the
lead's tracking. Cellix differs in opening the roles itself from Team, which the
person asked for.

Now: the lead's role says both ways, to start on either at once; typed work needs
no to-do and comes from what the person says or, left to it, the plans, progress
notes and open to-dos; it hands the other roles parts with `cellix agent send`,
`wait` and `read`, the reviewer reviewing what it changes; to-dos are optional, for
tracking and for the person to assign. Its first turn: start on what's in its
inbox, else say where the project stands and ask what to work on, typed or
assigned. The other roles take work the lead sends, the person types or the
harness assigns, and answer by message, reversing 13 December's "never by
message". Role files approval wrote with the old words stay on disk; what the
lead's first turn and the roles Team opens are told has them replaced
(`roles::prompt_first`), and a file the person changed is told the new words after
its own. Team says "Opens the lead first.", or
with the lead open "Tell the lead what to do in its tab, or assign a to-do below.";
To assign with nothing pinned says "None pinned yet. You or the lead pin to-dos to
assign here." Consent and approval steps are unchanged. Tests:
`a_harness_starts_from_a_prompt_to_the_lead_or_an_assigned_to_do`,
`a_role_written_before_is_told_how_work_starts_now`, and updated
`each_role_says_its_stages_and_how_to_take_work`,
`manage_harness_says_where_the_next_work_comes_from_and_shows_it_as_it_is_pinned`,
`survey_opens_one_subscription_lead_with_its_role_as_its_first_turn`. Unverified:
a real lead and reviewer on a real account taking a typed request and handing the
review over by message; a harness role started from the Agents tab or + (not
Team) still gets its file's old words; the Team line for a running lead has no
test (the broker's lead tab isn't in App tests) and is seen only in the tour if a
scene has one.

Two points from a usability walk folded in (to-dos #59 and part of #60): Work's
State, and the tag beside the title, come from the sessions, not the record alone:
"Not started: open the lead", "Starting the lead…", "Lead failed to start" (in the
error's colour), "Working on #1" from the work given out and not reported, "Paused
by you", and "Running" only with the lead open and nothing out. And Assign speaks
of tabs as the person knows them: "Give “…” to the Project lead tab?", "Gave “…” to
the Project lead tab. Told it to start.", or "…, but couldn't tell it to start. Tell
it in the Project lead tab.", a role's tab by its role ("the Tester tab"), never
the broker's `harness-lead-ed7a41364c1b`, and in one short line with no CLI text
or team error (the ui-expert found the three-line red note unreadable). Team's
line beside Open is "Opens the lead first.", short enough not to wrap at 72
columns. Tests: `manage_harness_is_a_page_whose_changes_are_asked_in_its_foot`
and `manage_harness_says_where_the_next_work_comes_from_and_shows_it_as_it_is_pinned`
(Not started), `a_lead_that_does_not_start_leaves_the_other_roles_unopened` (Lead
failed), the PTY `a_pinned_to_do_is_given_to_the_lead_from_manage_harness` (the
Tester tab, Working on #1). Left of #60 for its own change: revision hashes,
"not reported", "pinned to-dos", internal codes and "harness inbox" elsewhere on the
page. Not done: the walk's point that work the lead pins for itself should go to
it without an Assign round-trip; that changes what To assign lists and the
assign-work-the-lead-pinned feature, and with the lead now told to start typed work
at once it is less pressing; to-do #62's "after #1" needs a dependency between
to-dos that the to-do list doesn't hold yet.
The ui-expert's review of scenes 254 to 297: the Assign note and Team's wrap are
fixed as above. Left open, older than this change: at 72 columns a To assign title
is cut short beside the agent's name and the button; Pause… stands beside "Not
started" with nothing running; the title's tag repeats the State row; the foot's
focused button has a ring Pause's doesn't. To-do #61's "Now" block is the place for
the first three. Next: #60's remaining plain words, then #58, #61, #71, #75.

## 2026-12-13 · Plain words in the harness (to-do #60)

A usability walk listed what Manage harness said that the person couldn't use:
"approved at revision ada24c52c130", "not reported", "pinned to-dos",
"(native_output_unavailable)", "harness stage: review", and "harness inbox" in the
Assign question. Now: "Single lead · approved today" (or a date; from the
revision's first coordination record, made as approval records who leads; with
none, just "approved"); the approved Review says "Approved. Change it in Manage
harness."; an agent nobody reported on is "availability unknown"; How it's going
says "Done 0 of 1"; a failed lead start gives no probe code; Assign's question
ends "The Tester tab is told to start on it."; a role approval writes describes
itself as "does the harness's review". The tab names came with the previous
change. Test: `manage_harness_says_things_in_plain_words`, and the updated
`lead_start` explain test. Unverified: Desktop's pixel view. Left: the revision
hash still shows in the CLI and the Review's own details, where it identifies the
record. A role file written before is no longer "as approval wrote it", so
Remove keeps it as the person's (true since the previous change too). Next:
#62, #71, #75, #61, #58.

## 2026-12-13 · To assign puts work after what it waits on (to-do #62)

In adpilot the lead said #2 needed #1 only in words, and #2 went out first.
Work can now say what it waits on: `cellix harness pin N REV --after M` records
each to-do on the pin (the dependencies a Brief recommendation already carried),
and the scheduler already refuses it until each is accepted. To assign lists it
after what it waits on, marked "#1 Build … · after #2", and its Assign… says
"#1 waits on #2, not done yet. Assign that first, or tell the lead in its tab."
in place of asking. The lead's role says to add `--after` when one to-do needs
another. Numbers on the rows came with the first change. Test:
`to_assign_puts_work_after_what_it_waits_on_and_refuses_it_until_then`.
Unverified: a real lead using `--after`. Not done: a way to say what work waits on
from the page itself; it comes from the lead or the CLI.

## 2026-12-13 · GUIDE: the harness in six steps first (to-do #75)

From a new folder to the first work given out took about 12 presses and 13
concepts, and the guide's harness section was mostly CLI with sequence and
revision ids. It now opens with six steps on Cellix's own pages: open the folder,
say what it's for, choose the team, review and approve, open the team, and start
the work either way (tell the lead, or assign a to-do). The rest of the section
is reference, the CLI included. Docs only: no feature or test. Not done: the
reference below is still in its old order; moving the CLI parts after every
screen's description is a larger rewrite.

## 2026-12-14 · Setup says which agent "Same as lead" is (to-do #71, part)

The Review's role choices said "As lead" without saying which agent that is. They
now say "Same as lead (Claude Code)", or "Same as lead" while Cellix is to pick
the lead; where a role's work and its choices no longer fit on one row, the work
goes under its name rather than be cut to a word. In a narrow page it stays "As
lead": the long words stacked the choices one to a row. The ui-expert's review: in the
wide Review the Reviewer's work now sits under its name while the Project lead's stays
beside it, and the Reviewer's choices start further right than the page's other
choices; one layout for every role (work under the name, choices at the value
column) is left for a pass on the whole section. Test:
`a_new_project_is_set_up_on_the_page_saved_and_approved`. Not done, and why:
"Recommended (Claude Code)" for the lead, since which agent Recommended becomes is
settled only when the lead starts (the one signed in), so naming one at setup
could be wrong; the resolved path in New Workspace, since a full path at the
row's end cut the row's own words short in a narrow palette, and it needs its own
place (the input's hint, say) and a design pass; git and harness as two
checkboxes, which the palette's rows don't have.

## 2026-12-14 · Manage harness offers Retry when the lead failed

After a lead that didn't start, State offered "Pause…" and the message said "press
Open again", a button nobody had. State's button is now a filled Retry (the same
press as Open: it starts the lead, then the other ticked roles), Pause is
replaced by it while the lead's start is failed, and the message says "then press Retry."
Not changed, on checking: scene 297's "Working on #1" with Project lead unticked is
true, because the scene unticks the lead and gives the to-do to the Tester tab, and
Team ticks what is open. The `<cellix>...</cellix>` in the Codex pane is Cellix's
own marker around messages it types to an agent (documented in the cellix-agents
skill), so a real agent's pane shows it too. Test:
`a_lead_that_does_not_start_leaves_the_other_roles_unopened`.

## 2026-12-14 · Open stays quiet while the lead's start has failed

The ui-expert found Retry and "Open 2 sessions" both filled over a failed start. Team's
Open button is now quiet then, so Retry is the page's one filled action. Test:
`a_lead_that_does_not_start_leaves_the_other_roles_unopened` (button words' colour
differs from Retry's and matches a quiet button's).

## 2026-12-14 · One set of what needs you, and headings that count what's under them

The 0.36.0 review found the merged counts still disagreeing: Compass's NEEDS YOU said 3
over a row and "Other projects · 1", with the change-of-plan card after that row looking
outside the section; the Brief said "2 things need you" beside the bar's "3 need you";
and the bell had no count while the bar said 3 and Notifications claimed "what needs you
first". The model now: what needs the person is one set, the agents' asks plus what
Compass has in every tracked project. The bell and the Notifications tab count and list
both (`Compass::listed`, read once from the workspace in front, never put in a
workspace's own list, so nothing notifies or dismisses it twice); a Compass row sits under
NEEDS YOU by its project's name, says "Open in Compass", has no × (it goes when it's
answered) and opens the project's page. The bar's two items each count a part and say
whose: "An agent needs you (1)" and "Compass · 3 need you"; the bell is their sum. The
tile and the Agents dot stay about that workspace's agents and tabs. The other way, the
bar counting only what the bell did, would have taken "needs you" out of Compass, whose
open decisions are the person's as much as an agent's question. In the sidebar the other
projects' row now comes last in NEEDS YOU, after this project's rows and cards, and the
catch-up offer moved under This project, in the place of the row that starts one. The
Brief, when the sidebar isn't beside it, says "1 thing here needs you, of 3 across
tracked projects" (`compass::needs_said`, which also counts only shown needs, as every
other count does). Tests: `compass_counts_what_needs_you_as_the_bar_does` (extended:
order of the section, the offer under This project, the Brief's sentence with and without
the sidebar) and `the_bell_and_notifications_count_what_compass_has_for_you` (bell,
Notifications list, hover button and no ×, press opens the page, an agent's ask added).
Unverified: Cellix Desktop, which has no bell; the terminal's own notifications don't
announce Compass's needs (they never did). Next: whether a long-open decision keeping the
bell red is wanted, or wants a quieter state of its own.
The ui-expert's review of scenes 201, 202 (new: Notifications with Compass's rows),
235, 297, 300, 140, 141 and 146 found every count agreeing. It also found, and these are fixed: the
needs sentence read "the first: decide: How long…" (now "First, Decide: How long…", the
title as written, which changes `since` everywhere, All projects too); Compass's rows in
Notifications all said "Compass" under them (now "An open decision, in Compass", "A note
to confirm, in Compass"); and "Nothing more than the sidebar's cards ask of you" left out
the open decision, a row (now "the sidebar's Needs you"). Left, as design calls outside
this fix: the Brief's "Since you last looked" line is quieter than the paragraph under it;
"Other projects" has no chevron and reads as more on top of the heading's count; the
catch-up offer card is styled like a Needs you card; a card's "Written by …" footnote is
spaced at the full line pitch; "Finished 0" stays amber; the bell's hover could say how its
number splits.

## 2026-12-13 · A lint for tests built on one system only

0.35.0's Linux check failed on two launchd tests that every Mac gate passed: they were
compiled only on macOS, so Linux's log never named them. A test,
`every_feature_test_is_built_on_linux_and_macos` (`crates/cellix/tests/os_tests.rs`), now
reads every test in `crates/` with the `#[cfg]`s over it (its own, its inline modules', its
file's `#![cfg]` and the `mod` declarations that bring the file in, `#[path]` included),
evaluates them for Linux and macOS, and fails on a passing feature's test either would leave
out, naming the file, line and predicates. It runs in every `cargo test`, so verify and CI
both have it. It checks itself first on made-up files (a bare macOS test, a wrapped one,
modules and files gated each way, a test defined once per system), so a reader that found
nothing can't pass. Put back on 0.35.0's `hold.rs`, it fails on the launchd test. AGENTS.md
says how to wrap one. Unverified: cfgs on features (`feature = "…"`) count as on. Next: none.

## 2026-12-13 · verify builds and tests Desktop

Desktop broke after a merge while verify passed: it is a Cargo workspace of its own, so
`check` never compiled it, and its tests were a command to remember after verify. `harness/x
desktop` now runs Desktop's `cargo fmt --check` and `cargo test --locked --features cli-smoke`
in a run cache of its own, after building `target/debug/cellix` first: Desktop's guest tests run
that CLI, which has to be Desktop's version. `harness/x verify` runs it after `check`, into
the same log, and stamps the tree only when both passed, so the pre-commit hook refuses a
commit that broke Desktop. Desktop's tests aren't features, so nothing in features.json
changes; the proof is verify's log. Unverified: CI's desktop job still runs without
`cli-smoke`, since its runners don't build the CLI first. Next: none.

## 2026-12-13 · The gate under a slow machine, and the custom-runner flake

0.33.4 went out past four local gates that each hit the guard's 30 minutes (exit 124). Their
records in `.git/cellix-guard/timeouts` show no hang: the lib tests and the PTY tests were
still passing tests, a few seconds apart, with the load average at 2 to 3. The same lib
binary alone took 1073 s that evening against about 140 s on other days, and a docs-only
check that morning took 822 s; the next day checks were back to about 250 s with no change to
the code. Samples were heavy in process starts (`posix_spawn`, `wait4`), and one caught a
test's `git` stuck in Xcode's `xcodebuild -license check`, so starting programs was slow
that day; why is still unknown (Xcode's license is accepted now, and the git shim starts in
under 10 ms, with a fresh TMPDIR too).

What changed: `harness/x check` runs in parts, each a guarded job with the guard's same limit:
fmt and clippy, then `cargo test` for the workspace less cellix, cellix's lib and bins, its
integration tests, and its doc tests. Together they are what `cargo test --workspace` ran, and
the log verify reads is the same, with each part's time listed at its end. A machine eight
times slower passes, where each part alone passed on 11 December; a part that hangs is still
stopped at 30 minutes and named. The guard measures how long starting a program takes before
each job (`spawn=` in guard.log, usually 2 to 5 ms) and says so when it's over 25 ms, runs
two tests at a time instead of four when the load average is over the core count
(`threads=`), and a job stopped for its timeout now lists the tests its samples caught
running (`running-tests.txt` beside them, and the first five in the guard's message).

`a_custom_runner_starts_in_the_side_pane_as_its_like_agent` failed in CI on 11 December
reading `started.agent` (NotFound) after `started.args` appeared: the stand-in wrote the
args before the agent's name. baa5a615 (0.34.3) made it publish `started.args` last, by a
rename, and CI hasn't failed on it since. Run 120 times here, eight at once at a load of 12,
it passed every time. Unverified: a machine as slow as 11 December's, which couldn't be made
again. Next: if starts are slow again, the spawn figure says so at once.

## 2026-12-13 · Keep Running under a real systemd, and a lead's start error kept whole

Linux's way of keeping hosts apart (`apart.rs`) had unit tests only. `harness/x linux-keep`
now builds the Linux CLI in OrbStack's Docker (`harness/linux/build.sh`, through the guard)
and runs `harness/linux/keep.sh`: in an OrbStack machine (Debian 12, systemd 252 as init) a
user of the check's own logs in over SSH through PAM and logind, runs Cellix in a terminal on
a folder (`harness/linux/window.py`), holds a program in its side pane with `cellix agent
run`, and then the SSH connection drops, as when a laptop closes. All three cases did what
the design says:

- lingering on, KillUserProcesses=yes: the host ran in
  `user@1000.service/app.slice/dev.cellix.apart.host…scope`, the window in the login's
  `session-N.scope`; the held program lived through the logout and the next login's Cellix
  listed it.
- lingering off, KillUserProcesses=no (Debian's default): the host stayed in the login's
  scope as a session of its own and lived through the logout, listed again after.
- lingering off, KillUserProcesses=yes: it ended with the login, as the design says nothing a
  person starts outlives that (Cellix offers to turn lingering on).

Two things the first runs taught: OrbStack turns lingering back on for its own user whenever
it runs a command as them, so the check logs in as a user of its own (`cxcheck`); and
`loginctl terminate-session` ends every process in a login whatever logind is set to, so the
logout is the SSH client going, not that. Each case's journal is kept beside its result.

The remote machine's lead error was never seen: the person described it, and `explain` had
replaced the start's own words with plain ones for every known cause. A failed start now ends
with what the start said and which Cellix said it, on one line: "Cellix's workspace broker
didn't answer. … (Cellix 0.35.1: The broker reply is unconfirmed. …)", or just "(Cellix
0.35.1)" where the words already show them. Test:
`a_failed_start_keeps_its_own_words_and_the_version_for_a_report`. Unverified: the remote
machine itself, and an SSH logout on a distribution other than Debian 12. Next: match the
error to `explain` when a report carries it.

## 2026-12-14 · The hand checks, run by the harness

Nearly every entry ended "Unverified: a real Ghostty / the packaged Desktop". `harness/x hand
[check…]` now makes those checks on the real apps, before a release and only when asked: it
opens windows, which take focus. `harness/live/hand.py` drives them with
`harness/live/drive.swift` (built on first use): the accessibility tree to find and press what
a window says, keys posted to the app's own process, held mouse drags, the Dock's Quit, window
pictures. macOS lets only a process the person trusts do that, so when the one running isn't
(an agent's shell isn't), it runs itself again in a Ghostty window of its own, which is where
the person gave Ghostty Accessibility and Screen Recording, and reports from there. Every
check has a project, home, cache and TMPDIR of its own under /tmp; nothing of the person's is
read or changed.

- `ghostty-force-quit`: Cellix in a Ghostty started as the Dock starts one, a program held in
  its side pane by `cellix agent run`, Ghostty SIGKILLed: the program lives, and a fresh
  Cellix on the folder shows it. Passed.
- `ghostty-quit`: the same through Cmd+Q, which takes the app's whole process family. Passed.
- `browser-socket`: two Ghostty windows on one folder; the newer quits by Cmd+Q and the older
  answers terminal-browser's `hello` again, 1.8 s later. Passed.
- `desktop-keep-running`: the packaged Desktop with a workspace of the check's own; Cmd+Q
  asks, Keep Running leaves the program running and `kept` in desktop.json, the next launch
  reattaches it, Stop and Quit ends it.
- `desktop-drag`: two workspaces split; a held drag of the divider must leave it where the
  pointer let go.

The two Desktop checks said NOT RUN: the screen was locked through this session, so no app's
windows could be seen or pressed (the check says so rather than fail). They are written to
the code's accessibility labels ("Keep Running", "Stop and Quit", "Toggle split", the
bookmark's name) and are unverified until run at an unlocked screen. A first version posted
Cmd+Q to whatever app was in front, which macOS doesn't let a background process change, so
keys now go to the app's own process.

The guard now runs one `--gpu` job at a time across slots: GPU memory is the machine's, and
a second job's windows had counted against the first's budget and stopped it (137). Its GPU
reading is still system-wide, so other work's windows can stop a hand run; the run in Ghostty
reports to `target/hand/report.txt` even then. Notices are pictured by Desktop's scenes (next
entry). Unverified: both Desktop checks, and a CI runner with a screen (none here). Next: run
`harness/x hand` at an unlocked screen before the next release.

## 2026-12-14 · The air rule, measured in the pictures

Spacing is the person's most repeated complaint, and tests passed through it. `harness/air`
is a small crate of the harness's own (outside the workspace, built into `target/air`) that
measures a picture for the 8 px air rule: a line or an edge is a run of one colour at least
48 px long whose neighbouring row (or column) is mostly another colour, the top or foot of a
hairline, a box's side, a fill's edge; ink is what differs from its row's ground beside it
without being a run of 24 px or more (a fill, a line) or a box's side crossing it, in specks
of six pixels or more. Ink within 8 px of a line is a finding, with its clear pixels. Each
finding is named by the words the screen has there, from the scene's text and a new
`<scene>.geom` that `term.py` writes beside each picture (padding, column width, row
middles), so "'Search settings' above a line, 4 px of air" rather than a place; rows drawn
with box letters (an agent's own screen in a terminal) aren't Cellix's to space and are left
out. A Desktop picture has no text, so its findings are named by 32 px squares.

`harness/air-baseline.json` holds what the current surfaces already have (written by the next
commit, from a whole tour), by scene, with
their air: the check fails only on a finding that's new or has less air than before, so it
stands now and stops the next regression; `AIR_ACCEPT=1 harness/x air …` writes the
baseline for the scenes given, after a fix or a reviewed change. `harness/x tour` runs it
on the scenes it took and fails on what's new, with each such scene marked in red in
`<out>/air/`. `harness/x scenes [scene…]` builds Desktop with `visual`, takes its scenes
(the launcher, settings, the notices rows in both themes, the quit dialogs and more) one
window at a time through the guard's `--gpu`, and runs the same check on them.
`harness/x check` and CI run the crate's fmt, clippy and tests. Tests:
`words_closer_than_eight_pixels_to_a_line_are_found_with_their_air` and four more on drawn
pictures (words 8 px or more away pass; a box's sides and corners and a divider meeting it
aren't ink; words near a fill's edge are found and the fill isn't ink).

Tried on the tour's settings scene: it found the search field's descender 4 px over its
box's foot, "Airy" in its segment, and the foot bar's chips 3 px from their fills in older
pictures; it no longer counts a segmented control's rounded corners. Unverified: how many
of the baseline's findings a designer would call faults; the ui-expert still reviews
pictures. Next: fix the baseline's worst and shrink it.

## 2026-12-14 · The air baseline, from a whole tour and Desktop's scenes

A whole tour (463 scenes) and 28 of Desktop's scenes, taken on this branch, are the air
check's baseline: 1360 findings in 339 scenes, about three a scene, so a change that adds one
or tightens one fails. Before accepting it the check was made to leave out the minimap: its
bars of code, two pixels tall, read as lines with "words" beside them (a whole column of
findings in every code scene). Ink now has to stand at least 5 px tall, upright in the
picture, to count: letters, dots and icons do; the minimap's bars, an underline or a second
hairline don't (test `a_minimaps_bars_of_code_are_not_words`). Looked at: the settings scene's
search field (a descender 4 px over its box's foot), a context menu over a transcript (the
words under the menu touch its edge: a menu over content, kept in the baseline), Desktop's
launcher (only the app icon's own artwork). Not in the baseline: two of the tour's four parts
stopped at the guard's 30 minutes under other agents' load, and 95-editor-maximized and
96-tab-drag-split missed their words twice, so those scenes' findings will read as new the
first time they're taken; Desktop's split, recovery and exit scenes wrote no picture within
120 s. Next: take those, accept them after a look, and fix the baseline's tightest first.

## 2026-12-14 · Review's list header and order

The ui-expert found Review's list had its first file's fill directly under the header
row (no air) and no line at the height of the editor's tab-strip line, and that its order
(riskiest first) differed from Source Control's. The list's first heading now stands in a
strip row (the tab colour) over a line as thick and at the same height as the front line
under the editor's tab, with a row of air under it. With one agent or none, against the last
commit, the files keep Source Control's order; the riskiest-first order stays for several
agents' groups and for comparisons with a turn. Test
`review_lists_files_in_source_controls_order_with_air_under_its_header`;
`test_results_show_in_review` now looks two rows under TESTS, for the air. Pictures:
`13-review`. Unverified: the order's effect on a long list with hidden test rows. Next:
tour scenes for the queue, groups, evidence, Discarded and USAGE.

## 2026-12-14 · Tour scenes for Review's 0.36.0 parts

`harness/live/tour.py` had no scene for the TO REVIEW queue, the agent groups, EVIDENCE
or the Discarded row. New: `270-review-queue` (+ `-light`), `271-review-agents`,
`272-review-evidence`, `273-review-discarded`, built with real `cellix checkpoint` and
`cellix evidence` calls on a throwaway repo, and `274-agents-usage` (a stand-in Claude Code
whose prompt hook names a transcript; the Agents tab reads 10% and 197k in / 3k out from it).
The ui-expert read them; fixed: a row of air over each agent-group label but the first, so
a label heads its files (asserted in `changes_from_several_agents_are_grouped_by_agent_with_shared_files_first`).
Not fixed, for the lead: compare choice and open file share one selection fill; TO REVIEW
rows show no hover/selected mark; list button edge (10 px) and truncation edges ragged;
number prefixes in COMPARE WITH not in a column; CHANGES strip has no count; the list's line
colour is faint; USAGE's percent doesn't say "of context"; HOW IT WORKS says "Start an agent
below" while START is above (tested wording in app.rs). Unverified: light theme of 271-274.

## 2026-12-14 · The welcome walkthrough stands beside Start and repeats none of it

The 0.36.0 review found the welcome page saying things twice: Start ended with
Getting Started, and the Get started walkthrough under it began with "Open a
folder" and "Start an agent", which Start's Open Folder… and Start an Agent already
were; steps done (a folder open, the project tracked in Compass) still read as to
do. Now, as VS Code's Walkthroughs do, Get started stands in the column right of
Start, under Recent when there is Recent and level with Start when not, and under
Start only where the window has no room beside it. No step repeats a row of Start:
Open a folder is gone, and the agent step ("Work with an agent on your files", so it
doesn't echo Start an Agent) stays only for its one-press Start rows for the agents
found on the machine (or, once an agent runs, as done). Getting Started left Start
and closes the walkthrough as "Read the Getting Started guide", quiet as Recent's
More… (the palette's Help: Getting Started is unchanged). A done step (an agent
running, a comment left, a harness approved, the project tracked in Compass) is
greyed with the check icon in place of its number. The numbers sit at the column's
left and every step's words start two cells in: they followed the number, so a 1
and a 4 left them ~4 px apart. An agent's row has the agent's own mark where the
step's words start and its words two cells further, as the Agents tab has them.
The ui-expert's review of the first pass found the shorter page still a quarter
down (twice the room under it as over it), Start 44 cells wide beside a 36-cell
column and 2 cells from the pane's edge, the agents' rows reading as sibling
steps, and the guide reading as a fifth step; so the page now stands from its own
height (3:4 over to under), Start is as wide as the column beside it with the
pair centred, and the guide is quiet. Two step words were shortened so they fit
whole in 36 cells on the cell tier ("Comment on what you select"). The harness is
read on the first poll for its step. Tests:
`the_walkthrough_repeats_no_start_row_and_greys_the_steps_done`,
`the_walkthrough_stands_beside_start_with_room_and_its_words_line_up`. Tests changed
for the new requirement, not weakened: the walkthrough tests no longer expect
"Open a folder" or an agent step with no agent found, and press their rows through
the new row type; `an_empty_window_says_what_to_do_and_its_actions_are_clickable`
finds Getting Started in the walkthrough's guide row;
`a_to_do_dialog_shows_its_long_title_its_id_and_its_marks` looks for the title's
first 69 letters, to "by the" where the field ends, not 70: the 70th is the space
after, which the screen's trimmed text kept only while the welcome page's words
showed past the dialog's right edge. The page never stands higher than a quarter
down, where it stood, so what opens over it in a short window still covers the
same rows. Unverified: the done marks
on a real machine with a harness approved; the narrow (stacked) layout and hover,
which no tour scene shows. Left from the review, as design decisions for the user:
moving Recent under Start on the left so Get started always stands level with
Start, as VS Code has it (Recent beside Start was chosen earlier); and whether the
agent step should count as done once any agent has run here, not only while one
runs. Pictures: `target/tour-fix-welcome/01-welcome.png`, `138-welcome-recent.png`,
`201-compass-side-tracked.png`.

## 2026-12-14 · The Agents tab's How it works names Start, in captions

The 0.36.0 review found HOW IT WORKS saying "Start an agent below" while, with an
agent listed, it stands at the tab's foot with START above it; and its three
steps were in the same white, size and rhythm as the rows to press. The first
step now says "Pick an agent under Start. It runs here.", true where the steps
lead (over Start) and at the foot (under it): "above" there, as first done, was
twenty rows up past the roles' own marks and pointed nowhere in particular, as the
ui-expert's review said. The second no longer says "it" twice ("Click a file on
the left. It opens beside the agent."). The steps, numbers included, are drawn in
the quiet caption colour at a role note's size. Test:
`how_it_works_points_to_start_where_it_stands_and_reads_as_captions`;
`the_agents_panel_explains_itself_before_anything_runs` looks for the new words.
Unverified: the docked steps (beside a chat), which were already quiet and now
take the note's size too. Left: the "<1m" on an agent's row ends 8 cells short of
the pane's other right-hand values, which the review saw before and after this
change. Picture: `target/tour-fix-welcome/14-agents.png`.

## 2026-12-14 · Compass asks git once per folder

- Found integrating 0.36.0: with the welcome walkthrough's "Track this project in Compass" step ticked from `Compass::tracked`, an untracked project ran `git rev-parse` on every frame of the welcome page. Under the Desktop suite's load the window then answered Desktop's Compass chord after Desktop's 5 s wait, and `global_compass_reads_the_machine_tracking_file_and_escape_restores_the_editor` failed every full run (it passed alone). `Compass` now keeps each folder's project folder once it has asked git.
- Test: `a_folders_project_is_asked_of_git_once` (ledger `compass-folder-asked-once`): a folder found through git is still found after `.git` is gone. The Desktop test passes in the full suite again.
- Unverified: a folder that later becomes part of another repository keeps its first answer until Cellix restarts.

## 2026-12-14 · 0.36.0 — review speed, Compass answers and research, harness from a prompt, attention

Seven branches built in parallel from the 13 Dec to-dos (#15, #26, #35, #42, #46, #57 and the harness walk), merged one at a time with a verify of each merge, then four fixes from a UI review of the merged screens (welcome walkthrough, one needs-you set, Manage harness Retry, Review's list header) and the Compass git-once fix found by Desktop's suite inside verify. Verify now builds and tests Desktop. Unverified: the Desktop hand checks (keep running, drag), which need an unlocked screen; a real lead and reviewer taking typed work; a real scout, SSH run and SageMaker job; Claude Code's real AskUserQuestion and PreCompact payloads. Not done: #58 and #61 wait for a design in Claude Design.

## 2026-12-14 · A workspace on an SSH machine is one row, whatever links reach its folder

The person opened ~/workplace on a Linux cloud desktop over SSH and Desktop listed two
workspaces, "hyurts" and "workplace"; closing one left the other saying "Original session
ended". They were one session: ~/workplace is a link (as on cloud desktops, to
/workplace/<user>), the CLI names a workspace by its folder with links resolved, and
`--desktop-sessions` listed it as /workplace/hyurts, which Desktop compared as text with the
tab's ~/workplace path and showed as a second, running workspace named "hyurts". Closing the
tab with Stop ended the session the second row pointed to. Now a remote workspace is known by
its folder with every link resolved, the same way everywhere:

- The machine check (`sessions_command`) resolves on the machine, with `cd -P`/`pwd -P`, the
  home folder and each folder Desktop has open or saved there, in frames after the list's start
  (the CLI is unchanged). A running row whose folder one of those resolves to, or whose session
  an open tab holds, is that workspace and isn't listed again; it shows once, by the name it was
  opened by, and a saved one finds its session's identity through the link.
- The remote folder picker names folders with links resolved (`pwd -P`), as the CLI does.
- Opening a row whose session is already open under another name selects that tab.
- Closing a workspace with Stop forgets its session from the machine's list, so no row offers
  to join what ended.
- Home becomes a workspace only when chosen (DESIGN): a Cellix running in the machine's home is
  listed only through a workspace that names home ("~" or its path), and the machine page's
  "N running workspaces" leaves it out.
- Typing in Add workspace's folder field, opened from a machine's page, was taken by the page's
  search field behind the dialog, which asked for focus every frame; now only when no dialog is
  over it.

Tests: `a_workspace_opened_through_a_link_is_one_row_by_its_name_and_closing_it_leaves_none`
(ledger `desktop-workspace-through-a-link`): a connector machine where ~/workplace links to a
folder named hyurts; Add workspace, type workplace, Open folder: one tab and, once the machine
lists it, one row "workplace", no "hyurts"; opening the resolved folder selects the tab; closed
with Keep Running it's one saved row with the session's identity; reopened and closed with Stop,
no row offers the session. `creating_a_workspace_on_a_machine_opens_only_that_one_and_home_only_when_chosen`
(`desktop-one-workspace-home-when-chosen`): HOME through a link with a Cellix running in it;
creating ~/workplace opens one tab and one row; a home bookmark is one row with the home
Cellix's identity. Tests changed for the new requirement, not weakened:
`machine_setup_installs_then_lists_sessions_without_launching_a_workspace` expects the home
frame; `connector_lists_literal_directory_without_opening_a_terminal` expects the created folder
with its link resolved; `connector_uses_matching_cli_and_preserves_literal_project_names` gives
its connector a HOME and checks the resolved folders.

Unverified: the person's own machine. A saved folder added after the machine was last checked
is matched by its open tab's session until the next check. Local discovery (This Mac) still
compares paths as text; nobody reported a duplicate there.

## 2026-12-14 · Desktop's workspaces say when they're connecting, reconnecting or couldn't

"When I reopen the machine and SSH is trying to connect, I only see that when I click the
machine, but the workspaces are frozen." Only the machine's page said anything (its spinner
while Desktop checked the machine); a workspace's row said "Reattaching workspace" or
"Connection lost · retry in 3s" in amber with a still dot, and its pane kept the last
connection's picture under a banner, so it looked frozen. Nothing waited on the UI thread:
each connection is its own `ssh` (or connector) process, and the machine check runs on a
thread; a test now holds a frame under two seconds while the connector takes thirty.

- A workspace row says, beside a spinner in the quiet text colour: Connecting… (opening),
  Reconnecting… (reattaching after Keep Running, or waiting to retry), Waiting for network…,
  then its usual words; or "Couldn't connect" in amber (darker on light) with a Retry where the
  row's trash or dot ends, and the reason in its tip. Saved rows under a machine being checked
  say Connecting… too, and Couldn't connect with Retry (which checks the machine again) when the
  check fails; their trash is back once it settles. `State::progress`, `State::couldnt_connect`
  and `Recovery::retry_in`, `Recovery::remote` give the words; the state machine is unchanged.
- A remote workspace whose connection has nothing back yet shows, where the workspace will be,
  a spinner, the same words, where it's going ("Opening workplace on Lab.", "garden kept running
  on Lab. Joining it again.", "Trying again in 3s.") and Details, with Try now while an automatic
  retry waits. Once anything comes back (an SSH password prompt, a host key question) the
  terminal shows it as before. One that couldn't connect and printed nothing shows Couldn't
  connect, the reason, Retry (filled) and Details there; one that printed something keeps it
  under the banner, whose Retry is now the filled primary, 18 px from its words and Details.
- Quick search's open workspaces use the same words.

The ui-expert's review of the first pictures found the amber spinner reading as trouble (and
under 3:1 on light) while a failure was grey, Retry ending in two places, and failure switching
to a banner over an empty terminal; all three are fixed. Left from it: put the machine's own
state on its heading, so rows whose only problem is the machine could say so without a Retry
each; a Cancel while connecting (Details has Disconnect); saved rows say Connecting… while the
machine is checked, as asked, where the review suggested Checking…; a reason from SSH itself
rather than "Check connection and authentication" when the connection printed nothing.

Tests: `a_slow_machine_shows_connecting_on_its_workspace_rows_and_pane_while_the_window_keeps_drawing`
(ledger `desktop-connecting-rows`), `a_machine_that_cant_be_reached_says_why_on_its_rows_and_pane_and_retries_from_a_row`
(`desktop-couldnt-connect`), and `a_connection_says_connecting_reconnecting_or_why_it_couldnt_in_plain_words`.
Scenes: `harness/x scenes connecting reconnecting connect-failed`, added to its default list.
Unverified: a real SSH machine waking from sleep. Until OpenSSH's keepalives give up (about
45 s at the default 15 s) a dropped link still reads Connected with the last picture; only then
does it show Reconnecting…. Desktop doesn't watch the network (`Recovery::network` has no caller).
## 2026-12-14 · Manage harness opens on Now, its settings folded below (#61)

Manage harness had today's work (Team, To assign) among Pause, Move lead, the agent
switches and Replace/Remove, every button alike. Built from the approved board
(`ManageNow`, option A): under the title a **Now** card says who leads, with its
agent's mark, what its tab is doing and **Go to its tab**; **Doing**, the first piece of
work out and for how long (`manage::read` now gives `doing`, from the binding's
scheduled time); **Next**, the next to-do To assign would give, and whether it's ready,
after another or waiting for the lead; and one filled button for the next press with
what it does beside it: **Start the lead** while the lead isn't open, **Retry** with the
cause in plain words and a quiet **Start in …** after a failed start (it asks the
move in the foot, its reason filled in, and starts the lead once confirmed), **Give #n to
…** when the next to-do is ready and its taker is open and free (it asks in the foot as
To assign's press does), **Resume…** while paused, none when nothing waits on the
person. **Team** is one row a role: its agent and what its tab is doing; a role of the
harness's own "opens once the lead starts", one of the person's own has **Open in …**.
**How it's going** is one line. **Harness settings** folds the rest (Work, Who leads,
Roles open in, Agents it can use, Replace or remove), unchanged in behaviour. The
checkboxes and Open N sessions went: Start the lead starts the lead and then the
harness's roles, as Open did with them ticked. 0.36.0's behaviour is kept: the state
comes from the sessions, Retry restarts the lead, To assign gives out in order and
refuses blocked work, and what a press came to is said where it was pressed.

The ui-expert's review of the renders: the card's air (its words a quarter row under its
top, its fill as strong as the board's), its values on the page's label column, the lead
row saying "not started" whenever the lead's tab isn't open (work given through another
tab said "working" beside Start the lead), Now's button quiet while the foot asks
something, and the settings' summary kept when they unfold. Left from the review: wrapped
lines in the card are a row apart, not the board's 20 px line; results still show under
Team and To assign, where they were pressed, as 0.36.0 decided; the settings' sections
keep their own headings; the selected segment of Roles open in uses the accent fill, as
segments do across the app; the header tag still stands at the row's right. Air: the
tag's words and the TT of HARNESS SETTINGS were accepted (the chip is the kit's 16 px tag;
two crossbars read as a line). Where the board doesn't map one-to-one: buttons carry no icons (the page's buttons have
none); the board's "opens when the lead asks" reads "opens once the lead starts", which is
what happens; the roles' agent picks, which sat beside each Team row, moved into Harness
settings as **Roles open in**; paused, Now's button is Resume…, which the board doesn't
show. Tests: `manage_harness_says_what_goes_on_now_and_the_one_press_next` (new, ledger
`manage-harness-now`). Changed for the new layout, not weakened, each still proving its
behaviour: `manage_harness_opens_the_ticked_roles_with_one_press` (a role of the person's
opened by its own Open in, in the agent picked under Harness settings; the lead by Start
the lead), `a_lead_that_does_not_start_leaves_the_other_roles_unopened` (Start the lead,
then the cause in Now, Retry filled beside a quiet Start in Codex instead), and the Manage
tests that press Pause, Move to, Replace or Remove now unfold Harness settings first; the
To assign tests look for their rows under TO ASSIGN, since Now's Next names the same
to-do. The PTY tests open a role by Open in Claude Code and wait for Now's Doing.
Unverified: Doing's time on a real long-running assignment; a real lead's tab word
("working") from its hooks.

## 2026-12-14 · One Give action for handing out work (#58)

Six names handed out work (Add a To-do, Request work, Schedule work, pin, Assign…, Open N
sessions), and a to-do couldn't be given to an agent at all outside a harness. Built from the
approved board (`GiveSplit`, option A; `GiveMenu` was turned down): one split button, **Give to
<who>** and a **▾**, wherever work is handed out. One press gives it to the default: with the
harness's lead running, the lead; otherwise the Default agent (else the agent in the side
pane, else the first installed), to its open tab where one is free and to a new one where
not. The ▾'s menu lists OPEN TABS (each agent tab, free, working or needs you), NEW (each
agent installed) and, with a harness approved, HARNESS (the lead, which picks the role, and
each role of its own with whether its tab is free). It stands on the To-dos list's row under
the pointer (a to-do with nothing under it, still to do), in the to-do dialog's foot, as the
one filled button beside a quiet Save, with a new **Owner** field (you or an agent's open tab,
kept on Save, the agent's name once given; `cellix todo owner N NAME`, a new `owner` line in
the to-do log that an older Cellix skips), on Manage harness's To assign rows in place of
Assign… (one press as Assign gave it, the first ready filled unless Now has its own button;
the foot's button now says Give), and as a Compass recommendation's one main action (More
holds Add as a to-do, Not now, Not useful and Discuss; the bar's Request/Schedule selected
read Add as to-dos). Giving to a tab sends it the to-do's number, title and description,
then how to mark it done, as the person's own message through the team (as Assign tells
the lead); to a new agent, the same as its first prompt; either way the to-do is marked in
progress with that tab as its owner and the status bar says so. Giving to the harness pins
it to the approved revision where it isn't (the person never sees the word) and asks in
Manage harness's foot, as To assign always has, so 0.36.0's rules hold (in order, refusing
blocked work, what came of it said under To assign). The giving is one function,
`App::give` in `app/give.rs`, for the harness fan-out branch to extend; harness internals
are untouched but for `manage::read`'s `doing`. 'Pin' is gone from the interface: To assign's
empty line says to give the lead a to-do from To-dos. Old harness files with pins are read
as before; `cellix harness pin` stays for agents.

Where the board doesn't map one-to-one: on the To-dos list the row keeps its + and × after
Give, and in a narrow sidebar Give says "Give" alone; the Owner field has no person mark
(the app has no such icon); the dialog's Give says "Give" alone where its foot is narrow.
Tests: `a_to_do_is_given_to_an_open_tab_and_to_a_new_agent_from_its_row`,
`the_to_do_dialog_has_an_owner_and_gives_from_its_foot`,
`to_assigns_give_offers_the_harness_and_anyone_else`,
`a_recommendation_is_given_to_an_agent_from_its_one_button`,
`an_owner_set_later_is_kept_through_a_replay`. Changed for the new words, not weakened: the
To assign tests press Give where they pressed Assign…, and the foot's Give where it was
Assign; the Brief tests look for Give and Add as to-dos; the PTY tests click Give.
The ui-expert's review of the renders: the split is one chip with square inner corners and
a line of the ground between its parts, as the board's; the mark on a filled Give takes the
words' ink (an agent's colour on the fill was hard to see); the sidebar's Give no longer
paints a slab of the wash's colour over the row's cells; the sidebar's and a narrow
dialog's Give says "Give" with the agent's mark; To assign's Give names a tab of the lead's
agent ("Give to Codex") while the lead's own tab isn't open, since that's who the question
after names; To assign's Give stays quiet while the foot asks. Left from the review: More on a
recommendation is still a quiet chip beside Give, not the board's ghost at the row's end;
the expanded row's buttons stand a column apart, as the Brief's always have; the Owner box has
no person mark (the app has no such icon); the row's + is the list's own. A recommendation
not yet a to-do is given once Compass has made it one, as Add as a to-do makes it.
Unverified: a real Claude Code or Codex taking a given to-do from its prompt; Give on a
recommendation of a project that isn't the open workspace says to open it as one.
## 2026-12-14 · Plan here, run on another machine (to-do #32)

- Where a plan waits, **Approve on…** stands between Send back and Approve and lists the person's machines (Cellix Desktop's SSH machines with a saved account, and `~/.ssh/config`'s hosts) over the bar. A pick sends the plan, as approving would leave it, to that machine over SSH in batch mode: Cellix there (`cellix handoff receive`, found on its PATH or where installs put it) checks the folder (`~/…` mapped to its home), the branch and the agent, writes the plan into `.cellix/plans`, takes a checkpoint and starts the agent under a host of its own in that folder, as a side pane would. Only then is the plan answered here: approved in the task log, and the agent here told not to do it (`Decision::Elsewhere`, `elsewhere` on the socket, logged as approved, answered as `send-back`). Refused, it still waits and the bar says why in plain words.
- The agent there has a tab here, "build-box · Claude Code", running `ssh -tt … cellix attach <socket>` (a raw viewer of the host there) in a loop that tries again after a dropped connection. Stop and Quit or a restart here stops only the viewer: Cellix opened again shows "Not connected to build-box" with Reconnect. Right-click: Review Changes from build-box (the far Cellix commits the folder with the start checkpoint as parent, git fetches it over the same SSH, Review opens it as a commit, read only) and Move to This Machine (to-do #33's).
- `cellix plan send <machine> [--agent claude|codex|gemini] [file]` does it from a terminal for the plan approved last, and opens the tab in a running Cellix or prints the `ssh -t … cellix attach` line.
- Tests: `a_plan_runs_on_another_machine_from_where_it_was_approved` and `plan_send_runs_the_approved_plan_there_or_says_why_not` (PTY and CLI, the real binary on both sides, the other machine a stand-in `ssh` running under a home of its own), `run_on_lists_the_machines_over_the_plans_bar`, and `handoff::tests`. Tour scenes 300–304.
- Unverified: a real SSH hop to another computer (the OrbStack Linux machine wasn't used: the stand-in exercises everything but SSH itself); a remote whose login shell is fish; Desktop password logins (refused by design: batch mode only); Vitrine consoles (not offered).

## 2026-12-14 · Moving an agent keeps its conversation (to-do #33)

- Claude Code's own word of its conversation (`~/.claude/sessions/<pid>.json`, read to name its tab) is now kept beside its host as the hooks' word is, so a Claude Code without Cellix's plugin comes back with Resume after Stop and Quit, a restart, or in another window: Ghostty's Cellix to Desktop's and back. Where its host went before that was read, its latest conversation in the project's folder of transcripts is matched, as Codex's already was (`transcript::claude_conversations`, `find_conversations`).
- Gemini CLI resumes: `gemini --resume <id>`, the id its hooks give.
- Where nothing can bring a conversation back, the stopped card says why ("Cellix never learned which conversation Gemini CLI held, so Start Again begins a new one. To resume it next time, run cellix setup gemini in a terminal."); Move to Machine is greyed for such an agent. `a_stopped_terminal_starts_again_or_closes` used Gemini CLI with its session as the agent that can't be resumed; it resumes now, so the test uses one whose session nothing said, and checks the new words.
- Move to Machine on an agent's tab (built with #32's crossing) asks the machine first, stops the agent here kept to resume should the move fail, carries its transcript (and Claude Code's folder beside it) to where that agent keeps conversations there, with the project's folder renamed for the one there, and starts it there resumed; Move to This Machine brings it back the same way.
- Tests: `claude_codes_conversation_is_kept_from_terminal_to_desktop_and_back`, `gemini_resumes_where_its_hooks_said_and_says_why_where_they_didnt`, `an_agent_moves_to_another_machine_and_back_with_its_conversation` (PTY, stand-in agents keeping their conversations where the real ones do), `a_claude_conversation_is_found_in_its_projects_folder`. Tour scenes 305–306.
- Unverified: the real CLIs resuming a moved transcript (Claude Code 2.1.332 and Codex 0.177 are here, but resuming costs a real session; Gemini CLI isn't installed, and where it keeps chats, `~/.gemini/tmp/<hash>/chats`, is from its documentation); Codex resuming a rollout whose cwd was rewritten; a real SSH hop (to the OrbStack machine it got as far as "Cellix isn't installed on cellix-systemd@orb", which no Linux build of this branch could fix without building one).
## 2026-12-14 · Setup and New Workspace say what a choice does (to-do #71, rest)

Project setup's Team and Review steps put one dim line under each lead choice and each workflow ("Recommended: starts whichever agent is signed in.", "Lead + reviewer: starts a second agent to check the lead."), the Review adds one line under ROLES for the agents' choices. New Workspace's offer shows the whole path it will make and has two ticks, "Start a git repository" and "Set up a project harness" (Enter or a click ticks; the ticks stay as the name changes), in place of the old three rows. Tests: `a_new_project_is_set_up_on_the_page_saved_and_approved`, `the_folder_finder_creates_a_folder_a_typed_path_names` (changed for the ticks), the pty harness test. The ui-expert's open points, not done: the tick glyph is small (a drawn box would read better), captions list every option rather than the picked one, roles rows' columns don't line up. Air findings in the tour are the existing stage line and tags. Unverified: light theme.
## 2026-12-14 · Agents that speak ACP, in a tab Cellix draws (to-do #34)

- Cellix is now an Agent Client Protocol client (`acp.rs`): `initialize` (version 1, text files
  and terminals offered), `session/new` in the project, `authenticate` when asked, a
  `session/prompt` per message, `session/cancel` for Stop; `session/update` (reply and thought
  chunks, tool calls and updates, plans), `session/request_permission`, `fs/read_text_file`,
  `fs/write_text_file` and `terminal/*` are answered. The `agent-client-protocol` crate (5.9,
  Apache-2.0, async on futures) wasn't taken: the client's part is a few hundred lines on
  serde_json and threads, as the rest of Cellix's loop is.
- An ACP agent is one of the person's agents with `like: "acp"`: Add Agent's works-like list ends
  with ACP agent, its command a whole command line (`npx -y …`). It's offered in the + menu and
  START, and opens in a side-pane tab with no terminal behind it (`Session::acp`), drawn on the
  Grid by `app/acp_tab.rs`: messages, the reply laid out as Markdown, tool calls with ✓/✗/spinner
  and output, the plan, a permission card (Deny, Always Allow, Allow) and a sign-in card, a status
  line with Stop or Start Again, and a box to write in.
- Its state is news like a hook's (`acp:<serial>`), so the tab's mark, the Agents list,
  Notifications (with Allow and Deny on its ask), the needs-you count and the terminal's
  notifications all follow it. Each turn takes its checkpoint and logs its prompt first, the
  prompt held until then, so Review puts its changes down to it; writes through Cellix are
  logged as its changes, and the editor reloads them as any agent's.
- Tests: `acp::tests` (the protocol on plain JSON), `app::acp_tests` (eight App tests against
  `tests/fixtures/fake_acp.py`, a stand-in agent speaking JSON-RPC over stdio) and
  `pty_an_acp_agent_is_started_asked_and_allowed_in_its_tab`. Tour scenes `253-acp-*`.
- Unverified: no real ACP agent is installed on this Mac (no `claude-agent-acp`, `gemini`,
  `goose` or `opencode`; Codex 0.177 speaks no ACP itself), and none was installed for this, so
  only the stand-in has been tried. Left: keeping an ACP agent running past Cellix and resuming
  it (`session/load`), browsing the registry from Cellix, passing MCP servers, the agent's modes,
  models and slash commands, attaching pictures or files to a prompt, and a terminal of its own
  for a command the agent runs.
- The ui-expert's review of the `253-acp-*` pictures, fixed: the card a row nearer the status line
  and titled "Fake ACP wants to edit README.md"; the tool call it asks about marked with the
  attention colour's dot; every mark centred on one line down its column; the status line always
  in that column, its state in the words' colour and the keys quietly; Start Again filled and the
  ended box quiet ("Start again to send"); the person's messages raised as a card; the tab keeping
  the agent's name, not the first message; a link as the ACP kind's mark and no "acp" tag in the
  dialog; a plan's step under way settling once the turn ends; and a first look that says where it
  works and that it asks before changing files. Left from it: the Add Agent dialog's rows and the
  Settings fields stand 4 to 7 px from their lines, as they did before this change (accepted into
  the air baseline for the new scenes); the card's buttons and Stop aren't yet one shape on a row
  without room; no scene shows real Markdown, a long message or a second turn, and only the turn
  has a light picture.
## 2026-12-14 · An approved plan's independent steps go to the harness's roles at once, as subagents or a team

- To-do #24 (under #21, parallel agents): approving a plan (`cellix plan`, a hook's plan, the Task page) whose numbered steps say what each waits on ("After step 1.", "Depends on 2 and 3.", "Independent.") gives the steps that wait on nothing to free roles together, each to the role it suits (named in it, or about its stages or its name's root: a review to the Reviewer, tests to the Tester; the reviewer takes other work last), and each that waits once what it waits on is done. A step is done when its role ends a turn begun after the step went in; a role whose tab closes, or that didn't take its message, gives the step back for the next free role. One step to one role, one role to one step, across every plan out; a paused harness gives nothing out. `crate::fanout` decides, `app::fan_out` follows the steps; nothing is kept past the window.
- Who hears: each role is typed its step and where the approved plan is kept; the agent that sent the plan is answered with what went where and not to do those steps (`cellix plan` prints it after `Approved.`, the socket's `approve` line carries it after a tab as `Decision::Handed`; through a hook it's typed into the agent's tab); the lead gets one note per change, with `cellix agent read NAME` for a role's report and, at the end, to have the work reviewed. The bar says "Steps 1 and 3 started together: they don't depend on each other." The lead's role says how to write such a plan, and the plan skills say `cellix plan` may say what went where.
- The plan's bar, with a harness approved and steps that say their order, grows a row saying what approving does and the choice of subagents or a team (to-do #25 for plans: each role reporting only to the lead, or the roles messaging each other by name, told who joined as steps start). Manage harness has a Plan row under Work's State.
- Tests: `approving_a_plan_gives_its_independent_steps_to_free_roles_at_once`, `a_step_whose_role_closes_goes_to_the_next_free_role`, `a_piece_of_work_runs_as_subagents_or_as_a_team_and_each_role_is_told_so` (stand-in agents in real tabs, what each was typed read from a file it keeps), the parser's in `fanout::tests`, `a_plan_given_out_to_roles_is_still_approved_through_a_hook`. Tour scenes `310-plan-steps-fan-out`, `311-manage-harness-plan-steps`.
- Assign's question in Manage harness offers the same choice (to-do #25 for to-dos), as **Run as** left of its buttons, its line ending what the question says it does; the lead's note says how to run the work (`assigned_how`). Tests: `assign_asks_whether_its_work_runs_as_subagents_or_a_team`, `the_lead_is_told_how_assigned_work_runs`, and `a_pinned_to_do_is_given_to_the_lead_from_manage_harness` now picks Team and sees "Run it as a team:" typed into the lead's tab. Tour scene `312-manage-harness-assign-team`.
- The ui-expert's review of the first pictures, and what changed: the plan bar filled the pane (now as wide as its words paint, two cells clear of each side); its rows were crowded then gapped (the headline stands half a row higher, a rule parts it from the verdict); Plan broke mid-clause (now a step a row, "Step 1 · Tester tab"); State said "Not started" over steps already out (now "Working on steps 1 and 3"); Run as stood cramped between the words and the buttons (now on the buttons' row); no focus showed after picking Team (Assign keeps it); the choice's words weren't centred (sized as Settings sizes them). The Team line is now "Roles message each other directly.", short enough to stand beside the choice.
- One commit for #24 and #25: they share the code that gives work out, and splitting it after the fact meant discarding working-tree changes, which wasn't allowed here.
- Unverified: real Claude Code and Codex roles taking typed steps (stand-ins only); the broker-held team's turn counts for a step's end, which the tour's stand-ins can't show (they report idle and never work); `311` took a second attempt once in three runs. The "Not started" tag on Manage harness is 5 px from its pill (air check), as before this change.
## 2026-12-14 · An agent in a worktree of its own, merged back through Review (to-do #22)

- The Agents tab has **Each in its own worktree** under START (off until ticked, kept per project in `.cellix/worktrees.json`, which git ignores). Ticked, an agent started from START or the + gets `agent/<name>` in `<project>.worktrees/agent-<name>` and runs in this window's pane; its tab and row say "Codex · agent/codex". It is started with `CELLIX_WORKSPACE`, which the hooks try after their own folders, so its asks and states reach the window that started it while its turns log in its worktree.
- Review lists each such agent's files under "Codex · agent/codex" after the project's own ("In the project"); a press opens its whole branch against `git merge-base`. Merge into <branch> stands once every file has been read ("1 to read before merging" until then), takes only what was read (the worktree's tree is named when opened), commits what the agent left uncommitted, checks with `git merge-tree` first and names conflicting files before anything changes; Merge and Resolve leaves the conflict marked, worktree kept. Discard… asks, stops the agent, removes the worktree and branch. Palette: Agent: Merge Agent's Work, Agent: Discard Agent's Worktree…; a press on the agent's WORKTREES row opens its branch. A confirm that throws work away (Discard, Remove Anyway) writes that button in the error colour.
- Tests: `cellix_review::agent_branch` unit tests (ledger `agent-worktree-git`), `an_agent_in_its_own_worktree_is_reviewed_and_merged_back_with_one_press`, `a_conflict_is_said_before_anything_merges_and_discard_asks_first`, and the PTY test `pty_an_agent_in_its_own_worktree_reports_to_the_workspace` (real binary, a stand-in Codex whose real hook from the worktree lists it here). Test changed for the new requirement, not weakened: `the_keyboard_page_lists_commands_under_their_categories` runs at 44 rows, since the AGENT category has two more commands and COMMENTS fell below 40. Tour scenes 310–315 (`agent_worktrees` in `harness/live/tour.py`), reviewed by the ui-expert: Discard in the error colour, air between the note and Discard…, a rule over the box, the closing line, the empty title and the status count were fixed.
- Unverified: real Claude Code, Codex and Gemini in a worktree (trust question in a new folder, their own hooks); a merge with conflicts resolved through the editor to the end; the stacked (narrow) Review, where only the palette and the WORKTREES row reach Merge and Discard. Left from the review: the Confirm dialog's buttons stand 14 px from its edges (shared by every confirm); Source Control's own "No changes" beside an agent's work.

## 2026-12-14 · Two agents meeting on a port or a file are named before it fails (to-do #23)

- While two or more tabs of the pane run, Cellix looks every three seconds, off the main thread (`clash.rs`): each tab's process tree (`ps`), what it listens on and has open to write (`lsof` on macOS, `/proc` on Linux), and the ports its commands name (`--port N`, `-p N`, `PORT=N`, `localhost:N`, `http.server N`). A port two trees listen on, a port one names that another holds, and a file two write (not the agent program's own, nor `~/.claude`, `~/.codex` and the like) are said once on the bar, in the inbox as a new kind that needs the person (a notification when Cellix isn't in front; Go to Tab brings the newcomer forward), and on both agents' rows in the Agents list naming the other; it leaves once over.
- Found by the real-binary test: `lsof` lives in `/usr/sbin`, which a PATH without the admin folders misses, so it's found by its full path first.
- Tests: `where_two_trees_meet_is_said_with_both_names` and the parsers' (`clash::tests`), `a_port_one_agent_holds_and_another_wants_is_said_with_both_names` and `a_database_two_agents_write_is_said_with_its_name` (real Python children binding a real port and holding a real file), `pty_two_agents_on_one_port_are_named_before_it_fails` (the real binary, stand-ins started from the palette). Tour scenes 316–318 (`agent_clashes`), reviewed by the ui-expert: the title now names both agents first ("Codex and Claude Code both want port 3000"), since a full bar cut "which Claude Code holds"; both rows say it in one shape; commands are cut to the program and its first words, as an interpreter's `-c` code was printed whole. Left from the review: the rows' line in the quiet colour, not the warning one; a clash doesn't lift its agents out of IDLE; the "<1m" column ending short of the others (seen before).
- Unverified: the Linux `/proc` path runs only on CI; a failing server that exits at once (`EADDRINUSE`) between two looks is missed, since only living processes are seen; real dev servers (vite, rails) and real agents' children. The bar's message is cut where the bar is full; the inbox and the rows keep it whole.
## 2026-12-14 · Ctrl+J is an agent's new line again

- Found: in a Terminal tab where `claude` (or another agent) was typed, Ctrl+J was Cellix's own terminal toggle, since only a tab Cellix starts as an agent was spared it, and it closed the pane. A key bound to Ctrl+J (as an imported VS Code binding to close the pane) did the same in any agent's tab. Cellix Desktop does no key handling of its own for it.
- Now an agent in front of a shell (named by its command, or reported by its hooks, from the moment it runs) and every agent's own tab are sent Ctrl+J as a new line whatever it is bound to. A shell at its prompt keeps the toggle.
- Test: `ctrl_j_reaches_an_agent_as_a_new_line_and_never_closes_the_pane` (ledger `ctrl-j-new-line-in-agents`). Unverified: a real Claude Code in Desktop's chat.
## 2026-12-14 · Pictures pasted in Desktop reach Cellix over SSH

- Reported with 0.36.0: "Through the Desktop app I cannot copy images from local to SSH". Not a regression: Desktop never sent pictures. Its terminal (alacritty) answered Cellix's question about paste events (DECRQM 5522) "not recognised" and dropped egui's `PasteImage`, so a copied screenshot pasted into an agent's tab went nowhere, a Finder-copied picture pasted only its name, and Paste from Clipboard on a comment's card said "Over SSH the clipboard here is the far machine's…", which is the message the person saw.
- Desktop now has paste events for its own Cellix clients, as Ghostty does (`desktop/src/terminal/pictures.rs`): it answers the question, notes mode 5522, and takes Cellix's reads out of the output. Text still pastes as bracketed text. A picture (copied, or a picture file of a Finder copy, read here, up to 20 MB) is offered with a one-time password and sent in chunks; Cellix keeps it in `.cellix/pasted` and pastes its path. Files that aren't pictures, or are too big, stay, and the banner names them. Where Cellix runs on this Mac a Finder copy pastes as its paths.
- Paste from Clipboard (a comment's picture button, a page's) in Desktop asks Desktop for the picture with a read that carries no password; Desktop answers only within 5 s of a press in that tab, and only with a picture. Ghostty and kitty keep their message.
- Tests: `over_ssh_a_pasted_picture_is_kept_here_and_pasted_as_its_path` and `paste_from_clipboard_over_ssh_asks_the_terminal_that_hands_it_over` (ledger `desktop-ssh-picture-paste`, `desktop-ssh-paste-from-clipboard`); Desktop's `a_picture_pasted_into_cellix_over_ssh_arrives_as_a_picture` runs the real CLI with `SSH_CONNECTION` set and pastes a copied picture and a Finder copy of a picture and a PDF through the terminal widget, plus unit tests of the protocol in `pictures.rs`.
- Unverified: a real SSH machine and the real Mac clipboard (the tests use a stand-in clipboard, never the machine's own); a Vitrine console session; the menu's Paste from Clipboard driven through Desktop's window end to end (the CLI test drives it through the App, the Desktop unit test the unprompted read).
## 2026-12-14 · Desktop finds agents with the login shell's PATH

- Reported on 0.36.0: on a Mac where `claude` and `codex` ran in the terminal, Desktop listed no agents. Desktop opened from Finder or the Dock has launchd's PATH; it added a fixed list of guessed folders, which has none of nvm, fnm, asdf, pnpm, n, MacPorts or what shell startup files add, and `integrations::on_path` said no.
- Desktop now asks the person's login shell once as it starts, as VS Code does (`crates/cellix/src/shell_path.rs`, which Desktop compiles by its path): `$SHELL -l -i -c` printing PATH between unique markers, from the home folder, stdin empty, in a session of its own, five seconds to answer, then it and what it started are ended. The shell's PATH goes before the guesses (now also asdf shims, pnpm, nvm's versions newest first, MacPorts); the local client gets it with `CELLIX_SHELL_PATH` (`read` or `failed: why`), which its broker, hosts and agents inherit. A broker started with a thin PATH and no `CELLIX_SHELL_PATH` (as launchd would) asks itself.
- The Agents tab's Start: with no agent Cellix knows on PATH, one row says what it looked for and where ("No claude, codex or other agent in /usr/bin:…", cut with a "…", with "copy" at its end) and a press copies all of it for a report, where it said "No agents turned on"; where the shell's PATH couldn't be read it says so under the list, "Couldn't read your shell's PATH" in the warning amber with "Agents installed by nvm or similar may be missing" under it at a role note's pitch. Tour scenes `14-agents-none-found` (and `-hover`, `-light`, `-cells`); the ui-expert's review moved the row to the notes' grey with the "…" and "copy", the note from coral to amber and its second line closer, all done. Left from it: HOW IT WORKS still says "Pick an agent under Start" with none to pick; the cells picture comes out blank (its text is right); a narrow cells pane cuts the note's end.
- Tests: `the_path_between_the_last_markers_is_read_whatever_startup_files_print`, `the_shells_path_comes_before_the_guesses_and_a_chosen_folder_before_both`, `a_thin_path_takes_the_login_shells_and_finds_the_agent_it_has` and `a_login_shell_that_never_answers_falls_back_and_says_so` (a real stand-in login shell that puts a stand-in `claude` on PATH, and one that hangs with a child holding its output), `the_local_client_runs_with_the_login_shells_path` (Desktop: the local client found the stand-in, and was told when the shell hung), `with_no_agent_found_start_says_where_it_looked_and_that_the_shells_path_was_missing`.
- Unverified: a real person's zsh with oh-my-zsh, p10k's instant prompt and nvm started from the Dock; tcsh, whose `-l` must be its only flag, and nushell fail the ask and fall back with the note. Settings › Integrations still says "not installed" without the note.

## 2026-12-14 · A workspace over SSH finds agents with the login shell's PATH

- Reported on 0.36.0: creating a new workspace on an SSH machine (a Linux cloud desktop) listed no agents. Each SSH workspace runs its Cellix as `ssh host 'exec sh -c …'`, a shell that is neither a login nor interactive, so `~/.profile`, `~/.bashrc` past its interactive guard and `~/.zshrc` never run: `~/.local/bin`, nvm and npm-global were missing, with only the system's folders and Cellix's own install folder on PATH. A workspace that did find agents was one opened through a guest's console, where the line is typed at an interactive login shell's prompt and later channels start from it, or one whose agents were already running, started from a terminal's Cellix.
- Desktop's Cellix (`--desktop`, `--desktop-pick`, `--desktop-attach`), here or remote, now does what the broker does: started with a thin PATH (nothing but system folders, the guessed install folders and its own folder) and no `CELLIX_SHELL_PATH`, it asks the login shell for its PATH before anything else and runs with it merged in, so detection, starting, the broker and hosts it starts, and Terminal tabs all have it. A Cellix started from a terminal, or by a Desktop that asked already, isn't slowed.
- Test: `desktop_with_a_thin_path_lists_the_agent_the_login_shell_has` (PTY): the real binary in `--desktop` mode with `PATH=/usr/bin:/bin:/usr/sbin:/sbin` and a stand-in login shell as `SHELL` that puts a stand-in `claude` on PATH; the shell is asked from home, and Start lists Claude Code. Runs on Linux and macOS.
- Unverified: a real Linux cloud desktop over SSH; a broker started by 0.36.0 keeps its thin PATH until it ends (its team agents too), and only a client started after the upgrade asks.

## 2026-12-14 · Flaky tests under load, and a bar message cut mid-word (flaky-and-bar)

- Bar: on cells, a status message that ran out of room beside Compass's "N need you" was cut at the cell where the room ended, mid-word ("open t"), with no ellipsis; painted words were already clipped with one. It is now cut after a whole word and ends with "…" (`cut_at_word`, app.rs). Test `a_long_message_beside_compass_is_cut_at_a_word_with_an_ellipsis` (100 columns, tracked project, long message). The PTY's missing cell inside the word ("pic ure") was not reproduced in the App test; the cut-at-the-limit was.
- `a_watcher_neither_sizes_the_program_nor_counts_as_seeing_it_end`: a dropped Receiver keeps its connection until the next output reaches it, so the host (which tells EXITED 100 ms after the program ends) could still count the person as there and let go. The test now types a line through the watcher and hears it back before it ends the program.
- Desktop `global_compass_reads_the_machine_tracking_file...`: its deadline for the real binary's start and Compass read was 10 s, now 90 s (still a condition with a deadline).
- `the_mod_passes_its_own_tests_in_claude_code`: not reproduced (load 26, six at once); a run that fails with test failures still fails at once, only a `claude` that never ran the tests is asked again, up to three times.
- Unverified: none of these four reproduced a failure, so the causes for the Desktop and mod tests are not confirmed; full verify not run on this tree.

## 2026-12-14 · cellix-wire's types: the server and its clients' protocol (to-do #79, chunk A step 1)

- New crate `crates/cellix-wire` with every type the plan pins (`docs/plans/server-client.md`, Appendix A, now committed): `Hello`/`Welcome`/`Refused`, `ClientMsg`, `ServerMsg`, `Display`, `Input`, `Paste`, `Chrome`, `WireCommand`, `Summary` and its parts, `Frame`, `ScrollHint`, `CellRun`, `PaintEdit`, `GridMeta`, `BitmapHead`; framing (`[kind][u32 BE length][payload]`, `m`/`z`/`b`, unknown kinds passed over, 64 MiB cap, deflate from 1 KiB); `Conn`, `Pipe` (in memory, through the real codec), `Stream` (a reading thread over a socket or a child's stdio, optionally `armor`ed as one base64 line a frame for a console); `ledger::Sent`/`Held` for pictures. `grid::encode`/`apply` are declared and come in step 2.
- Added beyond the plan's lists, for the other chunks: `ClientMsg::Hello` and `Redraw`, `ServerMsg::Welcome`, `Refused`, `Workspace(WorkspaceAsk)` (what the App asks of the terminal client's workspaces) and `Display(DisplayChange)` (smooth scrolling, row height, interface size changed); more `WireCommand`s (`Say`, `ShowAgent`, `Attend`, `Dismiss`, `Answer`, `ReviveAll`…); `StatusRoom::tail` is an `Option`; `Frame::regions` is left for chunk E to add.
- A message a newer peer added, with data, reads as `Unknown` (MessagePack keeps a variant as a map of its name, which serde can't pass over, so `decode` reads it again by its bare name); a connection takes a message it can't read at all as `Unknown` and carries on.
- `cellix-render` gains a `serde` feature (a bitmap goes by id, without its pixels), `GridParts`, `Grid::to_parts`/`into_parts`/`from_parts`, and `band_key`/`row_key`, moved from `cellix-term`, which re-exports them.
- Tests: `crates/cellix-wire/tests/codec.rs` (every message through a pipe and a stream, plain, deflated and armored; a newer peer's message, shape and reason; a grid's parts crossing the wire equal field for field). The plan's ledger tests come with steps 2–4.
- Next: encode/apply with scroll hints and paint edits, the bitmap ledger's test, the golden encoding, `wire_sizes`.

## 2026-12-14 · Views in the App, step 1: each window's state moved into `View` (to-do #78, B1)

- The server plan's state split (docs/plans/server-client.md §3.2): the 66 fields that describe one window rather than the workspace (its size, measure and theme, the pointer and hover, gestures under way, the overlay and completions it opened, the sidebar's arrangement, the wheel and blink, what the client's chrome asks of the status bar, the hand-offs back to its terminal, and where its last press landed) moved from `App` into `app/view.rs::View`, reached as `app.view.<field>`. Everything else stays on `App` and is shared.
- Mechanical: `self.<field>` inside `impl App` and `app.<field>` everywhere became `self.view.<field>` / `app.view.<field>`, by a script that skipped comments and literals; the compiler found the rest (chains split over lines, `spaces.app()`, the snapshot example). No behaviour changes; there is still one view.
- Tests: none new; every existing test passes unchanged except for the field paths. Next: the pinned view methods (`add_view`, `with_view`, `draw_view`…) once `cellix-wire`'s types land, `Overlay::Confirm` to a shared `App::asking`, the sizing gate, two-entry width caches and the four two-view tests.

## 2026-12-14 · cellix-wire's frames: encode, apply, scroll hints and the picture ledger (to-do #79, chunk A steps 2–3)

- `grid::encode` takes the change from the last grid sent to the next: runs of changed cells with a style table, the paint list as kept front and back with the middle put (each item decoded alone, an unknown kind standing as an empty `Strips` so places still count), and the grid's other parts only when they changed. `grid::apply` makes the client's grid equal, field for field, and refuses a frame that doesn't fit before changing anything. `grid::Sender` (per client, on the server) numbers frames and sends nothing when nothing changed; `grid::Mirror` (the client) checks each frame's base.
- A scroll hint moves the base's cells in the area first, its columns only (`grid::shift`, so a sidebar isn't sent again, where the plan said `Grid::scroll_rows`, which moves the whole width; the plan is corrected), and its paint that starts in the area (`Grid::scroll_paint`, new in cellix-render, keeping runs kept to rows on what's left of them). Three lines of a file scrolled beside a sidebar send only the three new rows.
- Pictures: `ledger::Sent::name` gives the headers and bytes of pictures a frame names that the client lacks (deflated over a remote link) and, past the budget, the oldest it doesn't name to forget; `Held` keeps them and gives the frames' images their pixels. Steps 2 and 3 are one commit, since the ledger's types and code came with step 1.
- `Display::cell` and `rows_tall` say what the lead pinned: the grid's own cell after Interface size and Row height, and the exact ratio used, from which the server's type row is worked out.
- Tests (`crates/cellix-wire/tests/frames.rs`): `a_client_grid_equals_the_server_grid_after_every_frame` (60 seeded runs of 80 random edits: text with wide and combining letters, every paint kind, pictures under a small budget, every meta field, scrolls true and false, resizes, the client asking for a whole frame; it counts that scrolls, whole frames and paint were all tried), `a_scroll_sends_only_the_rows_that_came_into_view`, `a_picture_crosses_once_per_client`, and a refused frame and a missing picture.
- Asked for by the terminal client (chunk C) and approved, `MINOR` 1: `ServerMsg::View(ViewFacts)` (the status bar's paint range and items, the Agents layout's rail and session, whether an overlay is open, what's settling), sent before the frame it goes with when it changed; `Summary::context` and `changes`; `WireCommand::Run` (a command by name), `Quit`, `OpenWorkspace`, the three project-harness commands, `StartAgent`, `ClearFinished`, `CloseWorkspace`, `KeepKeysInFile`. Every new field has `#[serde(default)]`. `Summary::status` stays.
- Next: the golden encoding and `wire_sizes`.

## 2026-12-14 · Several windows on one workspace (#78, B1 steps 0 and 2)

- Added the view API in `app/view.rs` from §7.2 of the server plan. Each window has its own layout, measure, theme, menus and clipboard. The client animates a steady frame. The workspace summary reports the same context usage and Git changes as the local bar and Agents column.
- The last window to type, paste or press sizes the side pane's programs. The other windows draw the same sessions clipped to their panes.
- Moved workspace confirmations to `App::asking`. All windows see the question, and the first answer closes it everywhere. The dialog tests now check the shared question and answer through input events. Checking the old overlay alone would have missed a dialog that stayed open.
- The four tests in §6.2 cover two sizes sharing edits, separate menus, a shared Save question and the size of a real shell. A fifth tests that pasting while Save is open leaves the other window's palette intact.
- Reviewed six tour scenes covering the Explorer menu and Save, Quit, Delete and Discard questions. Two identical captures of `06-menu-explorer` showed that the air checker mistook the tops of the letters in GET STARTED for a line. Accepted that finding for this scene alone.
- Still to verify with the server and client are the Agents column, quit result and a gesture aimed at a tab that another window closed. Next are two-entry caches for pages, comment rows and the minimap.

## 2026-12-14 · Reuse two window widths (#78, B1 step 3)

- Pages, comment lists and minimaps keep two layouts. Minimap keys also include the sheet colour. Page refreshes and newly available syntax colours invalidate both affected entries.
- Two App tests alternate widths on the cell and pixel tiers. The comment test counts layouts. The Markdown test checks that each view reuses its rows and minimap until an edit, then rebuilds both.
- The tour measured 6 px above the capitals inside the Comments filters in both the dock and side pane. Raised the top of those outlines by 0.06 rows while keeping the foot in place.
- Different font measurements and changes of page appearance can still trigger layout. Live client coverage waits for the server. Next are the golden wire encoding, scroll validation and frame measurements.

## 2026-12-14 · Check the protocol encoding and validate scroll frames (#79, A step 4)

- Recorded a new protocol 1.1 fixture with a greeting, key, summary, view facts, bitmap and two frames. The tests compare the encoded bytes and reconstruct the grid. They also read a newer message and the next known one on the same stream, and keep the position of an unknown paint item.
- The scroll regression reproduced a client accepting a frame that retained paint lost in the scroll. The client now checks the shifted grid before committing it. Invalid front, back and combined ranges leave the grid and sequence intact and a valid retry succeeds. This adds a temporary grid copy on scrolled frames.
- Added `Stream::set_deflate` and `ViewFacts::transfer`. The latter defaults to false for an older peer. Tests cover changing compression and both forms of the transfer field.
- Server integration remains to be tested. Next is measuring the wire against terminal tiles on the same grids.

## 2026-12-14 · Measure grid frames against terminal tiles (#79, A step 5)

- `crates/cellix/examples/wire_sizes.rs` drives the App and compares the same grids over the local wire, the deflated remote wire and the pixel backend with Unicode placeholders. Both wire streams must reconstruct every grid. `CELLIX_WIRE_FIXTURES` writes a session and a whole frame per step for client tests. B1 already added the wire dependency.
- This worktree at 113 × 29 cells of 17 × 37 px produced the following byte counts.

  | Step | Local | Remote | Tiles |
  |---|---:|---:|---:|
  | First frame | 25,229 | 3,310 | 285,793 |
  | Caret right | 648 | 648 | 35,874 |
  | Type a letter of `let` | 3,563–6,434 | 1,182–1,482 | 54,462–125,311 |
  | Wheel in code | 938–1,292 | 460–992 | 49,597–66,608 |
  | Open README with a picture | 4,073,751 | 125,833 | 331,009 |
  | Wheel on the page | 642–5,762 | 642–1,489 | 56,802–76,510 |
  | Idle after Review | 0 | 0 | 0 |

- The first redraw after opening code changed one paint item (246 bytes). A steady grid sends nothing, tested on both links. The picture went once. A typed letter still misses the 1 KB remote target, with 13–33 changed cell runs and 14–37 replacement paint items.
- Unmeasured are direct placement, live SSH latency, terminal-browser and LaTeX. Next is B2, starting with the workspace server core.
## 2026-12-14 · Fan-out's plan and Run as fitted to Now and Give

Merging release/0.37.0 (harness-fanout, acp, setup-words, parallel agents) into the Now and
Give branch: an approved plan's steps out with the roles, which fan-out showed as a **Plan**
row under Work's State, now stand in Now's card under **Doing**, a step a row with which tab
holds it, then quietly what started together and how the roles work; State (under Harness
settings) and the header's tag still say "Working on steps 1 and 3". Its **Run as**
(subagents or a team) stays in the question Give asks in the foot, beside its buttons, the
question saying what the choice changes, as fan-out built it. Fan-out's tests open the
reviewer and the tester by their own Open in, after the lead from its role (Team's ticks and
Open 2 sessions went with #61), look for the steps in Now, and press Give where they pressed
Assign…; its scenes 310 to 312 do the same. Unverified: a real plan's steps beside to-dos
given out, which Doing then lists one after the other.

## 2026-12-14 · remote-handoff merged with release/0.37.0's fan-out

- One plan bar: the Run as row (subagents or a team, #24/#25) above, and Send back · Approve on… · Approve on the button row. `click_plan_bar(x, y)` takes the Run as choice first, then the button row, and does nothing while a plan is on its way to another machine.
- How they combine: a plan sent to another machine runs there whole, by the agent started there, so fan-out to the harness's roles here doesn't apply. `Decision::Elsewhere` isn't `approved()` (that would fan it out), and `edited()` gives nothing for it; the window keeps it as approved from its own text (`finish_plan_as`, `keep_plan(path, Option<&str>)`).
- From ui-expert's look at the merged bar: Run on… is now **Approve on…**, so both ways of approving share the verb and nothing beside the Subagents | Team choice says "Run". Left for the fan-out's owners, from the same review: its sentence stands half a row off the bar's grid (lifted on purpose to group with its choice), and the chosen segment is filled as Approve is, so the bar shows two accent fills. Scene 311 takes Approve from the palette now, since "Approve on…" stands left of Approve on the same row. Scenes 311 and 312 have air findings on Manage harness's "Working" and "Not started" that aren't in the baseline and aren't this merge's.
## 2026-12-14 · Merging desktop-ssh-workspaces with release/0.37.0: two Desktop tests

- `finder_lists_agents_and_attaches_to_a_terminal_agent_after_hangup` waited for "Getting Started". The release's welcome now lists the agents it finds under the walkthrough's first step (the PATH work finds the test's ~/.local/bin fixtures), which pushes the walkthrough's foot, "Read the Getting Started guide", below the test's 32-row terminal. It now waits for Start's own "Start an Agent" row, which an empty window always shows. This branch touches neither the CLI nor that page; it isn't a timing change.
- `global_compass_reads_the_machine_tracking_file_and_escape_restores_the_editor` failed in the lead's merged run with "Compass is unavailable" and passed in three runs here, alone and in the whole suite. Desktop sent the show-Compass key once and only waited; the editor drops it while it isn't ready (an open dialog, a busy moment under load), and Desktop never asked again. Hiding was already repeated until acknowledged; showing now is too, every 300 ms while Desktop's Compass page waits, and stops once shown or left. Test: `compass_asks_again_until_the_editor_shows_it` (ledger `desktop-compass-asks-again`): a stand-in editor that lets the first show go by.
- Unverified: which moment the editor wasn't ready in the lead's run; that run isn't reproduced here.

## 2026-12-14 · Polish from the 0.37.0 reviews

- The plan bar's chosen segment (Subagents or Team) is the selection's quiet band, not the accent (`draw_segments_quiet`, also used by Manage harness's Run as), so Approve is the bar's one primary fill. Its sentence stands on the bar's own rows (no half-row lift); the choice and its line under it are lowered a quarter row. Manage harness's Give question lowers its controls half a row, so they have half a row clear of the sentence and of the sheet's edge.
- Manage harness's state tag ("Working", "Not started", "Lead failed") has 10 px of air either side of its words wherever columns are narrow, and a taller chip, so the words keep 8 px from its edge. The eight baseline findings for it are gone from `harness/air-baseline.json`.
- A Compass recommendation's More (Less) is a ghost "⋯ More" at the right of the Give row, as the approved board has it; Give is the row's one filled button.
- An agent's row says where it meets another agent in the warning colour (`Row::warn`), as the attention lines do.
- Unverified: scenes 236, 237 (the tour timed out before them), and other pages that use the tag chip (Review's role tags), which are slightly taller.

## 2026-12-14 · Cellix 0.37.0

- Released with to-dos #57 (Give to everywhere, Manage harness's Now, Setup's choices explained), #21 (a worktree per agent merged back through Review, collisions named, plan steps fanned out, subagents or a team), #30 (Approve on… another machine, conversations kept through every move, ACP agents), and the person's Desktop reports: agents found through the login shell's PATH locally and over SSH, pictures pasted into SSH workspaces, Ctrl+J a new line again, one workspace through a link, connecting states, and Compass's show asked again until it opens. Also: PTY tests run with a home of their own, a bar message is cut at a word, and four load-only flakes steadied.
- Integrated on `release/0.37.0` by `merge --no-ff` of each agent branch, one verify per conflicted merge; two branches (remote-handoff, desktop-ssh-workspaces) were merged with the release by their own agents where the conflicts were real code.
- Unverified by hand: real Claude Code/Codex in a worktree, a real ACP agent, a real SSH machine for Approve on… and Move to Machine, Desktop on the person's other Mac. The hand checks were skipped for this release at the person's word.
- Left from the last ui-expert pass: card padding and the Run as hint's contrast on the plan bar, the Now card's error text contrast, the Give focus ring past the content edge, the clash rows' age column. Next: #77 (Cellix as a server) and #81 (Desktop's native surfaces), handed to Codex for 0.38.0.

## 2026-12-14 · 0.37.0's CI: Desktop's own ledger entries, and the Windows CLI

- CI failed on the release commit twice over. Its Linux check proves each passing feature from the workspace's test log, and six entries name tests in the `desktop` crate (`desktop-one-workspace-home-when-chosen`, `-workspace-through-a-link`, `-connecting-rows`, `-couldnt-connect`, `-local-login-shell-path`, `-compass-asks-again`), which only the `desktop` job runs. Those entries now say `"where": "desktop"`: the check job skips them and the `desktop` job on Linux proves them from its own log, as verify does here from its combined one. And the Windows CLI didn't build: `handoff::start_here` read `Held::socket`, which only Unix's host has; without Unix `Held` has no values, so that branch is now `match held {}`.
- Unverified here: the Windows build itself (cross-compiling zstd-sys needs MSVC); CI checks it.
## 2026-12-14 · Accept and Reject over a formula

- A press on a suggestion's Accept or Reject drawn over a typeset formula (or any picture) did nothing: the pointer on a figure's row raised the picture's own Comment button, which replaced the suggestion's buttons in both the drawing and the press (`picture_comment` is checked before them). The rule now is that what is drawn on top takes the press: `picture_comment` gives way when the pointer is on a suggestion's buttons.
- Test: `accept_and_reject_drawn_over_a_formula_take_the_press` (ledger `change-chips-over-formula`) for a display formula under the suggestion, an inline formula, and a deletion after a display formula, with Accept and Reject each; `a_press_on_a_formula_away_from_the_buttons_still_opens_it` for the unchanged press on the formula.
- Unverified: a tour scene (none shows suggestions on a page with a formula); the real terminal.

## 2026-12-14 · 0.37.0's CI on macOS: New Workspace's path note, and a port the askpass test reused

- macOS CI failed in `the_folder_finder_creates_a_folder_a_typed_path_names`: its temporary folder is long, and New Workspace's note "Makes <path>" was cut from the left as a whole, so "Makes" went first. A note that names a path after its words now keeps the words and cuts only the path; the test accepts the whole path or a left-cut one, as long as "Makes" stays.
- Desktop's `askpass_ignores_wrong_token_then_redeems_only_once` failed there on its last line, which connected to the closed listener's port expecting a refusal: another test's listener had been given that port. `serve` owns the listener and its thread has returned (`t.join()`), which is what proves the secret is redeemed once; the connect is gone, with a comment saying why.

## 2026-12-14 · Merge the 0.37.0 release into the server branch

- Integrated `main` at `8445daa3`. The new Give, handoff, plan and to-do controls use the active window's view. A pending assignment stays with the workspace. The wire crate now follows the released workspace version.
- Preserved every release ledger entry, including six Desktop entries, and appended the 16 server and view entries. Kept the New Workspace path note and the PTY suite's per-test home directories.
- Live multi-client rendering still awaits B2 and C. Next is the workspace server core.

## 2026-12-14 · Give the selected to-do priority room and keep the caret in the dialog

- The merge tour showed the ring touching the tail of “High”. On a 50 px row the ring was 25.4 px tall for a 37 px line. The selected segment now reaches the normal control height. Clear the editor's caret before drawing the form so only a focused field can place one.
- Extended the priority and keyboard deletion tests. Both failed on the old form. Reviewed the dark, light, narrow, scrolling, heading and deletion scenes. The air baseline records only reviewed overlaps from the minimap, background content behind menus and dialogs, and the narrow dialog corners. Removed the old priority findings.
- Real terminal windows remain unchecked. Next is the workspace server core.

## 2026-12-14 · One workspace core for multiple clients (#78, B2 step 1)

- Connected the server core to the real views, frame sender and bitmap ledger. It drains route requests, polls and ticks the workspace, relays per-window messages and limits each client's outstanding frames independently. The greeting sets compression and sends all display settings before drawing.
- OpenFile resolves relative names in the workspace. Ctrl+Q, palette Quit and a quit request let just that client go when another remains. A last client sees the save question and receives its quit result before goodbye.
- All 13 focused tests passed through the server and its input adapter. The idle inbox test first caught summaries sent just because an item got older. Comparing at the previous send time stopped those updates.
- The tests use in-process connections. Next is the headless loop and signal handling, followed by the socket route, stdio bridge and process tests.

## 2026-12-14 · Run the workspace without a terminal (#78, B2 step 2)

- Added the headless wake pipe and loop. It creates the workspace on demand and writes state on SIGTERM, SIGINT, shutdown or route loss. The signal handler only sets a flag and wakes the loop.
- The 15 focused server tests passed. An isolated child edited a file over a socket pair and received SIGTERM. Its client saw Bye, its state held the edit and the file stayed unchanged. A stand-in language server survived until the ten-minute threshold, exited and restarted on reattachment.
- The real folder socket and process launch come next. This step has no new CLI entry point.
## 2026-12-14 · Desktop: a kept local workspace whose session ended reopens without asking

- The person's report on 0.37.0: after Keep Running, adpilot came back asking to Reopen folder. Cause: Keep Running saves every open workspace with its session identity, and the next launch rejoins each by it. adpilot had nothing running (no session hosts), so after the quit its broker had nothing to keep and stopped on its own two seconds later (`route::serve`'s `IDLE`); at the next launch `--desktop-attach` found no broker, the CLI answered `missing`, and the pane stopped at "Original session ended · Reopen folder". The cellix tab came back because an agent was running in it. The processes here agree: Desktop started 20:48:36 and rejoined cellix at 20:48:37, while adpilot's broker started 20:50:04 with a `--desktop` client, the person's press of Reopen folder. Not new in 0.37.0: 0.36.0's restore was the same.
- Now a workspace reopened at launch carries `Terminal::reopened` until it settles; `Desktop::reopen_ended`, each frame after the tabs tick, does what Reopen folder does for one whose local session is gone (Missing or Mismatch), once. Retry and a later drop still keep the identity, as before.
- Tests: `a_kept_local_workspace_whose_session_ended_reopens_without_asking_for_its_folder` (ledger `desktop-kept-local-reopens-ended`): a stand-in CLI that answers as the real one does (missing for the saved identity, a new session on open); no frame shows Reopen folder. It failed without the change, with the person's banner. And `keep_running_with_nothing_running_reopens_the_folder_at_the_next_launch` (cli-smoke) does it with the real CLI: open, Keep Running, wait past the broker's idle stop, launch again. A test's local workspaces run `TEST_CLI`, never `cellix` on PATH.
- Unverified: the packaged Desktop by hand.

## 2026-12-14 · Desktop: a kept Vitrine workspace reopens through its console

- The person's report on 0.37.0: after Keep Running, the workspace in the Vitrine guest "Linux" didn't open, with an SSH error. Cause: the launch rejoined it by its session identity, and a rejoin by identity goes over SSH or a command-capable Vitrine connection, never the console (the transport script's `attach` purpose). That guest has a console and no SSH server (`vitrine __reach Linux` says `ssh=0 console=1`, and Vitrine 0.4.3 has no `connect`), so the script stopped with "This guest needs an SSH server or a command-capable Vitrine connection." (exit 69, "Check connection and authentication"). Nothing in 0.37.0's machine check or PATH work was involved, and 0.36.0's restore was the same; no Desktop code treats Vitrine as SSH apart from that route.
- Now a Vitrine workspace reopened at launch opens by its folder, as any Vitrine workspace opens: through the console, preferred where the guest has one, and the Cellix it starts (`--desktop`) joins the broker still running in the folder, the session Keep Running left. Local and SSH workspaces still rejoin by identity.
- Test: `a_kept_vitrine_workspace_reopens_through_its_console_without_ssh` (ledger `desktop-kept-vitrine-through-console`): a stand-in `vitrine` with a console and no SSH, its console signed in at a shell that reports its prompt; it decodes the line Desktop types and answers for the running session. No `ssh` or `connect` call, the line opens the folder, and the tab is that session. It failed without the change, with `connect --help` and "Check connection and authentication". A test's guests go through `bootstrap::TEST_VITRINE`, never the person's Vitrine.
- Unverified: the real guest by hand; the console sign-in itself (the stand-in's console is signed in already). Two Vitrine workspaces on one console-only guest at launch: the second finds the console held and says so until Retry once the first is in (as when opening two by hand quickly); not changed here.

## 2026-12-14 · Cellix 0.37.1

- Released with the two Keep Running reopen fixes the person hit on 0.37.0 (both older than 0.37.0): a kept Vitrine workspace reopens through its console, and a kept local workspace whose broker ended opens its folder again by itself. Built and released from the Mac as 0.37.0 was; no Windows archives.

## 2026-12-14 · Merge the 0.37.1 Keep Running fixes into the server branch

- Merged `main` at `9a17c8ae` after B2 step 2. Desktop retains both reopening paths and their tests. The ledger keeps all 1,717 release entries and the 29 server and view entries. The wire crate follows the workspace version.
- The previous step's first full run timed out waiting for exit in `agents_stopped_by_quitting_are_offered_back_to_resume_their_own_conversations` under load. It passed unchanged in isolation and on the full rerun.
- A real Vitrine guest and packaged Desktop remain unchecked. Next is the workspace socket and `cellix serve`.

## 2026-12-14 · Serve workspace views on the folder socket (#78, B2 step 3)

- Added `cellix serve` and retained `workspace-broker` as an alias. The first client loads the workspace and attaches its App to its own route. The route checks the peer user and passes on any buffered bytes after `view 1`. Its protocol 2 permits protocol 1 discovery. Replacing an old broker requires confirming its protocol. An upgraded server gets a chance to write state before SIGTERM.
- Two socket tests passed in debug and release. A separate `cellix open` changed the view, passive discovery returned its identity and an old editing window was refused. The existing macOS launchd test now finds the process by its new invocation. Its checks of the job and cleanup are unchanged and passed.
- Time to Welcome on this Mac in release was 952 ms on the first process, 69 ms on the next and 117 ms for the alias. Only the warm starts met the 150 ms goal. The first debug launch took 2.29 s, with 2.21 s before main in a temporary trace. Linux peer credentials and replacement of a deleted executable await CI.
- The Keep Running smoke test failed in verify and alone. It launched the built CLI first and reopened with the installed CLI on PATH, whose protocol 1 editing attach the new server refuses. Both launches now use the same local profile and the built CLI through `TEST_CLI`, like the idle reopen test. The original identity and recovery assertions passed unchanged.
- Next is the stdio bridge for Desktop.

## 2026-12-14 · Reach a workspace over stdio (#78, B2 step 4)

- Added `cellix attach --stdio` with console armor, theme and runtime selection. The bridge checks both sources of the identity before connecting. A version refusal leaves the connection open briefly for a requested restart. A wrong identity ends the relay.
- The first discovery check returned an empty list. The server now marks the folder before Welcome. All four process tests passed, including a binary edit, discovery, an armored reconnect and a further edit in the same unsaved buffer. The missing identity and folder cases exited 78 with empty stdout.
- Windows runs an in-process workspace. Windows, actual SSH and the Vitrine console remain untested. Next are the process lifetime, upgrade and agent continuity tests.

## 2026-12-14 · Prove server lifetime and recovery (#78, B2 step 5)

- Seven server process tests passed. An idle server freed its socket and left unsaved edits for the next one. A server claiming major 0 refused the newer client with exit 75, then on request told the original client it was upgrading. Its successor had a new identity and the edits, with the file on disk unchanged.
- The agent test starts a helper through the CLI, clicks Allow through the rendered grid and kills the bridge. After the idle timeout a new client found the same runtime and unsaved edits with no question. The helper answered a new message with its original process ID.
- These tests use stdio and the real session host. The terminal client and its own PTY crash and two-window checks are next.

## 2026-12-14 · Give the terminal one interface to each workspace (#78, C step 1)

- The workspace list, layer and terminal loop use `Space`. The current launch paths still create local Apps. Moved the workspace card layout to the layer so it can also draw from a server summary. Tests retain direct access to local Apps.
- The remote path reads the current wire view data, status positions and transfer flag. A pipe test passed for those fields, a palette command and a single Close Workspace from a tile. The remote connection is exercised only by tests in this step.
- Next is the opt-in in-process server, including PTY and tour comparisons.

## 2026-12-14 · Keep the notification filter clear of the next row

- The workspace tour for C step 1 found a one-pixel gap between the menu edge and the end of a longer permission request in 142. The popup extended 0.30 rows below its items and started 0.08 rows below the top. It now takes exactly one row per item, with the original top offset. Click targets are unchanged.
- The regression test failed at the original bounds and passed after the change. Scenes 140–142 passed air and visual review with about 12 px below the popup. Removed the stale exception for the shorter message. The other 11 workspace scenes had no new findings.
- The tour did not hover an individual workspace in the popup. Next is the in-process terminal client.

## 2026-12-14 · Run a terminal workspace through the wire in process (#78, C step 2)

- `CELLIX_SERVER=inproc` holds each regular terminal workspace in a Core over a Pipe. The window owns animation and shares its tick with the server. Added a comparison of the complete grid with a local App and a Linux CI run of the PTY suite in this mode.
- The PTY runs exposed an initial zoom hint hiding restore messages, extra wakes, missing blink information and the wrong notification text. The split-session test also caught a click on row 22 after the server had moved Stop and Quit to row 23. The window now waits for a frame at the new size. All 107 in-process PTY tests passed.
- Tour scenes 142 and 143 showed the editor through the workspace layer. The server now draws only the foot there, covered by the grid comparison. Both scenes match their earlier local captures apart from the spinner. All 14 scenes passed air. No real terminal or SSH check. Next is the socket client and reconnect.

## 2026-12-15 · Connect terminal windows to a workspace server (#78, C step 3)

- On Unix `CELLIX_SERVER=process` connects over the folder socket, launching a server if needed. A version refusal waits for Restart Workspace. An unexpected loss gets one automatic restart. The client waits for a new frame before accepting input and keeps explicit file requests through a version refusal. Local is still the default.
- Three PTY tests passed for two terminal sizes sharing unsaved edits, restarting after a forced panic without replaying the key, and replacing an older server only on a click. A pipe test covers a compatible version difference, typing during recovery and closing a stopped workspace.
- Scenes 320 and 321 caught a truncated recovery message and a stale success message on a second stop. Both dialogs and status bars passed visual review after the fixes. Accepted the minimap stripe in 321. Real upgrades, SSH and Windows remain untested. Next are the terminal relays.

## 2026-12-15 · Relay terminal events and count attached windows (#78, C step 4)

- Pointer changes, clipboard copies and transfer packets now flush even on a still screen. A focus event reaches the server once. A view's transfer state comes before its first packet. Tested picture reads after a press, refusal in the background, and a real comment card accepting only its own reply once.
- A process-mode run passed 97 of 110 PTY tests. The broker counted the server itself as a window, hiding other workspaces from the next terminal. It now counts attached views and refuses a file open when no window can show it. All 14 targeted process PTY tests passed with the usual launcher, including the launchd check that my first run forced into session mode. The five process tour scenes passed air after this fix.
- Comparing scene 143 with the in-process capture found two rows for one question. The rejoined tab's generic mark now gives way to its agent's hook. The test reproduced both rows before the fix. Unchanged inbox ages no longer cause traffic on the wire. All 20 focused tests passed.
- The default remains local. Step 5 still needs the return notices for a live server, stopped-session recovery and coverage of shared agent and browser routing alongside the original local behaviour. No real SSH or Desktop clipboard checked.

## 2026-12-15 · Terminal windows join the folder server by default (#78, C step 5)

- Unix terminals share the server unless running with `--wait`, a disabled broker or an explicit mode. On reconnect the first window reports unsaved files, waiting comments or running programs. It offers conversations whose hosts died without reconnecting live terminals or replaying old questions.
- Kept the two original routing tests on the local path. Their assertions require independent windows. Added paired PTY tests for the Unix default sharing an agent's open and for two views keeping one answering browser socket. All five tmux checks passed.
- The full PTY run found a missing comment notice and a resize test that read the person's Compass settings. Fixed the notice and gave the raw resize and tile PTYs the same isolated home as Screen. All twelve focused PTY checks passed with the original assertions.
- Two synchronized terminals show the edit in both sizes, the context menu only in the wide window and the save question in both. Independent scenes get separate socket directories so a lingering server cannot carry state over. Reviewed the three air marks in 322 and 324, two on the minimap and one on code underneath the menu. The whole tour and performance comparison remain for release review. Next is Desktop's grid renderer.

## 2026-12-15 · Draw a grid directly into Desktop textures (#79, D step 1)

- Added Desktop's row and band cache and `CELLIX_GRID_OUT` to the snapshot example. Captured a Rust editor and a typeset Markdown page with a table and code block. The test read egui's meshes and textures, drew them into memory and matched both snapshot PNGs pixel for pixel at 1×, 1.5×, 2× and 2.25×.
- The draft test applied its 500 px limit to egui's font atlas, which requires 1024 px. It now applies the same limit to Cellix's bands and consumes the texture updates. All four renderer tests passed, including scroll reuse, scale changes, splitting a wide band and filling the space under the last row.
- Desktop now locks two workspace dependencies. Updated the release helper to carry their versions with the workspace and checked both lock transformations in memory. The two references use dark 90×26 grids at the original 37 px row height. Review found tight spacing above a globe and under a table heading to recheck at live row heights.
- Offline only. Live server frames are next. No physical display or GPU checked.

## 2026-12-15 · Receive Desktop frames over a child’s stdio (#79, D step 2)

- `CELLIX_DESKTOP_WIRE=1` draws a local or SSH workspace from the bridge. Added per-connection frame and bitmap handling, SSH stdout separation, runtime checks, resizing and reconnect with the last grid held still. Shells and console channels keep their terminal.
- Eight focused checks passed, including a real CLI drawing the folder at two sizes. A reconnect test raced its one-second sleep under load. It now signals each phase and also verifies that a welcome alone cannot enable typing. A second test rejects a delta based on the previous connection.
- Captured the editor and List Agents from the real Desktop. Both passed air. Desktop clippy reports nine existing warnings. No live SSH connection checked. Next is direct input and the clipboard.

## 2026-12-15 · Send Desktop input directly (#79, D step 3)

- Forwarded shortcuts, text and IME commits, pointer events, wheel steps, drops and clipboard messages. A click follows the status rows through the spare pixels at the bottom of the window. An inactive tab cannot supply clipboard pictures.
- Moved the picture paste test to the bridge and kept the terminal path in a companion test. Both run the real CLI with SSH_CONNECTION and a test clipboard. The direct link also delivered a PDF. No live SSH connection checked.
- All 15 focused tests passed. The editor and List Agents passed air. Next are sidebar alerts, quitting and Compass from the server summary.

## 2026-12-15 · Follow the server’s alerts, Compass and quit state (#79, D step 4)

- Mapped summaries to Desktop and sent explicit commands for Keep Running, Stop and Compass. A two-client regression showed ShowCompass opened the sidebar. It now draws All Projects in the requesting view and leaves the other window alone. The bridge test opens and closes the page and checks the reported state.
- Both Keep Running scenarios and the machine quit passed on the direct connection. The old CLI stand-in understands only the terminal handshake. It passed in its usual mode. The terminal Compass test explicitly asks for cells and once again stays on the terminal with the opt-in flag set.
- The sidebar no longer adds a fourth dot at a hostname separator. The first Compass capture used the account’s tracking list and may have advanced its last-viewed times. Each Desktop scene now has a private home, and Compass has a sample project with an agent note.
- Fixed the count’s clipped descender and the Back button’s 7 px gap. One capture hit the machine-wide 1024 MB GPU limit after 26 s. The harness now retains logs and propagates the kill. The direct scene waits for the real frame, summary and sample note, completing in 5 s under the same limit. The source of that GPU spike is unconfirmed.
- All four scenes passed air. Updated one existing exception for the dimmed login prompt behind Quit. The mark moved one bucket and is still 21 px from the divider. Next are the CLI probe and setting.

## 2026-12-15 · Draw supported Desktop workspaces directly by default (#79, D step 5)

- Added local and SSH capability probes, terminal fallback for older clients and a saved setting. A shared guest console now carries the selected workspace over a separate channel. The picker test waits for a real grid. Two emulator tests now request the terminal explicitly so they still exercise pixel transfers and scrolling.
- All 172 Desktop binary tests and three library tests passed. The 23 focused tests passed again after sharing argument validation. Live SSH and Vitrine machines remain unchecked.
- Reviewed Settings, Cellix, Compass and the guest scenes. Enlarged the guest picker rows after the review found 4 px by the search caret and 7 px above the icon. The three retakes passed air and visual review. Next are scene isolation checks and a comparison with the server’s actual grid.

## 2026-12-15 · Charge GPU memory to the guarded processes

- The two Compass jobs killed at 29 s and 26 s had Desktop windows (PIDs 88122 and 98166). WindowServer recorded their exits at 01:25:02 and 01:26:02. The old guard logged only the limit for 137 and saved snapshots only for timeouts. Its check subtracted two machine-wide readings. A separate scene held about 42 MiB of IOSurface mappings as that counter jumped by over 1 GiB.
- With no scene running the locked machine went from 304 to 1610 MiB at successive minute ticks. At 01:45:00 loginwindow and Vitrine began GPU work alongside the already running installed Desktop. The old logs cannot assign the extra bytes to one of them. A guarded shell spanning 01:47:00 now completed with zero GPU bytes while the machine exceeded 1.4 GiB.
- The guard samples the same descendant PIDs as its memory check using macOS footprint, logs per-process charges on a kill and keeps the 1024 MiB limit, GPU reset check and window lock. Tests cover a large outside client, a large child, a shared surface and one byte over budget. Compass and the guest editors passed air. Next is protecting the account’s home across scene helpers.

## 2026-12-15 · Read All Projects in the window’s own home

- The private-home tour exposed a terminal window stuck on “Reading each project…”. The server read its projects, but the window never collected answers from the reader that owns All Projects and the shared inbox. The new PTY failed there before the fix. With the front window polling its reader, the project appeared and its last-viewed time advanced in the test home in both process and in-process mode.
- Both tour runners now give helpers and scenes a private home, configuration, cache and socket directory. The harness tests an inherited environment, explicit overrides and a symlink back to a stand-in account’s settings. The two TeX builds use disposable copies of cached package files and skip links.
- Reviewed the two-client menu, editor, project pages, Compass and notifications, plus Desktop Compass and guest captures. No account data was visible. Replaced shallow count pills in the terminal with the plain coloured counts Desktop uses and gave the Compass status icon more height. All seven Compass and notification retakes passed air and review. The pilot also found two layout scenes aiming at the table icon and crowding in the layout controls. Address those next, then D step 6.

## 2026-12-15 · Keep the layout tour independent and give controls room

- A narrow scene inherited the wide scene’s four sessions. Each explicit tour cache now supplies its own server socket directory unless the scene names another. Two controls in the tour still aimed at the table icon. They now follow the Layouts icon. The header scene explicitly opens queue.rs and checks its name.
- Shortened the menu thumbnails and cleared the branch label’s second background. Centred the file label and selected agent name and gave Start session a taller chip. The menu regression and three layout tests passed. The agent label has 9 px above and 8 below in the final wide capture.
- Reviewed eleven scenes and the retakes. The six new air exceptions mark a blank part of the approval banner’s edge over 410 px from its words. Removed old exceptions for the corrected controls. The existing Settings search, keycaps and Right segment still have tight spacing to address in the release review. Next is D step 6.

## 2026-12-15 · Compare the Desktop pane with a live server

- The new Desktop smoke test starts the built CLI through the stdio bridge, opens shipment.txt and waits for its words on a grid of the requested size. It compares every pixel of that row from the pane’s egui meshes with a fresh raster of the received grid.
- All six grid painting tests passed, including repeated frames and the four offline scales. The check runs without a window. Live SSH and Vitrine remain unverified. Next are optional control regions on the grid.

## 2026-12-15 · Describe the controls on a grid

- Buttons, chips, fields, panels, popups and washes now record the bounds and the paint they own. Desktop requests the list. Terminal views still share the same cells and tiles. Insertions, scrolling and covering paint remap the ranges.
- The scroll test originally placed centred text where its conservative left edge fell outside the scroll area. Moved the button inside that edge and kept the expected paint sequence. Stopped the redundant workspace run built with the old fixture.
- All 152 focused render, terminal and protocol tests passed, including a newer control beside a known one and the unchanged 1.1 fixture. All 19 server and in-process checks passed. Next are explicit tags on tabs, menus and other view controls. Desktop still paints the original ink.

## 2026-12-15 · Mark the controls owned by each view

- The grid describes editor and side pane tabs, menus and their rows, the palette, dialogs, tooltips, list rows, scrollbars, dividers, images and status items. A divider with no ink of its own still has a hit area.
- Verified that a menu item keeps its identity on hover and its menu stays in one window, while a shared save question includes its buttons on both grids. All 32 focused tests passed. These tags leave the drawing unchanged. Next is Desktop’s native drawing and the Motion setting on the wire.

## 2026-12-15 · Draw controls and their feedback in Desktop

- Desktop now interleaves native shapes and shadows with cached runs of the server’s text. A press or hover responds before the server replies. Menus fade in over 100 ms. Turning Motion off in one window reaches both clients in the new test. Protocol 1.2 replays the original 1.1 fixture too.
- The first palette image had square patches behind its rounded corners and only 4 px under the search hint. A regression failed on the changed corner colours. Keeping the sheet’s original ground fixed it. The field now has 11 px above and 10 below, and the selected row has 12 and 9.
- The raster comparison and 17 focused Desktop tests passed. Reviewed seven scenes and four retakes. Air passed after accepting four marks on code behind a menu and one within the letters of GET STARTED. The review found an empty strip where the terminal draws the Agents list. Address that next, then the native browser. The full tour and performance comparison remain.

## 2026-12-15 · Use the width beside Desktop’s project list

- The new test reproduced a 38-column blank strip in a 130-column Agents layout. Direct Desktop windows have their own list, so the four panes now use all 130 columns. A terminal still reserves the same space for Workspaces.
- Seven layout tests passed. The Agents and Pair scenes passed air with no marks, removing eight obsolete Pair exceptions. Next is the browser pane. The release tour and comparison are still ahead.

## 2026-12-15 · Space the selected pane icon and the Agents file name

- The pixel test measured 3 px over the selected agent icon and 4 below. Making the chip taller crowded the toolbar rules instead. A full-height highlight left 2 px beside the globe. Desktop now shows selection in the icon’s accent colour. The test checks that colour and the distance from the toolbar edges. The Agents file chip has 8 px above the name and 9 below.
- Ten layout tests passed. The test locates the actual painted name since proportional letters can occupy fewer terminal cells than the string has characters. Next is the browser pane and then the ACP conversation.

## 2026-12-15 · Browse and comment on a page beside the file

- Direct local macOS windows can open a private WebKit pane with history, an address, element inspection, comments, screenshot evidence and Take over. Other clients keep their existing browser path. Protocol 1.3 replays 1.1 and 1.2. A recorded older greeting leaves the browser off.
- The first visual check reentered the window loop. Asynchronous snapshots exposed a number where Desktop expected a boolean, which lost all page state. Both issues are fixed. The scenes load offline HTML, select the real shipment button, and include the native snapshot in the capture. The two accepted air marks are the gap between c and h in Orchard. Review confirmed the corrected selector hint.
- Three protocol, 14 app and three Desktop tests passed, including a real ACP turn with a separate unsent draft and takeover across a reconnect. Live websites and Safari’s external inspector were not exercised. Next is inline file review and context in the ACP conversation.

## 2026-12-15 · Review a file change beside an ACP conversation

- The workspace keeps the conversation, file references and inline reviews when a window leaves. Desktop draws the tool cards, input and buttons alongside the editor. Keep and Discard use the writes Cellix made. Discard refuses later edits, dirty buffers and replaced links, and saves a recoverable copy of a newly created file.
- The chip test initially matched a tab with the same name. It now checks the actual chip row and the pending prompt. All 21 ACP tests passed against the stand-in. Real adapters remain untested.
- The ten terminal scenes include adding a file and allowing a real edit. The tour restores its sample after the edit. Review of the Desktop scenes led to clearer checkmarks, button baselines and a one-line explanation. The shared toolbar still crowds the robot’s antenna with its red dot. Fix that next, then check Settings and the release measurements.

## 2026-12-15 · Give the toolbar alert room

- The alert sat 4 px under the header and touched the robot’s antenna. Agents and Comments now show the alert colour on the icon. The status words, tab mark and count remain. Removed the overlapping dot’s 22 exceptions from the air baseline.
- A real ACP question failed the new test before the change. The icon now lights and clears when the person answers. Desktop’s question scene passed air. The full tour, Settings and performance checks remain.

## 2026-12-15 · Space Settings controls and the project objective

- The raster test reproduced 5 px above Ctrl+Shift+P and 7 below. It now checks capitals and descenders in three shortcuts. The search field and standalone project objective have the height of their row. The count, selected option, keycaps and recorder now fit their controls. All 38 Settings and setup tests passed.
- Reviewed 34 scenes and retakes including New Worktree and plan approval. At 80–110% size the search hint has at least 9 px of air. Dropped 37 old exceptions. The one addition, from the toolbar review, is 177-code-comment-mark’s three green minimap ticks. Its code text ends over 200 px away.
- The segments runs finished their pictures but failed removing the temporary folder. Both left a new sessions state.json under a deleted cache. Stop the detached scene servers before cleanup next. The complete tour and release measurements remain.

## 2026-12-15 · Let scene servers finish writing before removing their home

- The final detached server could recreate its session cache as a tour removed its temporary home. The process list showed serve naming its project, while the old cleanup looked for a cache argument. The tour now waits for those servers to stop. A regression excludes other tours, workspaces, commands and binaries.
- Both sets of scenes finished cleanly together, including the 15 that failed cleanup twice. All 19 images have matching manifest records. Each worker locks the manifest and replaces it atomically. With two approved guard slots, TOUR_JOBS=2 allows a second worker. One remains the default.
- Listed all 635 scenes exactly once across twelve parts. The former estimate of 504 put too much in the last job. A list-only run no longer tries to measure nonexistent pictures. Next come startup, performance and the complete visual pass.

## 2026-12-15 · Count both processes and measure launch to the first frame

- Perf now reports client and server CPU separately and combined, including the older broker in comparisons. It times the first complete terminal frame. Hashing the binaries works on the Mac’s Python 3.9.
- The release socket test now also times entry into main. Freshly linked, serve spawned in 2.35 ms, reached main at 1,021 ms, bound at 1,029 ms and sent Welcome at 1,131 ms. The Mac recorded Gatekeeper XProtect scanning that exact target/release/cellix, waking waiters at 04:31:01.351 and allowing execution at .354. The two warm starts reached Welcome in 94 and 100 ms.
- The short paper comparison with 0.37.1 showed a regression. With one writer visible and three hidden, median key echo was 28 ms against 16, scrolling 37 against 25, and combined CPU 68% against 47%. The old paper case claimed four hidden writers. Ctrl+J actually selects the first shell from the fifth tab. Keep that case, add paper-hidden with checks on which shell is in front, and investigate the regression. With all writers hidden, the server alone took 44% CPU and key p95 reached 67 ms. Samples repeatedly show the server drawing the dock while the client waits. Measure full rounds against both releases before the release tour.

## 2026-12-15 · Start the server during terminal setup and draw only the frames that matter

- Open the route while probing the terminal, then greet at the measured size. Wait for the first real frame. A timestamped run showed two old grids presented before the response to a key. Forwarded input and the incoming frame’s hit targets can now wait for the frame. Clicks and wheel input can draw inside the 16 ms output gap.
- Hidden printing was redrawing the entire workspace. The broker’s watcher also woke the App for every chunk. Let the broker drain its copy on its own thread, and draw hidden activity on the tick. A two-window regression failed when the sizing window had the session hidden. Poll for sessions visible in any view, including splits.
- Reuse the server grid, tab measurements, repeated cells, panel interiors, icon coverage and compression workspace. Profiling on a busy side pane found the same icons being sampled on every changed row. The pixel tests cover clipping, colours and edge coverage. Perf checks screen text on complete frames and quiet intervals, avoiding a file read for every fragment of a tile.
- Before separating the watcher, the full comparison with 0.36.0 failed hidden CPU at 4.27% vs 3.38%. Afterward the short run had 2.68% combined CPU, 8.18% editing with four hidden writers, and 47.69% with one visible. Warm starts took 217–218 ms. Next are the complete tour and Desktop review, full comparisons against both releases and two final verifies.
- The PTY counter test caught a real regression. A key’s later reply was counted only as a poll. Carry its input cause to the next draw, keeping the test unchanged.

## 2026-12-15 · Keep the keyboard and quit choices with the right window

- The full tour found the first words for a reopened agent typed into queue.rs. The server now places the keys when the terminal first shows the workspace, or when Desktop attaches. Store pane focus per view. A second window opened on a named file can edit it while the first types at the prompt.
- Losing the last window mid-quit left a stale confirmation and could leave permission to stop jobs behind. Cancel only the abandoned quit when a window returns. Three new regressions failed before the fixes and passed afterward.
- The quit tour now presses Stop and Quit, checks a clean exit and waits for both conversations on reopening. Previously it killed the hosts and manufactured the recovery files. The prompt scene checks the agent and the original editor line. Eleven terminal retakes passed air.
- Desktop's recovery scene asked for an absent server and then waited for that server's grid. Wait for Reopen Folder instead. Clear the mock login and use consistent sample bookmarks. Six Desktop retakes passed air. Next are the remaining seven tour misses, spacing review, both performance comparisons and the final verifies.

## 2026-12-15 · Review every surface with the server on

- The status bar lost the port number in a conflict notice beside a language server wait. The new test failed first and now covers widths from 90 to 130. The bar also keeps the instructions for restoring a maximized view and dropping a tab.
- Give wrapped Ask input and the selected agent radio room. Use the accent for stacked toolbar labels and round the folder picker over its actual background. Compass and conflict choices have room for descenders. In four Git scenes Incoming went from 1 px to 11 px under the g.
- All 635 terminal scenes and 41 Desktop states went through visual review, with retakes after fixes. The tour now respects a scene's complete PATH, so the no-agent, Java and missing-LaTeX samples work on a configured machine. Corrected the near-full transcript, stand-in output, selection and scrolling to the stashes and architecture link. A concurrent rebuild briefly removed the CLI during the Compass retakes. All 14 remaining scenes passed when run after the build.
- Air passed on both complete sets. The terminal baseline removed 233 marks and added 164. The two tighter marks were the minimap in 60 and text under the menu in 51. The other reviewed marks include plot strokes, selection edges, content behind popups, and existing measurements under changed labels. Desktop removed 11 and added 17 marks behind opaque Details, Close and Remove dialogs. The editor status remains under the All Projects layer as designed.
- Both full performance comparisons passed. Median warm first frame was 217 ms against 381 on 0.37.1 and 432 on 0.36.0. Across 100 trials per action the candidate’s key p95 was 24.9 and 21.2 ms against 23.8 and 22.7. Scroll p95 was 24.8 and 25.5 against 23.4 and 24.3. A printing pane still sends about 440 tiles per second at 60 lines per second. Next check which of those tiles it could reuse, then repeat measurements and verify twice. External adapters, live remote hosts and the lead's packaged hand checks remain unverified here.
- Verification caught the zoom control missing beside a long zoom limit message at 120 columns. Reserve room for the control before showing the wait. The original zoom regression and 41 other targeted App tests passed unchanged.

## 2026-12-15 · Reuse the straight sides of a printing pane

- One new line sent seven tiles. The tile key counted the ends of the sheet four rows away. For plain panels and corners of at most half a line, one row clears the curve and the stroke. The new test sees one transmission and compares all reused rows pixel for pixel. Large radii keep their separate keys.
- Both full comparisons passed on the same release binary. Median warm first frame in ms was 212 against 479 on 0.37.1 and 217 against 492 on 0.36.0. First launches took 1,346 and 1,306 ms including macOS startup. With a visible writer the terminal sent 1.17 MB/s at 121 tiles/s against 4.25 MB/s at 443 tiles/s on both releases.
- Perf's 1 ms wait for the screen files sometimes added 10 ms after the frame. One selection reached the server at 2.4 ms, the client at 5.0, the terminal at 14.8 and the observer at 24.5. Wake the observer on file replacement where kqueue is available. Both versions must still show the right text and finish a frame. In two rounds with 100 trials per action, all gates passed. Pooled typing, scrolling and selection p95 in ms were 15.8, 14.1, 15.5 against 15.8, 16.7, 14.9 on 0.37.1 and 15.1, 14.1, 16.1 against 15.7, 17.6, 15.1 on 0.36.0. Selection p95 varied by round, with overlap against both releases.
- Follow up the four-hidden-writer scroll tail. Medians were 6.6 and 7.1 ms against 6.1 and 6.3, p95 was 12.7 and 13.2 against 7.8 and 8.0. Check whether a wheel burst split between server draws adds a second frame. The cause is unconfirmed. Packaged hand checks and live external hosts remain with the lead.
- Reviewed 11 scrolling, terminal and editor retakes. The two s1 page selections stopped one and two rows away from the earlier captures. With the 50 and 100 px offsets aligned, both page crops matched pixel for pixel. Kept the measured marks for both positions, adding six on selection highlights and five on minimap graphics. No existing minimum changed.

## 2026-12-15 · Release 0.38.0: Cellix as a server, Desktop drawing it (#77, #81)

- Merged `codex-server` (1cb0688e, verified twice at 1827/1827, whole tour and Desktop scenes reviewed, air green) into the release line and bumped to 0.38.0; CHANGELOG and README describe the server, Desktop's direct drawing, its browser pane and the conversation tab.
- Performance against 0.37.1 and 0.36.0 is in the ready report: warm first frame 217 ms against 381/492, typing and scrolling p95 level or faster, selection within run spread. Built and released from this Mac (no Windows archives).
- Unverified: packaged hand checks, live SSH, Vitrine and Linux Desktop, live ACP adapters and websites. Next (0.38.1): the four-hidden-sessions scroll tail (p95 12.7 against 7.8 ms, medians even), and remote typing at 1.2–1.5 KB a letter against the 1 KB goal.
## 2026-12-15 · Keep the restart notice and quit buttons through a workspace bar refit

- Linux reproduced both PTY failures. After the server restarted, the bar changed the height from 33 rows to 34 and back. Resize cleared the notice before the next frame. Preserve messages on resize. The next input still clears them.
- After Resume All the quit dialog reached the window at 47 rows before the summary removed Resume from the bar. The server had already moved Stop and Quit from row 23 to 24 by the time the click on row 23 arrived. Send the summary first so the window can wait for the frame at the correct height.
- Two deterministic wire tests failed before and passed after on Linux and macOS. Both full Linux arm64 PTY runs passed (default and inproc, each 112 passed and two existing macOS-only ignores). The crash test itself always requests a separate process. Both original PTY flows also passed 12 consecutive pairs on Linux. Nine scenes passed air and visual review for the resize fixes. The existing 6 px below the g in Keep Running remains a spacing follow-up. Hosted CI and packaged hand checks remain with the lead.

## 2026-12-15 · Paste a picture into Desktop over SSH (#88)

- Cmd+V now reaches the focused pane even when the window library finds neither text nor TIFF. The Mac pasteboard reader takes PNG and JPEG directly and converts TIFF with AppKit. A Finder file takes priority over its name and icon.
- On a live Linux arm64 OpenSSH machine, the old shortcut lost the app picture on both connections. The direct workspace and the terminal fallback now keep the screenshot, app picture and Finder picture byte for byte. Tests used a stand-in clipboard for the connection and private AppKit pasteboards for PNG and TIFF. Three tour and three Desktop scenes passed air. The person's Mac and physical clipboard remain unverified.
- Next is finding agents when Desktop starts with a short PATH (#89).

## 2026-12-15 · Find agents when shell startup asks a question (#89)

- With stdin closed, interactive startup in both zsh and bash exited at a prompt before printing PATH. Try the login profile alone in the time left. Desktop no longer blocks its window waiting for that probe. Expand quoted home prefixes on the right machine and look in fnm, asdf and additional nvm installs. The Agents row already abbreviates home for display and still copies the search details.
- A PTY regression and local Desktop launch failed first and passed after. The live Linux arm64 SSH workspace found Claude under nvm but missed Codex under fnm before the fix. Both now appear under Start, also with Codex in a folder added only by an interactive fish startup file. Both Linux PTY path tests and all seven focused library tests passed. Six terminal and two Desktop scenes passed air.
- The other Mac's startup files are unknown. Next is Cmd+number in the order shown (#90).

## 2026-12-15 · Fit the missing-agent explanation on cells (#89)

- Visual review found the line ending at “or similar m” in a narrow pane. Choose a shorter sentence when the measured line would be cut. The wide version, search path and copy action stay the same.
- Reproduced through the rendered grid at 120 columns, then passed both narrow and wide tests. The four targeted tour scenes cover the diagnostic. The other Mac remains unverified. Next is Cmd+number (#90).

## 2026-12-15 · Number open workspaces in sidebar order (#90)

- Cmd+1 used to pick the first workspace opened, even when another machine's workspaces appeared above it. Use the sidebar's order for Cmd+1 through Cmd+9 and Ctrl+Shift+number, counting only open rows.
- A Desktop test reads the painted names across two machines and a saved folder before pressing the keys. It failed at Cmd+1 and now passes on both modifier layouts. Physical keyboard input on the other Mac remains unverified. Next is large-file responsiveness (#91).

## 2026-12-16 · Keep the editor responsive while large files open (#91)

- Above 2 MiB read a preview and the remaining rope on a worker. Keep edits, pending jumps and Undo, refuse partial saves, bound line rendering and highlight around each view. Move repeated palette and conflict scans off the input thread. A red App test caught the synchronous open and another caught recovery of an unsaved deletion. Both pass, as do the split UTF-8/CRLF, bad tail, last line and minified editing checks. Ten tour and two Desktop scenes passed air and visual review.
- The existing big-chat regression caught Find opening before the transcript had loaded. It passes again. A new transcript reuses its generated text and Show All Turns prepares the buffer on its worker before announcing it. Linux passed the five focused file tests.
- In three alternating runs against installed 0.38.0, median ms from the palette key to its words, sent 20 ms after clicking a file, in order for 10 MB Rust (200k lines), 10 MB one-line JS, 10 MB one-line JSON, 30 MB log (300k lines). Terminal 104/181/167/259 → 36/22/25/21. Direct Desktop 132/209/186/340 → 77/40/56/65. Click to first text was 51/103/67/83 → 39/28/24/39 and 66/107/83/367 → 62/38/45/59 respectively.
- Both used the optimized CLI in process mode. Desktop was driven through its headless view, so these exclude window presentation. Recovery of a previously unsaved file at startup still reads the complete original for Undo. Next is the browser over SSH (#92).

## 2026-12-16 · Use Desktop’s browser over the workspace SSH connection (#92, SSH part of #93)

- A direct SSH workspace advertised no browser and ignored its page requests. Reproduced the install prompt on a live Linux host. Desktop now offers WebKit, asking its workspace SSH process for a loopback forward over a private control socket. Stop cancels a pending open, Close releases the listeners and a reconnect gets a fresh socket. No remote browser install.
- Compared to the BrowserPane board, the page has its own title tab and close control, an address toolbar, a driving line with Take over, a numbered comment pin and a Console, Network and Elements dock. The private page preview never goes to the workspace as evidence. Fixed a picker row that moved the page under its pin. All four WebKit scenes passed air. One browser page per pane, without the board’s additional agent tab and +.
- The greeting regression failed first. Seven focused Desktop tests passed including control after reconnect and sending a pinned comment by click. With different pages on Mac and Linux port 5173 the actual WebKit view displayed the remote title, a console message and a relative fetch. The forward closed on release. Absolute cross-port script requests and remote HTTPS development certificates remain unverified. Next is the terminal toolbar button and installer failure path (#93).

## 2026-12-16 · Keep the GPU guard measuring the live job during teardown

- The terminal toolbar capture hit exit 137 after the screenshot. footprint had lost Cellix and two terminal-browser processes in macOS exit states ?NEs and ?NE, plus an unreaped child in Z. All still passed the signal-zero check. Check ps on missed samples and exclude only vanished tasks, zombies and those exiting without a task state. An unmeasured live process still fails the guard. Budgets unchanged.
- The regression failed before the fix. Five GPU tests, a live defunct child probe and the original local and process mode captures passed afterwards. The live GPU check is macOS only. Next is the browser’s own exit path (#93).

## 2026-12-16 · Keep the terminal browser in its own pane and show startup errors (#93)

- Clicked the globe in a real terminal PTY in local and process mode. Installed terminal-browser 0.16.3 stayed open with a clean environment. With PIXEL_EMBED inherited, its embedded parser rejected --no-merge, exited 1 and the tab vanished within 350 ms. The pane now drops the parent’s Pixel address, sets TERMINAL_BROWSER_NO_MERGE and launches with just open and the target. Updated the App test launcher for that argument position. Live captures now show the page in both modes even with an outer tty set. The other Mac’s environment is unknown.
- A failure before the first picture keeps its output in the tab. Click the globe to retry. Both click tests failed first and passed after the change. The install card and Settings offer Cancel, the card also takes Escape, and the worker stops its group at three minutes. A failed download or missing executable leaves a reason. Used stand-ins for the installers, never a live install.
- 24 focused tests and four PTY tests passed on macOS and Linux. Checked the affected terminal and Desktop scenes. The active globe uses the accent and the selected Settings row gives the g in Integrations room. Removed two resolved air marks. Next is reconnecting through a folder link (#94).

## 2026-12-16 · Rejoin the folder the server actually opened (#94)

- Red on a real local client and on Desktop over SSH to Linux. An unchanged link reconnected, but once the link disappeared both said “Original session ended” even while another view held the session. A direct client now remembers the absolute folder in an accepted Welcome with the runtime. Saving keeps the name, selection and split without changing the bookmark.
- The live SSH test then caught a second failure. After the last client left and an idle server retired, restore said the identity changed. A kept direct SSH workspace now asks for its identity first, then reopens its saved absolute folder once on that bridge exit. A live refusal still blocks it. An ordinary Retry stays pinned.
- Full verification caught a local bridge naming an unrelated folder. Accept a different local spelling only if the Mac resolves it to the same folder. Local retry, SSH retry after a dropped connection, retry after removing the alias, and launch after an idle timeout passed. Six Desktop scenes passed air. Simulated network loss by ending the isolated SSH connection. No physical sleep or link removal on a legacy PTY connection tested. Next is the update restart prompt (#95).

## 2026-12-16 · Offer to restart Desktop after an update (#95)

- A completed install used to leave only a status line. Desktop now offers Restart now or Later. A background watcher also detects a newer CLI or Desktop installed outside this window. Later dismisses that version. Restart saves the Keep Running session before launching the new executable, and restores the window if launch fails.
- The prompt test failed first. Replaced both executables in a fixture and clicked both buttons. A stand-in launcher read the saved file and the next Desktop joined the same live CLI and agent PID. Checked both themes, Settings, Close and Quit. Adjusted the popup to give the background text room in the scenes. No update to the installed application or live relaunch. Next is Command with the arrow keys (#96).

## 2026-12-16 · Move and select with Command and the arrows (#96)

- A Desktop Command+Left stopped at the previous word. A Kitty Super+Left sent Ctrl+Left into a pane and the Desktop terminal fallback dropped it. Distinguish Command before applying Control shortcuts. Left and Right reach column zero and the line end, Up and Down reach the document ends. Shift extends, Option moves by word and Command+Backspace deletes to column zero. An interactive shell takes Ctrl+A and Ctrl+E, and a full-screen program gets Home and End.
- The editor and 13 boxes passed, as did local and process PTYs with Kitty and Ghostty key sequences, the stand-in program, Bash, Zsh and a native Desktop field. Headless Desktop saved the same edited file through direct drawing and the fallback. UI review found a caret touching the agent hint. The ACP selection also had no visible highlight. Added a failing grid test and drew the range on each wrapped line with the caret clear of the hint.
- Checked the affected terminal and Desktop scenes, including a selected agent draft. Cell-only tour scenes record their text instead of pixels. Physical Mac key events and third-party agent bindings remain unverified. Next is the four-hidden-writer scroll latency (#84).

## 2026-12-16 · Send the wheel steps from one read together (#84)

- In a 100-trial paper-hidden run, 72 ten-notch bursts split between server draws. Those took 8.2 ms at the median versus 5.0 ms for the 28 unsplit ones. Traced only the grouping, recording it on the return scroll. Before the fix scroll median/p95 was 6.9/9.8 ms versus 6.2/7.7 ms on 0.37.1.
- The regression got sixteen messages instead of four. Wire 1.4 adds an optional count of identical wheel steps, limited to 64 and ignored for clicks. Flush before a change of position, direction or modifiers, another message or a poll. Desktop also counts steps from a single wheel gesture. Against an earlier server both still send each step. Checked ordering on both wire versions, replayed earlier grids and reviewed eight terminal and three Desktop scenes.
- Without the trace, two rounds in opposite order, 50 trials each, four writers hidden. Candidate vs 0.37.1 at 9a17c8ae, median/p95 in ms. Scroll 5.9/7.6 vs 5.8/7.3, typing 6.1/11.1 vs 7.2/14.1, selection 5.7/10.5 vs 6.2/13.9. Combined CPU 6.65% vs 7.48%. Scroll p95 crossed between rounds. No physical trackpad checked. Next is remote typing size (#85).

## 2026-12-16 · Keep the remote grid's compression history between keystrokes (#85)

- The typing regression measured 1,897 / 1,842 / 1,638 bytes for the letters in “let” in a private folder. With wire 1.5 each letter fits under 1,000 bytes and reproduces the App grid exactly. In the full worktree, wire_sizes went from 2,538 / 2,443 / 2,237 to 869 / 636 / 660 bytes, including framing and regions. Moving right went from 648 to 62.
- Opt in per connection, only for remote grid frames. Check the length and flush of each chunk. Checked malformed lengths, earlier versions, plain and armored streams, a large standalone frame, the Linux regression and real Desktop over SSH to Linux. Typed a palette query key by key and pasted pictures through both paths. Six terminal and four Desktop captures had no new air findings.
- The sample measures protocol bytes before SSH framing. A slow physical network remains untested. Next is the space under Keep Running (#86).

## 2026-12-16 · Leave eight pixels under Keep Running (#86)

- Retook scene 286. The air check passed, but the quiet button ends in a change of fill, without a rule. Measuring the rasterized App confirmed only 6 px of solid fill under the last ink. Raise the shared quit button baseline on Airy rows by the field text lift. The labels stay aligned and the click areas stay put.
- The regression now passes. In the actual tour the last ink moved from row 984 to 982 and the solid fill still ends at 990. Five terminal and four Desktop scenes passed air. This checks the default picture scale, without a physical display check. Next are the final Linux, Mac and performance runs.

## 2026-12-16 · Release 0.38.1: the person's report from their other Mac (#87–#96, #84–#86)

- Merged `codex-server` at 9680d517 (verified twice at 1858/1858, Linux PTY suites in both modes, live Linux SSH test host) and bumped to 0.38.1.
- Perf against installed 0.38.0, 100 trials: scroll p95 15.8 → 10.9 ms visible, 10.8 → 7.7 hidden; visible key p95 within spread (pooled 200: 16.5 → 17.0 ms, round ranges overlap); remote typing 2.2–2.5 KB → 640–870 B a letter.
- Unverified: the person's other Mac, physical keys and trackpad, physical sleep, a real installer relaunch, cross-port JS and dev certificates over SSH. Next: #97, the browser at Claude Desktop's quality, for 0.38.2.

## 2026-12-16 · Keep the browser’s pages in Desktop (#97, tabs and controls)

- Opening a second page inherited the first page’s comment. Each tab now owns its WebKit page, history, zoom, drafts and tools. Hiding keeps tabs. Added tab shortcuts, progress and connection status, Find, zoom, download destination, popup tabs and retry. Local sign-ins persist. SSH has its own profile per alias on macOS 14+, with temporary storage on older systems.
- The tab regression and keyboard test pass. `harness/x browser` drove a fresh named WebKit store through two processes, a shared sign-in cookie, a popup with its opener, search, zoom and capture, then removed the store. All seven scenes passed visual review. Faster PNG encoding finished under the original timeout. Air drops two old findings and records the reviewed lower edge of WebKit’s yellow Find highlight. The table divider has 13 px of space.
- The interactive save sheet and a third-party sign-in were not tried. Next are site approvals and browser commands in Desktop and the terminal.

## 2026-12-16 · Ask before an agent drives a Desktop browser tab (#97)

- The old CLI tried to start the editor for `cellix browser open` on a blocked address. It now refuses before opening anything. Wire 1.6 routes typed browser actions and answers to one view. Added document and persistent origin approvals, reset, takeover and a deadline. Fixed a reconnect race where a request arriving before the first grid was dropped. The test now deliberately separates those messages.
- The CLI starts previews in its own directory, targets tabs by ID and saves PNGs locally. Real WebKit read text and the semantic tree, found elements, filled, typed, clicked, scrolled and captured, refused private fields and returned console and network output. The live CLI proof ran through Desktop and again over SSH to Linux with a different server on the same Mac port. Only the remote server received requests. The two Linux toolbar PTY checks passed.
- Nine scenes including both approval themes were reviewed. The driving line describes the last action and the prompt explains how long access lasts. Third-party sites, physical input and older macOS remain unverified. Next is the terminal-browser implementation of the same commands.

## 2026-12-16 · Drive the terminal’s own browser tab (#97)

- The process client used to answer that it had no Desktop browser. The terminal now routes the same approved actions through terminal-browser using its pane, tty and tab ID. A shared daemon can report a generic pane ID, so the exact tty matters. Site access defaults to refusal. The status bar offers Cancel, Take over and Site access. The globe still toggles the pane.
- The PTY test clicks the globe in local and process modes, declines a new tab, cancels discovery during a legacy open, blocks further reads and returns control. The first test click hit the explanation and then the button’s lower margin. It now hits the raised button. The Linux and Mac tests passed. Seven tour scenes passed air and visual review. The revised approval text explains read and interaction access. The console test excludes subframes and earlier documents.
- Real terminal-browser 0.16.3 handled multiple tabs, targeted actions, navigation, controls, diagnostics and PNG capture in both modes. Electron waited for Keychain authorization on this locked Mac, so the isolated fixture used a mock keychain. The Linux browser fixture used a disposable network-disconnected container with Electron’s sandbox off because Docker denied namespace creation. Neither changes how Cellix launches the installed browser. The Desktop browser check passed again. Physical input, third-party sign-in and the user’s keychain remain untested. Next are the final checks and performance comparison.

## 2026-12-16 · Release 0.38.2: the browser at Claude Desktop's quality (#97)

- Merged `codex-server` at ba232d49 (verified twice at 1867/1867, Linux workspace/PTY/Desktop suites, real WebKit and terminal-browser 0.16.3 locally and over Linux SSH) and bumped to 0.38.2. Studied from public docs and screenshots only (.handover/browser-study.md in Codex's worktree).
- Perf against 0.38.1, p95 over 100 trials: every case within 4.1%, resampled intervals all include zero; warm startup 212 → 210 ms.
- Unverified: physical input, the person's own keychain and third-party sign-ins, the interactive save sheet, older macOS, Linux's native WebKit UI.

## 2026-12-16 · Keep the terminal’s browser open on startup failure (#93)

- The globe now keeps the tab, diagnostic and original page if the launcher is absent or fails, even after a splash. A missing interpreter on macOS produced a Rust assertion in the PTY child. Running the launcher through env keeps its process identity and reports the OS error. Install and Retry reuse the original target. A locked profile or busy port gets a specific suggestion.
- Open in Desktop sends the page to an attached native window. A local Mac can also start a fresh Desktop window without replacing the main window’s saved tabs. The real WebKit check received the original path and query. The installer check uses an offline stand-in.
- The toolbar PTY tests passed locally and in process mode on macOS, as did real terminal-browser with a mock keychain. Twelve terminal scenes passed air. One Desktop capture timed out under concurrent release builds. All three passed on rerun at the original limits. The packaged Launch Services route, live installer, personal keychain and physical input remain unverified. Next are the release checks against 0.38.2.

## 2026-12-16 · Release 0.38.3: the terminal browser's startup recovery (#98)

- Merged `codex-server` at 0a1d9670 (verified twice at 1871/1871, Linux suites, real terminal-browser in both modes) and bumped to 0.38.3.
- Perf against 0.38.2: visible scroll p95 11.3 → 12.1 ms (+7%, resampled interval −0.13 to +1.27, frame arrival itself 9.8 → 9.5); every other case level or faster.
- Unverified: the packaged Launch Services route to Desktop, a live install, the person's keychain, SSH hand-off and Linux's GUI.

## 2026-12-16 · Reopen a guest workspace through its console (#112)

- Desktop opens a known folder over the guest’s armoured view channel as soon as the console helper proves it supports one. The old route launched an extra PTY editor first and reported almost every startup I/O error as a lost session. Setup now reports download, verification, folder, socket and permission failures. Only shell integration can start automatically. A bare › needs Start Cellix.
- Retry and launch restore can open a folder after a brokerless greeting. Older Vitrine entries may have a null identity. Updated the restore, brokerless and remote mismatch tests to require these reopen paths while a real identity stays pinned until an explicit Reopen folder.
- A bare-prompt click with a failing legacy launcher went red then green. The live Linux arm64 console test joined the same server as a manual terminal, with both running shells intact. Tested an inaccessible socket directory separately. The person’s VM was not accessed and its exact original error is unknown. Ten Desktop scenes passed air. Next is the measured client-drawing plan (#115).

## 2026-12-16 · Measure the frame protocol and plan client drawing (#115)

- Added `docs/plans/client-drawing.md` with nine real local and delayed SSH sessions, byte counts, latency, proposed component and protocol boundaries, recovery and release gates. The fixture opened a 10.4 MB file, typed and scrolled, opened Review and a picture page and printed through a real PTY.
- Baselines are development builds on a busy machine. The payload experiments are isolated encodings. End-to-end state delivery, local echo and release performance remain to be built and verified. Next are the plain-console tour and client capability table (#113 and #114).

## 2026-12-16 · Plain console controls and captures (#113, #115 step 1)

- Started `cellix-components` with console controls. Selected tabs use bold accent text. Controls fit a basic mono font, buttons carry their fill, workspace actions no longer collide, and a restored tab clears the old host exit message.
- The terminal regression caught underlined blanks and a first fallback that rewrote a conversation title. Added unpatched font coverage. The tour now renders ANSI output and checks blank and repeated frames on cells. Cell spacing findings have independent baselines.
- The Review title test previously required the underline that caused the bug. It now checks every cell for bold accent text and clear spaces. Split checks for button fills, label paint, action widths and agent alerts by tier so the pixel assertions still run. The console hover check looks for the tooltip covering the prompt. Plain terminals click the row with the button text.
- The emoji test now chooses a quick reaction by its console label and still checks the saved Unicode. The image test waits for decoded dimensions so a failed preview cannot pass on the loading frame. Wide equations keep the number column clear. The table and formula pickers mark the selection in text.
- Cell scenes use actual toolbar and menu positions, scroll distances, image metadata, terminal zoom, and TeX source where a picture is unavailable.
- Review also found the console PDF status using the pixel viewport, missing plot alternatives in notebooks and image references reported as missing when graphics were unavailable. The PDF test now checks the page number. Notebook outputs use the kernel’s text alternative. The text preview keeps otherwise invisible Markdown markers and brackets footnotes.
- Compass fills cards, distinguishes the selected decision and marks shortened notes. Fixed a clipped setup field, a crowded role description and a missing gap in the next task. The Settings hover test checks the full install command on a narrow console.
- Captured 639 console scenes including the narrow scrolled role list. The UI review covered every scene and the marked spacing sample. The initial console baseline records fixed cell backgrounds, glyph edges and carets at the existing 8 px threshold. The only missing glyphs are in supplied comment emoji and the scripted terminal’s own output, which are kept verbatim.
- First verify caught a switch to pixel measurement reloading the default theme over the window’s own light theme. Now only the popup ground adapts. The removed-word and kind-outline tests pass unchanged. Two other pixel card tests now compare paint with the theme that drew it, before returning to the tinted console popup. The Quick Open test checks equal or greater field contrast in both directions. The narrow tab test checks its extra gap and chevron. Both lengths of the Start caption are checked for quiet ink.
- Five PTY checks now locate the console’s x close button, V tick and v menu arrow. The worktree check locates the tick with its label. The handoff test caught an unnecessary change from an ellipsis to a tilde on Approve on… and passes with the basic font’s own ellipsis. One run of the separate session-host watcher test missed the last line. It passed alone and in the next full run without changes.\n- The Vitrine screenshot informed the fixture. The original guest has not been used. Tier support and the browser fallback come next in #114.

## 2026-12-16 · Which features each client offers (#114, 0.39.0)

- A shared support table covers every command. Menus, the pane header, palette, key list and Settings use the current view, including Desktop's browser capability. In a plain console Web opens a link or document in the system browser. No terminal-browser install, even with an old configured path. Appearance explains terminal sizing, line spacing and scrolling.
- Adjusted the installer, theme preview, row height, side pane and interface size tests to exercise graphical controls on a pixel view. The size test checks the painted selection. Console palette and dock tests now expect the system opener. New tests click it and switch views with Settings open. The cell tour replaces five unreachable browser installation scenes with two external-browser scenes and exercises the zoom keys directly.
- Reviewed the targeted console, pixel and Desktop pictures. Removed the console's blank theme preview space and shortened the Keyboard note. The old console installer spacing entry goes with that scene. The full three-client tour and Linux release suite are still ahead. Next, fix the session host's final output race, then fonts and per-client appearance.

## 2026-12-16 · Keep the last line until a viewer receives it (0.39.0)

- Reproduced the watcher failure on macOS and Linux. A socket probe paused between connect and close could consume an ended session. The host counted a write to its socket as a viewer seeing the end, even before reading a late broker's WATCH. It now waits for an acknowledgement from a listening viewer after all output. Explicit Stop still cleans up with nobody present.
- Removed the separate 100 ms race with the PTY reader. The reader wakes on child exit, drains pending bytes and finishes before EXITED. A test keeps the writer open to model a background descendant. The original test's two reads had the same panic location. Its helper now reports the caller and fails immediately on disconnect.
- New probe and late-watcher regression red then green on both systems. An independent raw socket replay on macOS now delivers the same final line to watcher and viewer. The original run did not identify which read failed. Next, fonts and client appearance.

## 2026-12-16 · Code and terminal fonts, appearance per window (#100, #101, 0.39.0)

- Bundled JetBrainsMono Nerd Font 14 pt in four faces. The editor and terminal panes share the chosen family and scale. The terminal and Desktop both report missing fonts. Plain terminals explain where to set theirs. At the new 100%, a fresh profile and a migrated one matched 0.38.3 at 110% on all 29 row positions and 19-pixel columns. The optional protocol 1.7 fields keep the font files on the client.
- Desktop imports local appearance once. Each window then supplies its own theme, type, size, row height, scrolling and Motion. Replaced the previous Motion broadcast test with one checking the two clients stay independent. The embedded Settings test now follows the pointer to Desktop's gear. Gave the choice and keyboard-reach tests enough height for the two new fields.
- A full-screen shell program and an agent stand-in kept both PIDs through font size, interface size and zoom changes, with new PTY sizes on macOS and Linux. A Linux SSH workspace without Menlo rendered in Desktop's Menlo 18 at 110% on the Mac. The UI review caught clipped Nerd Font symbols when zooming and a permission card running into Stop in short panes. The spacing review also caught the Why field crowding descenders and the to-do heading menu clipping a g. All four have regression coverage.
- Isolated the headless PTY home. Tour and performance clicks now use the measured column width. The paper scenes wait for pending drawings, and comment hover uses the actual painted words. A Ghostty run exposed a guard accounting failure when the system refused a footprint sample of root's login process. Charge its full RSS and sample the rest, with the original budget and a regression.
- Linux exposed two test issues. The Desktop resize test now reads the layout directly so it also compiles without cli-smoke. The in-process comparison once froze its local reference on Timeline’s temporary Reading message while the server had finished. It now waits for the expected Not committed yet before comparing every field of the two grids.
- Four separate font files slowed first launch by 6.3%. Storing common byte ranges once brought the 20-pair first launch median to 823 ms against 830 ms on 0.38.3. All four faces match the originals byte for byte. In 100 warm pairs startup was 216.8 against 216.7 ms. Median physical footprints of the idle terminal and server were 24 and 165 MB against 25 and 161 MB.
- At the same physical size, the old and new builds both retransmitted editor rows during sustained terminal output. The larger default made this more common. Reproduced the eviction in a two-pane test. Keep the 64 MiB budget and give older tiles more weight for eviction when their band holds more offscreen bytes.
- macOS denied window capture for the side-by-side Ghostty and VS Code reference. Ghostty's face lookup and the Cellix code and terminal pictures were checked. The external weight comparison remains unverified. Next is settings scope (#103).

## 2026-12-16 · Settings by window, workspace and machine (#103, 0.39.0)

- The Settings page can group and search across categories by owner. Desktop’s gear opens a scope on the connected server through protocol 1.8. The window supplies cursor blink even after focus returns. A Mac client also switched all three scopes live over SSH to Linux.
- Shared editor behaviour, saving, team choices, Review and Compass now write the folder’s settings under a lock. Existing account defaults and legacy overrides keep their effect until changed. Fixed the missing Review agent merge and the old default_agent alias on write. Project writes refuse symbolic links and use private temporary files.
- Updated the Tab-order tests and recorder scene for the three new navigation stops. The console shows its terminal’s own zoom instructions at every scale. Tests and captures exposed a clipped card, an empty switch on a discovered runner, a missing compact scrolling note and a recorder without room for the save hint. Kept the shortcut test at 120 columns and made room there. Linux also caught the update action falling below the fold. Moved it under Keyboard shortcuts.
- Kept the Keyboard table’s source column intact after its long-key regression caught a change intended for search results. The Linux Java offer test failed once at server startup without an errno. Linking an existing stand-in into the test PATH removes the possible freshly written executable race and still proves the server runs in the project.
- macOS verification also exposed a Compass timeout measured from the real start instant against a stopped test clock. A slow start could freeze the card in Starting. Both ends now use the same clock. A deterministic regression advances time before Start, checks the exact deadline, then proves the button appears without resending the instructions.
- Reviewed 48 pixel, 44 cell and six Desktop scenes. The separate release-wide tours and performance comparisons are still ahead. Next are per-client shortcut handling and notification delivery (#104, #105).

## 2026-12-16 · Keep the keyboard with its client (#104, 0.39.0)

- Two windows can now bind the same action differently and keep separate editing modes. The F7/F8 test first failed when the second client displaced the first. A terminal saves locally, and Desktop migrates its own copy even if it already has appearance settings. The command catalog, shortcut parser and VS Code converter are shared.
- Wire 1.9 sends named editor shortcuts and preserves keys in programs, prompts and the recorder. Mac Desktop imported Command-Shift-8 from an isolated local VS Code folder, saved it and opened Settings over real SSH on Linux despite the remote F9 binding. The first trial took 200 ms to first frame and received 11,513 bytes through the last Settings scope. The repeat took 216 ms and received 11,632 bytes.
- Reviewed 15 pixel, 15 cell and five Desktop scenes. Shortened Desktop’s clipped keyboard help, hid Quick search’s key when the active view claims it, and made Start, the Explorer and the walkthrough follow remapped or unbound keys. The one reviewed cell spacing change was the example link’s own underline, now 7 px from its text instead of 6. The existing faint cell palette hover remains. The macOS browser handoff test caught inconsistent modifier defaults between profile reads. Both now follow the client OS and the test also checks that a browser window preserves concurrent keyboard changes. Release-wide tours and benchmark gates are ahead. Next is notification delivery (#105).
- Verification exposed a PTY resize race at the workspace bar’s width threshold. The new grid had 82.35 columns for status. Its previous font needed 82 and the new font needed 83, so the shell saw 41×33 then 41×32. The terminal now remeasures the status text before fitting the bar and sends the new cell and grid together. Pinned the project name at the boundary, kept every existing assertion, and made the PTY test reject intermediate sizes too. The strengthened check failed before the fix and passed in process, in-process and local modes.

## 2026-12-16 · Send a notification to one window (#105, 0.39.0)

- Wire 1.10 routes each alert to the last connected window to receive input. A three-window regression caught the old broadcast and now checks both terminal and Desktop delivery, hover, fallback, focus and a conflicting server preference. Every window still gets the inbox. Terminal preferences save locally.
- Two Mac clients over real SSH to one Linux workspace received first frames in 200 and 137 ms. Only the second got the permission alert. After it disconnected the first got the finish alert once. The server had notifications disabled. The clients received 9,479 and 7,250 bytes respectively through the check.
- That run exposed another duplicate when the hook process disappeared. Its tab kept its waiting mark. Removed that stale mark and made repeated hooks update an existing question silently. Desktop treats the same session’s later question as new once the earlier one has left the inbox.
- Linux caught the Compass stand-in’s “given the work” split across a row boundary in the middle of the kernel’s echo of the same paste. Trimming and joining the rows lost its space. Turned off kernel echo after the trust answer in that fixture. Kept the agent’s replies and all assertions, and now check the exact answer and receipt of the final instruction too.
- A busy Mac run missed three PTY clicks. The font test failed again alone. Its trace showed a click in the picker’s old 19 px columns while waiting for 24 px columns after both programs had already resized. It now waits for those columns and the harness publishes geometry atomically. The setup and split tests passed alone. Both could read half a dialog. Made the PTY emulator respect synchronized output even across split markers, wait for the entered outcome and press the bracketed quit button. Added a byte-by-byte regression. No waits or resource limits increased.
- Checked nine pixel, nine cell and four Desktop scenes. Added views of the notification controls and moved the cell filter’s checkmark one column inward. The old 1 px gap failed the new assertion. The spacing pass removed that baseline entry. OS delivery is tested up to the call to the notification service. The release-wide passes are ahead. Next is SSH preview forwarding across ports and HTTPS (#99).

## 2026-12-16 · Keep the preview’s API and HTTPS on its SSH host (#99, 0.39.0)

- A page on Linux fetched /api from the Mac when an absolute URL named a second localhost port. The workspace now forwards the requested origin over its existing SSH connection. WebKit applies CORS and certificate checks. An untrusted localhost certificate gives a reason in the pane. Static requests outside the script bridge to an unforwarded loopback service are blocked.
- WebKit applied content rules too late for a synchronous WebSocket or XHR constructor. Reserve the possible loopback addresses without listening before navigation and release them on closing the last tab. The guarded browser test checks WebSocket, XHR, fetch and a competing local listener. The nine Desktop scenes passed review, with the existing Find highlight.
- Live Mac to Linux SSH reached the Linux API and sent localhost as the TLS server name. An early read timed out once. Three consecutive full repeats passed, including form input, tabs, screenshots, console and network. WebKit refused the untrusted certificate. A separate client trusted just the fixture certificate and read the API over the same forward. No trusted CA was installed in macOS, so a successful WebKit render with a locally trusted development CA remains unchecked. Next is the Chromium browser comparison and build (#117).

## 2026-12-16 · Reconnect every SSH workspace after an outage (#119, 0.39.0)

- A killed SSH child stopped retries. After that was fixed, the idle workspace alone still lost its runtime to the route's two-second idle exit. Keep an unexpectedly disconnected remote Desktop workspace available until it returns or is stopped. Retry interrupted streams, transient connection failures and unattended timeouts with the same identity and physical path. Refusals and authentication failures still block.
- Four real Linux SSH connections cut together through an isolated proxy came back with the same four runtimes and three agent PIDs. The alias was removed mid-test. Each tab has its own SSH control socket. The retry limit allows three simultaneous logins. Git membership made no difference.
- Tested the sleep interval by suspending polling and advancing the retry clock. Physical laptop sleep and the person's network remain unverified. Four Desktop scenes passed air and visual review. The default Desktop job has no CLI, so Linux CI builds it and runs the transport test separately with cli-smoke. Next is #117.

## 2026-12-16 · Package the Chromium runtime and exercise its helpers (#117, 0.39.0)

- Pin CEF 158.0.7 with Chromium 158.0.8127.108 by SHA-256 for both Mac targets. The Mac build caches the SDK and builds the C++ wrapper and sandbox helper. The packager signs the framework and five helpers, checks the signature and requires JavaScript to run in a renderer. The disposable check uses a mock keychain. The harness tests the four-week warning and compares first release dates across rollout groups.
- Both helper architectures built. The Apple Silicon package with debug binaries and its extracted ZIP both passed deep strict verification, loaded a page and shut down. Intel execution, production archive metrics and persistent sign-ins are unverified. Next is the shared CDP driver and replacing the visible WebKit page.

## 2026-12-16 · Recover a stopped SSH server after disconnect (#119, 0.39.0)

- A 0.38.3 peer reaps an idle server and answers the old identity with Mismatch. Explain that the server stopped. Retry checks the pin once with visible progress, then leaves Start again to open the same folder and restore its saved working state. Launch recovery also accepts ~, home-relative and alias routes.
- Cut a real Linux SSH transport to 0.38.3 (41c4c23b) for five seconds and removed the alias. The old server exited. Pressed Retry and Start again in Desktop, then typed into the restored dirty file and checked that disk still held the original. Six Mac scenes passed air. Recovery relies on the peer’s stored edits. A hard crash before those edits reach storage remains unverified.
- Next is #120, then #117.

## 2026-12-16 · Keep the workspace tile in step with an agent’s permission

- During #119 verification the Kiro PTY saw Working while the Agents list already showed NEEDS YOU. The PTY reads whole synchronized updates. A deterministic server test reproduced the disagreement at the frame boundary because the ordinary summary could wait 500 ms. Send changes into and out of Needs You before the corresponding frame. Ordinary summaries keep their pace.
- The new test went red to green on the real frame stream. The original Kiro PTY passed five consecutive runs with no change to the test or its waits. A physical terminal over a slow network remains unverified. Next is #120.

## 2026-12-16 · Wait for the project lead’s account check (#120, 0.39.0)

- A six-second account check reproduced a false failure from Setup and Manage. The caller gave up at five seconds while the broker could spend twelve checking the subscription and then still open a lead. Allow that probe time only on a lead start. Keep a pending start and its waiting roles when Manage reopens the same revision. A blocked start offers a terminal on that machine, Agents or Settings as appropriate.
- The new PTY failed before the change and passed after. The older Codex login test expected the premature timeout. It now requires success after the same six-second probe, still checks the inherited endpoint, launch arguments and duplicate request, and publishes the argument file after closing it.
- Replayed both providers against 0.38.3 and the fix using stand-ins in the terminal on Mac and over Linux SSH, and through Desktop’s local Setup and SSH Manage views. Each slow start launched once, with a false error only on 0.38.3. The person’s exact sign-in time and a live paid task are unverified. Next is #117.

## 2026-12-16 · Drive Chromium from viewport screenshots (#117b, 0.39.0)

- Wire 1.11 adds computer input. The CLI keeps PNG paths local. Chromium’s shared driver reads a tab’s accessibility tree, resolves references and sends real pointer and keyboard events. It checks document identity and takeover. The pixel terminal now uses it, including for the older selector commands. Updated the three agent integrations.
- Drove the installed terminal browser through a PTY on macOS and Linux, process and in-process. The fixture found a button from PNG pixels, checked trusted events, focus, submit, hover, drag, scroll, a 2× crop and clicks from references. It also checked denial, private fields and takeover. An early harness run answered the second question while the first was still on screen. It now waits for the dismissal frame.
- Desktop’s pane still uses WebKit. Next is the embedded Chromium connection, followed by browser presentation, background checks and the packaged comparisons. These are all within step 2 of the six-step plan.

## 2026-12-16 · Embed Chromium in Desktop tabs (#117c, 0.39.0)

- The macOS pane hosts Chromium in AppKit. Desktop and the pixel terminal use the same CDP actions. A reload at the same URL cancels pending input and invalidates the reply and the document grant. Local and SSH profiles are separate. Existing WebKit sign-ins stay in WebKit. Chromium requires a fresh sign-in.
- Ported the WebKit harness to a visual-only Chromium fixture. It checks persistent HttpOnly cookies across launches, opener and popup close, find, zoom, redaction, screenshots and real input. Tree checks use accessibility names and references, with selectors in Find. An initially populated scroll label avoids changing the fixture’s layout during the wheel check. Chromium uses sRGB because its untagged wide-gamut PNG failed the button colour check.
- A worker WebSocket reached a competing Mac service outside the SSH bridge. The profile now routes unforwarded loopback traffic to a local refusal. The regression requires the service to see nothing and the forwarded WebSocket, XHR and fetch to arrive. An immediate refusal removed 7.8 seconds of retries. Draining native temporaries after a prompt freed the view before shutdown. The fixture checks that the last tab closes.
- Checked the local and SSH command flows and reviewed nine Desktop scenes. Find’s yellow highlight moved down one bucket in the spacing report. The reviewer measured 14 px to the table divider and approved the one baseline move. The restricted port page now offers Edit address. Remaining work includes the visible agent cursor and controls, extensions, background checks and release measurements.

## 2026-12-16 · Show who is using a browser tab and give the person priority (#117d, 0.39.0)

- The tab shows its site icon and activity. A compact bar identifies the agent and offers Stop and Take over. AppKit draws the cursor, click ring and field outline outside the page. A person’s click, wheel or key cancels pending input before Chromium receives the event. Stop also clears document grants. A button test covers both actions and handback.
- The live fixture checked a click during a pending command and the pointer inside the typed field. The UI reviewer checked its capture and the pane, including the revised rounded corners and complete active title. The Find highlight returned to its earlier spacing bucket. A profile cleanup race exposed a screenshot that exited before Chromium. Captures now close through the visual app’s ordinary shutdown.
- The live tests cover the favicon, Find count and position, back, forward, a hard reload and the trusted input flow. The native history menu and print dialog still need hand checks. Next are release packaging measurements and the rest of #117.

## 2026-12-16 · Reduce the Chromium download (#117, 0.39.0)

- Keep English UI resources, ICU, both image scales, sandbox and Metal cache. Strip Desktop and its helpers. The CLI and Chromium framework were already stripped. The package excludes the optional SwiftShader and Vulkan libraries. An offline test checks the file selection for both targets.
- Release builds of 35677f3c with the two packaging scripts, ZIP and installed disk size in MiB. Apple Silicon went from 193.09 and 482.56 to 173.45 and 411.05. Intel went from 210.44 and 504.21 to 195.10 and 443.78. The installed 0.38.3 on this Mac uses 130.96 MiB. Both packages for each target passed deep strict verification before and after extraction and ran the renderer check.
- Compared identical Canvas and WebGL readbacks before and after trimming. Both targets used Metal. With GPU disabled, both versions passed Canvas and could not create a WebGL context. Intel ran through Rosetta. Native Intel hardware and final release sizes remain unverified. Next are browser memory, extensions and background checks.

## 2026-12-16 · Keep the GPU guard measuring when footprint stalls (#117, 0.39.0)

- The macOS footprint command timed out during a debugger run and then on a standalone 11 MiB Python process with no window. The guard killed the latter at six seconds with exit 137. No graphics allocation or reset explained it. The system sampler also stalled outside the guard.
- On a sampler timeout use libproc for this job only. Charge full physical footprint plus resident and swapped IOKit, IOSurface and IOAccelerator mappings for every live member, including shared pages in each process. Keep the existing limit and fail on an unreadable live task. Later ticks use the same stricter measurement without repeating the sampler timeout.
- The seven-second standalone run now completed with 8,044,928 bytes charged. Added coverage for a real child, per-PID evidence, thresholds and unreadable tasks. The reason the system service stalled is unconfirmed. Next are extension management and browser memory comparisons.

## 2026-12-16 · Local extensions in Desktop’s Chromium browser (#117, 0.39.0)

- Browser options opens a separate Chrome-style manager on the local profile. No agent tab or command channel reaches it. An embedded Alloy page rejects the manager URL, and adding a Chrome browser view to a custom window crashed in CEF, so Chromium opens its own window. The folder picker describes the access a trusted extension can have.
- A live test uses Developer mode and Load unpacked with a disposable Manifest V3 extension. Its content script and service worker change a real page, the extension survives restart, does not run on the SSH profile and stops when disabled. The options test clicks at two widths and checks the manager is absent on SSH. The Web Store disabled installation. Toolbar popups, removal and the final human folder choice remain unverified.
- Local tabs reuse Chromium’s default persistent profile. Disabled the spare renderer and bundled background apps after measuring extra idle processes. Next are project approval and off-screen checks.
- Medians of three quiet pairs on Apple Silicon. Optimized visual builds with a new private home each time. Whole Desktop and its own helpers, physical footprint at zero, one and five tabs in MiB. Chromium 175.99, 335.01 and 476.43. WebKit 0.38.3 176.28, 221.47 and 278.76. Chromium before the helper changes used 175.86, 422.25 and 562.52. The first local page’s load event after the open command took 152.55 ms on Chromium and 112.08 ms on WebKit. Command completion took 179.52 and 145.38 ms. WebKit reported the fixture hidden, so the load timing does not measure paint. This comparison excludes the OS’s first run of a newly built binary.

## 2026-12-16 · Remember development site access for one project (#117, 0.39.0)

- Desktop and pixel terminals offer Allow for this project for localhost and loopback IPs. The grant belongs to the original scheme, host and port, the folder and the machine profile. It is stored outside the project. Reset access clears project and profile grants. Confirmation dialogs keep refusal selected.
- The previous CLI failed the new PTY check because the choice was missing. The live test clicks it, opens another tab without intervention and checks that no profile-wide approval was written. Extended the Desktop site test to cover reopening the same folder and switching projects before exercising the existing Always allow path. Shared tests cover ports, machines and deceptive hostnames.
- Both clients have new dark and light approval scenes. The local fixture in Desktop now shows the requested loopback address while permission is pending. A real external SSH host remains unverified. Next are off-screen tabs, emulation and sweeps.

## 2026-12-16 · Store a remote browser profile on its workspace machine (#117, 0.39.0)

- Wire 1.12 adds private Desktop profile requests and replies. The server writes the snapshot outside the workspace under the user's home, checks the previous revision under a lock and handles downloads in bounded chunks. No browser agent action can read this channel.
- Added real codec and server tests for two Desktop installations, a concurrent connection, a terminal, relaunch, permissions, concurrent updates and clearing. Download tests cover traversal, cancellation, completion and a filename already in use.
- This is the server half. Next are Desktop's in-memory context, migration from the old Mac profiles and the live remote sign-in, download and disk checks.

## 2026-12-16 · Keep remote browser data off this Mac (#117, 0.39.0)

- A single forwarded preview left 131 files in the old SSH profile. Remote tabs now use an in-memory Chromium context. Desktop synchronizes cookies, history, approvals, local storage and portable IndexedDB records over the workspace link. Clearing signs out the machine’s tabs. Attachment responses stream to remote Downloads by default. Local saving requires a separate choice. The console shortcut cannot fall through to a local profile. Project prompts now say when permission ends.
- The first real SSH open exposed a crash when Chromium added an AppKit observer after Desktop changed the application’s class. Registering the event methods on the existing class preserves observation. The fixture now starts with an observer installed. CDP’s default Storage domain missed the private cookies. The tab’s Network domain restored the HttpOnly session cookie without copying a sentinel cookie from the local profile.
- The live SSH test ran Desktop twice with a disposable Linux account. The return visit kept the login, both stores and approval. The remote profile and snapshot had modes 0700 and 0600. Both PNGs and a 336,000 byte download arrived there. Neither quit left the test markers in the private Mac data, cache, logs or Downloads. The fixture selected the remote download choice. Local sign-in and extension isolation still pass. Reviewed both themes of the notice and project prompts.
- First launch removes old named WebKit stores, Chromium remote directories and remote grant markers. The migration test covers disposable folders and links. Real legacy user stores, the native save dialog and a physical guest were not exercised. Service worker caches and non-JSON structured clones are session-only. The embedding has no password or autofill export. Next are background tabs and responsive checks.

## 2026-12-16 · Check Desktop warnings in verify (0.39.0)

- Desktop has its own Cargo workspace. Its separate Clippy run caught ten Mac warnings that the workspace gate missed. Running the new command in Linux CI also found two unused Mac quit hooks, now built only on macOS and in tests. The desktop step now checks all targets with cli-smoke and treats warnings as errors before running the tests.
- Fixed the warnings without suppressions. The standalone Mac check passes. This changes no controls or test expectations. Next is Chrome Web Store installation for #117.

## 2026-12-17 · Install and update Chrome Web Store extensions (#117, 0.39.0)

- Local Desktop offers Install on a Store item and accepts pasted links. It verifies both CRX3 signatures, checks the ID, bounds extraction and shows required and optional access before loading a Manifest V3 folder. Startup and daily checks offer reviewed updates. A failed load restores the previous directory.
- The first live install stalled because CEF handed back different wrappers for the same manager. Checking browser identity fixes it. Removal forwards the person's click and waits for Chromium's confirmation and result. The public test in harness/x browser-store used a disposable Mac profile, rejected optional cookies, installed Word Counter 2.4 both ways, saw Chromium load its content script, updated a controlled 0.1 predecessor with the verified package and removed it.
- Tests cover tampering, traversal, signer identity, Manifest V2 refusal, permission review, downgrade refusal and rollback. The live test advanced the next check time. It did not wait a full day or fetch a historical release. The toolbar actions, popovers and per-machine extensions are next.

## 2026-12-16 · Desktop's pointer follows Cellix, and Ctrl+click and Cmd+click open what an agent names (#118, 0.39.0)

- A new hand check, `harness/x hand desktop-pointer`, drives a real Desktop window. It posts real moves, Ctrl, Cmd and right presses, reads the system cursor, and reads Cellix's grid with macOS text recognition. On the installed 0.38.3 the hand showed over rows, and Ctrl+click and Cmd+click opened the files. Ctrl pressed without a move left the I-beam over an agent's path. With this branch every step passed.
- The direct view now sends a pointer move when Ctrl or Cmd is pressed or let go, so the hand comes at once, as in VS Code. Desktop's own egui buttons, tabs, choices and checkboxes had no hand. Any hovered widget that takes presses and not drags now gets one at the end of the frame. Dividers, text fields and the workspace keep their own pointer.
- With Cellix running inside Desktop's terminal (drawing directly off, or a far Cellix that can't speak the protocol), Desktop never read OSC 22, so the pointer never changed. Mouse reports also carried Ctrl only in graphical mode and Cmd never. It now shows the pointer Cellix asks for, sends modifiers with every report as xterm does, counts Cmd as Ctrl for Cellix, and reports a modifier change in place.
- Desktop tests against the real CLI cover the direct view locally and over SSH, the terminal fallback and Desktop's own chrome. Each failed with its fix removed. Desktop's plain shell panel still has no links of its own. Cursor shapes don't show in pictures, so no tour or scenes were taken. A Linux run of the Desktop tests is unverified. Next is #116.
- The first verify failed four tests in `tests/server.rs`: each bridge exited with status 1 at once, before saying anything. The file alone and all integration tests as check runs them then passed. The cause isn't found. The failure now prints what the bridge wrote to stderr, so the next one says why.

## 2026-12-17 · Retry the inspector scene’s automatic selection (#117, 0.39.0)

- A missing first frame ID left the sample busy polling for a person’s click after the automatic picker had failed to start. Two instrumented runs reached the 18-second deadline with page diagnostics ready, selection pending and no preview. The original under-load failure had no stage trace, so its exact trigger remains unconfirmed.
- Retry the automatic selection on the sample’s next read when no query is in flight. Normal browsing still polls for the person’s click. The live browser fixture drops the first frame ID and asserts on the shipment selector and preview. It failed before the fix and passed afterward.
- The scene logs page load, selection, screenshot request and encoding. The timeout is unchanged. Extension toolbar actions are next.

## 2026-12-17 · Links in Desktop's shell panel (#118, 0.39.0)

- Desktop's own shell panel (Ctrl+`) had no links. With Ctrl or Cmd held, a web address or a path its output names now shows the hand and an underline. A click with it held opens a page in Desktop's browser, or a file in the workspace's editor at the line a `path:line` names. The server's OpenFile takes `path:line` and `~/`. Locally a path to no file is no link. Over SSH Desktop can't look, so any word shaped like a path is one, and the server says when the file isn't there.
- Tests drive a stand-in shell and the real CLI, locally and over SSH, with Ctrl and Cmd. Dropping the line made them fail. A page request is checked where the shell hands it on, so no browser starts in the test. The panel wasn't checked in a real window.

## 2026-12-17 · A client waits for a server that is still starting (#116, 0.39.0)

- Two verify runs failed on a cold start: four `tests/server.rs` tests (each bridge exited 1 having heard nothing) and the cli.rs upgrade test ("the broker never answered"). macOS checks a program on its first run. A fresh copy of the debug `cellix` took 3.1 s and 3.0 s to start the first time and 0.00 s after, at load 12–14. A relinked one took 1.8 s. At load 23, with four servers starting together, that passed the 5 s a client gave a server it started. A person meets the same after an update or on a busy machine.
- A client now waits while the server it started runs, or while any process holds the folder's broker lock, up to 60 s, as long as Desktop gives a connection. The server's process comes back from the start: through a pipe from the session's middle child, or as launchd's PID for the job. When it ends without answering and nothing holds the folder, it's started again, and the third end fails at once with "ended as it started". After 1 s the bridge says it is starting, and Desktop's connecting pane shows "Starting the workspace server…". A terminal reconnecting shows a notice saying the same. A greeting may also take up to 60 s.
- Tests slow `serve` past 7 s and make it fail on start, through test-only variables. With a 5 s bound the slow-start test failed as the verify runs had. The upgrade test now waits on the started broker the same way instead of its own 10 s. The terminal's first open waits but shows no line, because it opens before the screen loop runs. The launchd path isn't covered by these tests, which start servers in a session.

## 2026-12-17 · The terminal says the server is starting (#116, 0.39.0)

- A terminal's first open waited on a slow server with a blank screen, which reads as a hang. After 1 s it now writes "Starting the workspace server…" on the empty screen, and clears it as the workspace draws. A PTY test slows the start to 4 s, sees the line, then sees the workspace with the line gone.
- Another verify failed in a test that starts a broker itself and gave it 10 s (`a_pane_attaches_to_the_folders_broker_and_keeps_its_own_input`), with no Rust change in that run. `cargo build` and `cargo test` build two different `target/debug/cellix` (282,936,376 and 283,066,424 bytes), and each swaps its own in, so the binary a test runs has just changed. Whether macOS checks a binary it has seen before again isn't confirmed. Tests that start a broker now wait for it as a client waits for a server it started, through one helper. The PTY tests that start one already used the suite's long wait.

## 2026-12-17 · Wait for an agent's host that is still starting (#116, 0.39.0)

- The upgrade test then failed later, and 1 run in 3 alone: "could not start sh …: No such file or directory". A broker gave a new agent's host 5 s to open its socket, then returned the missing socket's error. That's the server's cold-start flaw in session hosts, and an agent started after an update on a busy machine failed with a misleading word.
- The host is now waited for while its process runs, through `apart::start_watched` as a server is, up to the same 60 s. One that ends without its socket fails at once with "the session's host ended as it started". The test starts hosts through wrapper scripts, one that sleeps 7 s first and one that exits at once; with a 5 s bound the slow one failed.

## 2026-12-17 · The shell panel in the pointer hand check (#118, 0.39.0)

- `harness/x hand desktop-pointer` now opens Desktop's shell panel with Ctrl+`, has it print a `path:line`, and checks for the hand with Cmd held. A Cmd+click there must bring the file to the front at that line, read off the status bar. It runs with the pre-release hand checks; it hasn't been run yet.
## 2026-12-17 · Publish Desktop’s test programs after the writer exits (0.39.0)

- The first Linux run of #118’s merge returned 126 on the first Vitrine connection. The test discarded stderr. Holding its stand-in open for writing reproduced 126 through the actual bootstrap script with “Text file busy”. The new regression also failed with Linux error 26. The original run cannot identify the writer.
- A parallel fork can inherit a test’s open file until exec. Only a dedicated child now opens the new script for writing. Publish it by rename after that child exits. A test keeps the old writer open through the replacement and runs the new program. The route test also prints stderr on failure. No product timeout changed.
- Next is #117’s native extension toolbar. The copied broker’s startup is being addressed separately in #116.

## 2026-12-17 · Checkpoint remote site storage while the page is open (#117, 0.39.0)

- A private profile test returned cookies without IndexedDB. A repeat under load spent 373 ms waiting for cookies before asking Chromium for the frame. The half-second close window ended with that request still outstanding.
- Start a checkpoint on main-frame load and ask for cookies and site storage in parallel. Ordinary polls collect the pair after both finish. Closing still requests fresh state within the same bound. Retry transient frame and context failures on the next checkpoint. A page that quits before any snapshot can complete may still lose its last changes.
- The visual fixture holds back the first cookie result until the renderer has replied. The old sequence failed, then three sign-in, restore and clean-profile cycles passed. Next is the extension toolbar.

## 2026-12-17 · Keep measuring the guarded job if ps stalls (0.39.0)

- A Desktop scene exited 137 at 02:44:12. The guard recorded 532 MiB peak host memory and a three-second timeout launching ps to check seven job members. No GPU total was available for that failed sample.
- Fall back after half a second to the kernel’s process status for each job PID. Only a confirmed exit removes a PID. Every remaining member still needs a charge or the guard stops the job. The memory limits are unchanged.
- The regression timed out with the old guard. With both footprint and ps stalled it measures the live process, excludes a real unreaped child and still rejects an unavailable charge. The other GPU tests pass too. Next is the browser toolbar.

## 2026-12-17 · Preserve the last connection error when a workspace exits (0.39.0)

- On Linux, Desktop saw a bridge exit with status 78 and no reason. Its stderr reader was still running when the view consumed the exit. A forced-order check reproduced that without relying on scheduler timing.
- Wait for the reader to release the diagnostic buffer before publishing the exit. Desktop keeps drawing and polling. A grandchild holding the pipe open still cannot extend the existing two-second deadline.
- The regression releases the last line after stdout closes and the child has been reaped. It checks both the reason and the inherited-pipe deadline. Next is reusing signed release bundles.

## 2026-12-17 · Reuse the same signed Mac app for a repeat package (0.39.0)

- The development browser already runs its five signed helpers from a stable SDK path. The release script stripped and signed fresh copies for every packaging attempt. Keep the signed app under the release target, keyed by its inputs and protected by a per-build lock.
- Repeat deep strict signature verification on every invocation, and give the native browser check a fresh temporary home. A failed signature invalidates the completion marker. Changes to the GUI, version and helper all select new builds.
- The offline proof checks reuse, invalidation and separate homes. Two packages each from the existing optimized Apple Silicon and Intel builds kept the identities and modification times of all ten executables, with deep strict verification each time. The native Apple Silicon renderer opened on both runs. Next is the extension toolbar.

## 2026-12-17 · Use Chromium’s own extension actions in local tabs (#117, 0.39.0)

- New tabs after a Store installation host the browser’s native extension actions. The Extensions panel can open an existing address with the toolbar while keeping the original tab and its draft intact. SSH tabs keep their isolated context.
- Exercised Chromium’s menu, unpinning, repinning, switching away and back, the action click handler and a tab-specific badge of 42. The agent input checks now also run with the toolbar. The page-popup fixture brings the child to the front before clicking Close, as a person would.
- A coordinate click could miss the native removal confirmation under load. The disposable Store fixture now invokes the enabled Remove button’s accessibility action. Two complete runs installed Word Counter by page and link, observed its content script, updated a controlled predecessor to signed 2.4 and removed it.
- Eighteen Desktop browser scenes passed the spacing check. Review clarified which tab’s puzzle piece to use. The locked display cannot make a Chrome window active. The extension popover’s appearance, anchor and dismissal by Escape and outside click still need the unlocked browser-store --actions proof and picture review. Next is keeping a closing remote tab alive until its last write is confirmed.

## 2026-12-17 · Finish remote browser saves after a tab closes (#117, 0.39.0)

- A closed tab loses network access but keeps its Chromium context until the last cookie and site storage reads and the remote write finish. Closing workspaces drains them together for up to three seconds. After half a second Desktop shows progress. A failed workspace save stays in memory for a reconnect to that machine. Quitting or restarting with pending changes offers Stay open.
- The Chromium fixture held the last read beyond half a second. The hidden context survived until acknowledgement and was then released. Desktop tests cover losing a reply after the server saved, newer edits, interrupted clearing, a second machine and cancelling quit.
- Two launches against a disposable SSH machine restored the HttpOnly login, IndexedDB, local storage and grant. The 336000 byte download and both PNGs reached Linux. Fixture markers were absent from the Mac test home and Desktop output. The lost acknowledgement was simulated. The locked screen still blocks the native extension popup check. Next are the lifecycle merge and per-machine extensions.
- Five Desktop scenes passed the spacing check. Review caught a clipped Dismiss button and an ambiguous retry notice. The notice now names the machine. The two accepted findings are inside the launcher logo.

## 2026-12-17 · The verify gate covers merges git commits by itself (harness)

- A conflict-free `git merge` commits without running pre-commit, and a merge of codex-server landed so, unverified. `harness/githooks/pre-merge-commit` now runs the same stamp check, and is installed with pre-commit through `core.hooksPath`. The merged tree is in the index there, so a merge whose tree verify already stamped passes, as a release's `--no-ff` merge of a verified branch does. `harness/test_githooks.py`, run by check, drives a throwaway repository: an unverified commit and clean merge are refused, a stamped one lands, and a `--no-ff` merge of a verified branch lands. Without the hook the merge case fails.

## 2026-12-17 · `cellix server ls`, `restart` and `stop` (#116, 0.39.0)

- `cellix server ls [--json]` lists each workspace server on the machine: folder, version, process, windows, agents and jobs running, memory, CPU and uptime. The server answers a new `server` line on its route with its process, version, start time and windows. A server from before shows `?` for these. Memory and CPU come from `ps`.
- `cellix server restart [FOLDER | --all]` steps the server down, keeping its sessions and what's unsaved. It then starts the installed Cellix and waits for it as a client waits. A terminal window on the folder reconnects by itself. `cellix server stop [FOLDER | --all] [--yes]` ends the server and what runs in it. It asks first in a terminal and refuses otherwise unless `--yes` is given. Exit codes: 0 done, 1 failed, 2 usage, 3 no server runs there, 4 not confirmed.
- Tests: a restart keeps an unsaved edit and the same agent process, with a new server process. `--all` restarts two folders' servers. `stop` refuses with 4 while an agent runs, then ends both with `--yes`. A real terminal window reconnects after a restart and takes typing. The test client now drops acks to a bridge that went with its server. Desktop doesn't follow a restart yet: its bridge's exit reads as the session ending. That, a Restart server action and the newer-version notice are next.
## 2026-12-17 · Bring the startup and pointer fixes into the browser branch (0.39.0)

- Merged the server and host startup waits, terminal startup message, pointer hand check and merge verification hook from 75a7473e. Kept all five startup checks alongside the browser checks. The interactive pointer check has not been repeated on this locked screen. Next is the guarded Linux runner.

## 2026-12-17 · Keep the Linux broker test warning-free (#116, 0.39.0)

- The replacement test now uses wait_broker, which owns its timing imports. Linux workspace Clippy caught the redundant import in the test. Removed only that import. The wait and the assertions stay the same. Next is the reusable Linux check.

## 2026-12-17 · A Desktop test waits as Desktop does (#116)

- A merge's verify failed in `chrome::machine_settings_target_the_active_live_editor_not_its_shell` ("editor handshake timed out"). It gave its stand-in editors a fixed 5 s, the test's own wait. Desktop gives a local workspace 60 s. Alone it takes 0.30 s; beside Desktop's other tests it ran past 5 s. It now waits until each workspace is live, failing at once on one that couldn't connect, up to Desktop's minute.

## 2026-12-17 · Desktop follows a restarted server (#116, 0.39.0)

- After `cellix server restart` or an update's step-down, Desktop's bridge exited 0 and Desktop said the session had ended. Desktop now notes the server's "upgrading" or "replaced" goodbye. When that link ends, it opens the folder again without the old identity, as Reopen does: an automatic reattach only takes an identity, so the first try of this was refused locally and gave no command over SSH.
- A Desktop test against the real CLI runs `cellix server restart` from a terminal and sees the view come back live with a new identity; without the goodbye's note it never did. A recovery test checks the SSH command names the folder and not the old identity. Desktop's own Restart action, the fallback for an older server, and #95's offer reaching servers are next.

## 2026-12-17 · A server test waits for the window before starting its agent (#116)

- A Linux run failed `server_stop_refuses_while_an_agent_runs_and_ends_both_with_yes` after 60 s: its agent was asked for right after the window attached, before the workspace drew, and no Allow card came. The test's helper now waits for the workspace to draw first. Three Linux runs passed after.

## 2026-12-17 · Two tests wait on what they're waiting for

- `a_stop_as_the_terminal_closes_still_ends_cellix` stopped Cellix after a fixed 2.5 s. Under the guard's low priority, with syspolicyd taking eight cores, Cellix had written nothing by then, and the stop ended it by the signal's default before its handler was in place (wait status 0xf). It now stops Cellix once it has drawn the project's file, and half a second after.
- `the_update_dialog_can_wait_and_launches_only_after_a_click` failed on Linux reading an empty marker: the stand-in launcher's shell makes the file before it writes `yes`. It now waits for the line itself.
## 2026-12-17 · Check a Linux release tree without extracting it on the Mac (harness)

- `harness/x linux-check` tests the staged tree. Pass a revision to test that release instead. The guard starts a normal-user ARM64 Debian check with its build and test limits. Two Docker volumes retain Cargo’s home and build outputs. The only bind mount is the read-only runner. The six logs go under `target/linux-check-<tree>/run.*`, including on a failed check.
- The previous private runner unpacked the sources on the Mac and copied them into Linux. Its Cargo outputs were already inside Linux. It lost the guard limits, with ten compilers observed. The pipe test exercises a staged file with unstaged edits and a container that returns logs and fails.
- On the same browser tree the old check took 1264 s, the new volumes took 1069 s cold and 525 s warm including monitoring. The peak sampled one-minute load was 56.1, 32.8 and 18.6 respectively. Sampling began partway through the old run. The guard limits and background load differed, so these runs cannot isolate the cause of syspolicyd activity. Next is reusing the Desktop handoff executable in browser tests.

## 2026-12-17 · Say plainly that extensions are off in remote workspaces (#117, 0.39.0)

- CEF 158 has no extension API for custom request contexts, so remote workspaces (off-the-record contexts) can't run extensions without a Chrome-style incognito profile, which would need a spike. The lead chose unsupported for 0.39.0.
- The Extensions button now shows in a remote workspace's toolbar and options row and opens a two-line note naming the machine; local workspaces still open the manager. `check_extensions` covers both. Record: docs/handover/117-remote-extensions.md.
- Unverified: tour and ui-expert review of the note. Next: item 2, background UI checks.
## 2026-12-17 · Reuse the browser handoff executables across test homes (harness)

- The Open in Desktop test copied the entire debug application to a new executable path in each disposable home. Link the tested GUI and CLI into one stable directory under target for both launches. Keep the links for identical bytes even when Cargo replaces the build outputs. Each run still gets its own home, browser data, project and close signal.
- Two full browser runs opened the original page. Both files matched the built binaries byte for byte and retained their device and inode across runs. This checks path reuse. The effect on syspolicyd is unmeasured. Next are per-machine extension permissions.

## 2026-12-17 · Restart from the palette, and a hung server (#116, 0.39.0)

- "Server: Restart Workspace Server" in the palette starts `cellix server restart` for the folder apart from its server, so it outlives the server it replaces; the window follows to the new one. A PTY test runs it and types into the file after.
- `cellix server restart` ends a server that hasn't gone 10 s after it was asked to step down, as a hung one doesn't: SIGTERM, then SIGKILL. Its agents run on in their own hosts; what it hadn't written is lost, and the command says so. A test server set to hang when asked (`CELLIX_SERVER_HANG_FOR_TEST`) is replaced, and its agent runs on.
- `cellix server ls` and `restart` give each server 2 s to answer their look, not the 250 ms Desktop's frequent look gives: on a busy machine a live server was missing from the list. Desktop's Restart action, its own commit, is next.

## 2026-12-17 · A server ends when its folder goes, and the guard ends what a job leaves running

- 25 test servers had outlived their tests by 4 to 20 hours, orphaned to launchd, each looking at git in a temporary folder that no longer existed, with syspolicyd at 750% and the load at 140: nine `target/debug/cellix serve …/orchard` from Desktop's tests, and sixteen `/tmp/.tmpXXXX/program serve` from Desktop's lead test (`terminal/lead.rs` links the CLI as `program`). A window or an agent kept each one, so the idle end never came.
- Product: a workspace server looks every 2 s whether its folder is still there, and once it has been gone at two looks in a row it ends what's idle: shells at their prompt, and agents idle, waiting on the person, or done. A shell running a command, or an agent at work, is kept until it finishes or goes idle and then ended, since a moved folder (`mv ~/dev/a ~/dev/b`) still takes its work; what's kept is said in the windows and in `server.log` beside the folder's sessions. With nothing kept, it ends as on SIGTERM, saving what it holds and telling its windows. A server that never made its workspace (no window came) can't tell what its agents are doing, so it leaves them running and ends alone. The verify after the first part found a test's shell waiting at its prompt in its host after its folder and server had gone; it goes now. `a_gone_folder_ends_an_idle_agent_and_keeps_a_working_one_until_its_idle` moves a folder under an idle and a working stand-in. A test's folder goes when the test ends, on a panic too, so its server goes with it. `a_server_ends_when_its_folder_is_gone` removes a folder under a server with a window attached. Gone means its lookup says it isn't there and the nearest folder above it that is sits on the device the folder was on when the server started: deleted or moved away, with the folder that held it or not (a test's temporary folder goes with its project, which a first rule, "its parent is still there", missed for six of Desktop's tests). An unmounted volume leaves the folder above on another device, whether the workspace is the mount point itself or a mount point stays behind as an empty folder on Linux; a network home that didn't answer, or any other error, isn't "not there". Either leaves it waiting, so a person's server doesn't end under them. It's compared with the nearest folder above, never with `/`, which on macOS is another volume from `/Users`. `a_server_waits_while_its_folder_is_out_of_reach_and_ends_once_its_deleted` makes the folder unreachable by a permission error for four looks, then deletes it, and `folder_gone`'s unit test gives each unmounted case another device.
- Guard: once a job ends, `harness/reap.py` looks for programs built in the job's worktree (`target/`, `desktop/target/`), run from there or through a link elsewhere, started after the job began and still running 10 s after it (`CELLIX_GUARD_REAP_GRACE`). Each is ended and logged in guard.log with its folder and command, and a job that passed fails with 70, so a leak fails verify. It doesn't look while another job runs in the same worktree. `harness/test_guard_reap.py`, in check, covers a leftover, one run through a link, one that ends by itself in time, and one that ran before the job.
- The guard's log says, for each it ended, what it held (a session host's program and folder, from the job beside its socket) and what ran under it, which name the test; it ends what runs under each too.
- Not caught: a copy of the binary (not a link) run from elsewhere, as `cli.rs`'s upgrade test makes; macOS keeps other processes' environments to themselves, so a mark set in the job's environment couldn't be read back. That test ends its broker on drop.
## 2026-12-17 · A window can draw its own grid from the workspace's data (#115 step 3, wire 1.13)

- Wire 1.13 adds the state route: `Caps::state`, `StateStart`, `Snapshot`, `Delta`, `Reply` from the server and `Watch`, `Act`, `Applied`, `Resync` from a window. A server answers a 1.13 Hello that offers state with a first snapshot (the open documents and the front one's first two screens), and from then on sends that window data, never frames. `CELLIX_STATE=off` keeps every client on frames. Old peers and clients that don't offer state are unchanged; the 1.13 golden differs from 1.12's only in the minor byte before the new messages.
- `cellix-components::state` has the replica (batches applied whole after checking epoch, base, revisions, bounds, character boundaries and line counts; gaps and unknown changes ask for a snapshot) and a first window: a tab row, the front document's numbered lines and a status row, with its own tab choice, scroll, caret and selection. Typing shows at once and waits as a pending edit; the server moves an edit past others' edits since its revision and refuses an overlap. `Buffer` keeps a journal of its latest 1024 changes in bytes for the splices.
- Tests drive the real codec: a state client is sent no frame and the server's grid-draw counter stays at 0; the same scripted presses, typing, saves and copies on a frame client and a state client leave the same files, buffers, tab facts and copied text; two windows get only what each watches; a lost batch, a reconnect, two writers and an overlapping edit each end with the window holding what the workspace holds.
- On the trace's file (10.4 MB, 160,000 lines, 113 × 29), in-process through the codec on a debug build: opening sends 4.6 KB plain, 1.3 KB on a remote link; a typed letter 204 B plain and 90 B remote both ways; a wheel notch 238 B plain and 40 B remote amortized; local echo p95 a few milliseconds. The frame route's development numbers were 1,008/140 B a letter and 2,009/172 B a notch.
- Unverified: no real client offers state yet, so nothing in the terminal or Desktop changed for the person, and the trace through `attach --stdio` still measures frames. Not on the state route yet: highlighting, suggestions (the frame route's Enter can take one), find, splits and every other surface; undo after state edits steps one edit at a time. Next: the quiet paired release baseline in the plan, then step 4 (the editor's layout on the state route, the terminal client and Desktop offering state, and #111's echo and scroll).

## 2026-12-17 · Wait for a large file's first lines in the state trace test (#115)

- `the_trace_on_the_state_route` gave the 10.4 MB file six server steps to show its first line, and a verify on a loaded machine got there first: the file is read in the background. It now steps until the line is in the window, as the person waits, up to a minute. Passed three runs in a row alone; the loaded case is argued, not reproduced. Still to do in step 4: while a large file loads, each piece read makes the server send the watched lines again (`Invalidate`), where its new length would do.
## 2026-12-17 · The release baseline for #115 (REVIEW-115 item 1)

- Paired release builds of 0.38.3 and the candidate (bcf2d57c), the trace run local and over SSH at +100 and +300 ms, three sessions each, alternating run by run with no guard job running; load 1.3–6.6 and syspolicyd 122–248% beside the runs. The table is in `docs/plans/client-drawing.md` §1 and the gates now compare against it. Medians agree between the builds; over SSH each case sits within about 30 ms of the added delay.
- Unverified: the candidate's higher p95 for a letter (39.0 against 29.7 ms locally, 168.2 against 139.5 at +100) is one set of 30 samples, to be repeated before it counts. Idle and printing CPU, memory and warm startup weren't measured in this run; step 1's paired numbers stand for those.

## 2026-12-17 · Wait in Desktop's closing test as Desktop waits for a workspace

- `closing::desktop_waits_for_real_editors_before_closing_a_machine` gave its two real editors a fixed 5 s to be live, and failed once in a verify beside other work, as `chrome`'s test did before d1fe6691. It now waits until each is live with its state, failing at once on one that couldn't connect, up to Desktop's minute. Alone it takes about a second; the loaded failure isn't reproduced.

## 2026-12-17 · Restart starts the new server only for what keeps it; a broker ends under its lock, and a window waits for the one it started (#116)

- `server_restart_all_restarts_each_folders_server` failed on claude-browser's merged tree at load 45. `cellix server restart` started each new server by connecting and leaving; one with no windows and no agents ends as its last client leaves, so it could be ending just as a window reconnected, and a terminal takes that goodbye as a stop. Restart now starts the new server itself only when agents or jobs run, which keep it; otherwise the windows start it as they reconnect, as they did already. The test also waited for nothing between attaching two windows and listing their servers; it now waits for each window's welcome and for the list to show two new servers.
- `Terminal::stand_in`, behind `closing::a_silent_client_does_not_hold_up_a_system_quit`, gave its client a fixed 8 s and failed once in a verify at load 71. It waits as Desktop does: until live, failing at once if it couldn't connect, up to a minute.
- `a_folders_broker_starts_agents_after_an_upgrade_took_its_program` found its broker's socket gone right after it had attached. A broker with nothing to do decided to end under its lock, then let go of it before marking itself ended and removing its socket, so a window accepted in between was welcomed into a broker that was going. It now ends under that lock, and a window that comes as it ends is told so and starts another, as it does when none answers. A read-only review found two more ways in, both closed: a connection accepted as the broker ended was dropped unread, and a window took that silence for a Cellix from before brokers and held the folder itself, so each connection is now answered; and a server stepping down ended its route outside the lock, so every end now goes through it. The test also attached only after the broker answered, and a broker started alone ends after two idle seconds: on a busy machine it could be gone first, so the test starts it again, as a window does.
- `a_window_attaches_again_once_its_broker_is_ended` failed in claude-state's verify with NotFound: a window gave the broker it started 5 s to answer, and beside a full check it took longer, so the window held the folder itself. A window's `launch` now says what it started (`route::Launched`), and the window waits for it as a client waits for a server it started: while it runs, up to a minute, and at once no longer if it ended without answering. A launch that can't tell keeps the 5 s. The broker's own end now removes its socket under the same lock as its idle end. `a_window_waits_for_the_broker_it_started_while_that_runs` starts a broker seven seconds late and one that exits at once.
- Left as it was: a plain request (not an attach) accepted as a broker ends is still passed to its server, and its caller hears "no reply" rather than finding no broker; the window is narrow and older than this.
- Unverified: neither race is reproduced on demand; the fix rests on the reasoning above. The Linux flake in `a_terminal_waits_for_restart_workspace_before_replacing_an_older_server` (in-process servers only, not seen again in four runs) now prints the old server's stderr if it recurs.

## 2026-12-17 · Restart a hung server only once confirmed, found from its socket (#116)

- `cellix server restart` ended a server that didn't step down by itself, and found its process only from what the server said of itself, so one stopped dead (or from before 0.39, which didn't say) couldn't be found. Now a server that doesn't answer is found as the system says of its socket: the peer of a connection to it (LOCAL_PEERPID, SO_PEERCRED), known before anything accepts it, or, where its backlog is full and no connection can be made, the process holding the socket (`lsof -t` on macOS, `/proc/net/unix` and `/proc/*/fd` on Linux). Connections on that path are bounded (2 s): on Linux a connect to a full backlog waits for good, and restart hung with it.
- Before any signal the process must be this user's and run a program named `cellix`, so a number taken by another program since is never signalled (`only_this_users_cellix_is_ended_as_a_server`).
- Ending a hung server loses the edits it hadn't saved, so it's done only once confirmed: asked in a terminal, otherwise exit 5 with the reason, what keeps running and the `--force` command. Afterwards it says what was lost and what kept running.
- Proved on a server stopped with SIGSTOP while an agent runs in it: unconfirmed it's left alone; with `--force` it's ended, the agent's process is the same, and the agent answers `cellix agent send` through the new server (`server_restart_ends_a_stopped_server_and_its_agent_answers_from_the_new_one`). Agents run in hosts of their own, holding their PTYs, so "agents keep running" is what the test shows. A full backlog: `server_restart_ends_a_stopped_server_whose_backlog_is_full` (on macOS a full backlog refuses at once, found by lsof).
- Mixed versions: 0.38.3 understands the step-down (`Shutdown { keep_sessions }` is in its wire) but not the facts request; `server_restart_replaces_a_server_that_doesnt_say_its_process` stands in for it, and `server_restart_replaces_a_0_38_3_server` (ignored; needs `CELLIX_OLD_FOR_TEST`) passed here against the installed 0.38.3.
- Unverified: the Linux paths of the full-backlog test (blocking connect, `/proc` lookup) run only in the batch's Linux check. Next: Desktop's Restart Workspace Server on these.

## 2026-12-18 · Restart signals only the verified listener, looked at again before each signal (#116, batch 2 review)

Codex's batch 2 review (findings 1, 2, 3 and 6) found ways `cellix server restart` could signal the wrong process or wait for good. All four are fixed, each with a test that failed before (fake process table, recorded signals; no real signal reaches another process):

- 1: restart took the pid from the server's own facts reply when it answered, and the kernel's socket peer only otherwise. Now the server is the process listening on its socket, as the system says; a facts reply naming another process leaves both alone (`a_server_that_names_another_process_than_its_socket_holder_is_left_alone`).
- 2: the process was checked once, before an open-ended question, then TERM and KILL went to the bare number. Now a process is its number, user, program and start time (`hold::started_of`), looked at again right before each signal, through a pidfd on Linux, which holds the process itself. One replaced while asking is left alone (`a_server_replaced_while_asking_is_not_signalled`); a number taken between TERM and KILL gets no KILL (`a_number_taken_between_term_and_kill_gets_no_kill`); one that answers again after the question is stepped down, keeping what it hadn't saved (`a_server_that_answers_again_steps_down_and_is_not_signalled`). The code is in `server_cli/ending.rs`.
- 3: the Linux fallback took the first `/proc/net/unix` line at the path. Now only listening stream sockets count, the path is read whole (spaces too, past the padded inode), and more than one listener, or more than one holder, is refused (`the_listener_is_the_listening_stream_socket_at_its_path`).
- 6: the step-down's connect had no bound. Each step of asking a server to end now has 5 s (`a_step_down_to_a_full_backlog_gives_up`, which waits for good on Linux without it).
- Unverified here: the pidfd path and the `/proc` lookup run only in the Linux check.
## 2026-12-17 · A state window in parts, with panes on their own documents (#115 step 4)

- `cellix-components::state::window` is now a `Window` that lays out parts: `Chrome` (tab row and status row), `Pane`s side by side, each on its own document with its own scroll, caret and selection, and `Prediction` (the waiting edits, their rebasing and confirmation). The window watches every document a pane shows, merges what two panes want of one document, and lets go of a document no pane shows. A press in a pane gives it the keyboard; the wheel scrolls the pane under the pointer. The state route's server test helpers moved to `server/state_harness.rs` for other state test modules.
- Tests: the window's eight tests and the server's ten pass unchanged; `panes_side_by_side_watch_both_documents` is new. Unverified: nothing yet opens a second pane but a test (splits are claude-surfaces'). Next: the repeated letter p95 sets on the frame route, then the editor's layout on the state route.

## 2026-12-17 · The terminal window can draw from the workspace's data (#115 step 4)

- With `CELLIX_STATE=on`, `cellix` offers state in its Hello. Once the server starts the state route, the terminal window draws a `Window` from its replica instead of the server's frames. Keys, the mouse and a pasted text go to that window, and what changes the workspace goes as actions. A resize lays it out again and watches what it now shows. Something it can't read twice makes it connect again on frames. `cellix-components::state::Client` takes the state messages into the replica and window and says what to send, the same for the terminal, the tests' state client and, next, Desktop.
- The letter p95 rise on the frame route didn't hold: two more alternating sets of 30 on a quiet machine gave 35.2 against 36.8 ms locally and 153.9 against 155.4 at +100, with which build is slower changing between sets (plan §1).
- Correction: a large file loads in two pieces (16 KiB, then the rest), so the watched lines are sent again once per open, not once per piece, in the same batch as the change. That isn't worth a wire change, and it is no longer a to-do.
- Tests: `a_terminal_offering_state_draws_the_file_and_types_into_it` drives the real terminal `Remote` against an in-process server and fails without the state hook. Unverified: nobody has run the real binary with `CELLIX_STATE=on` beside a person; on that route it shows open files only. Next: the editor's layout on the state route (on claude-surfaces' `Look`), Desktop offering state, then terminal objects.

## 2026-12-17 · Theme, the measures, the file icons and the text box move to cellix-components (#115 step 4)

- So a window drawing its own grid draws with the same colours, measures and boxes as the server's view: `theme.rs`, `measures.rs` and `field.rs` moved whole (with history) into `cellix-components`, with `explorer::file_icon` as `icons::file_icon`. The CLI's `crate::theme`, `crate::measures` and `crate::field` re-export them, so no caller changed.
- `Theme::token` and `Theme::cell_shade` need `cellix-lang` and `cellix-doc`, too heavy for the shared crate (tree-sitter, PDF), so they stay in the CLI as the trait `theme::KindColours`; `editor.rs`, `review.rs` and a table test import it. `cellix-components` now depends on `cellix-core` for the text box's `Buffer` and selections (no cycle: cellix-core depends on no Cellix crate); it calls none of its file methods. Desktop's lockfile gained cellix-core and its dependencies.
- Unverified beyond the moved tests and Clippy: nothing draws differently. Next: stable command ids, then wire 1.16.

## 2026-12-17 · A program's screen as data, drawn by one painter (#115 step 4)

- `cellix_wire::state::program` has a program's rows as data: runs of cells of one look, with colours as the program named them, every attribute a terminal draws (five underline kinds and their colour, strike, links, wide chars, combining marks), and no blank cells at a row's end. `cellix_components::terminal::draw_rows` paints rows into the grid, and the frame route now draws every terminal pane through it from `Session::shown_rows`, so the state route will paint programs with the same code. The palettes and colour table moved there from `dock.rs`. The plan's new §8 records the program object agreed with claude-1 for wire 1.17 (head, shift, rows, pictures, input, queries, pace).
- Tests: `a_programs_rows_as_data_draw_as_its_screen_does` sends a screen's rows through the wire's encoding and draws them cell for cell as the frame route does. The whole lib suite passes. The first run caught the painter filling selection past the program's last column into a pane one column wider (`the_buttons_by_selected_output_end_where_it_ends`); it now paints only the program's columns.
- Unverified: the grid can't yet show strike, underline kinds, their colour or a link, so they travel unseen for now; a combining mark is now drawn with its cell where the frame route used to drop it. No tour was taken: by the test the frame route's terminal cells are unchanged. Next: the program object on wire 1.17 (head and screen rows for a watched program, row diffs per window).
## 2026-12-17 · Folders, questions and commands go to a state window as data (#115 step 4, wire 1.16)

- Wire 1.16, agreed with claude-1 and claude-state. The `Shell` also carries each tab's remote and incomplete marks, the folder's name and the branch. A window watches a folder's id (`TREE` for the root) and is sent its entries as a `Folder`, then what changes as `Entries` from a journal of 16 steps, past which the whole folder goes again. The workspace's question (`Confirm`) is a `Question` object every window gets, answered by an `Act` on its id and `Gone` from all once answered. A command goes as its stable id (`cellix_components::commands::IDS`, 180 of them, one per palette command, tested unique), run only where the palette could run it, refused with the reason otherwise. `Discard` closes a document without saving. A peer before 1.16 gets none of these kinds; golden `wire-1.16.bin` and a test reading a Shell across 1.13 and 1.16 both ways.
- The server (`server/state_tree.rs`) lists a folder on its first watch, as the frame route's expand does, and after that every 2 s on a thread, taking the result in on the loop: for 5,000 files the read takes 44 ms on its thread, starting it 0.02 ms of the loop's time and taking it in 3.9 ms. It keeps no listing no window watches. The replica checks a folder's order and names and applies a folder batch whole or not at all, as it does documents. The links' shared state (origins, folders, the question) is one `state::Shared` on `Core`.
- Trace on a git repository of 5,000 files: opening it costs 205,198 B plain, 13,257 B remote; every file's letter changing 210,109 B / 13,254 B; one new file 291 B / 175 B. Grid draws stay 0.
- Unverified: no window draws the tree, the question or a command yet (the tree is the next surface, the dialogs later). A question the frame route raised for its own window (Close's Save / Don't Save) answered from a state window runs as that state window's answer. Next: the window's `Look` (theme and measure), then the tab row through a shared component on both routes.

## 2026-12-17 · Answers, discards and commands on the state route act on what the window meant (#115 step 4, batch 1 review)

- From Codex's read of batch 1 (`codex-open/.handover/batch1-review.md`, items 3, 4, 7, 8, 10 and the minor check), each with a failing test first:
  - A Discard carries the revision the window decided at, and is refused once another window has typed since (it threw that edit away).
  - Each question asked gets a fresh id with the window that asked it and the file in front of it (`App::raised`, set in `put_question`), not an id from its words; an answer runs under that window's view, so Don't Save closes the file being closed there, and is refused where that file was typed in since or the window has gone (Cancel always runs). An answer to a question asked again in the same words is refused.
  - A command goes to the document it acts on and runs with that document in the acting view's pane for that moment only; the shell takes none yet. Before, `save` sent from a window ran on whatever the server's pane showed.
  - The shell goes out when anything it carries changes, the branch as much as the tabs.
  - A folder gone before its listing came is closed in the replica; a folder opened again passes over changes from the watch before until it's sent whole; a watched folder gone when a snapshot is made is told `Gone` in the next delta.
  - A 1.13 window's Command, Discard and Answer are refused.
- Tests: the seven in `server/state_tree_tests.rs` and two in the replica's, all red first; the whole cellix library suite passes. Not changed: a frame window answering the question (which every window shows) still answers under its own focus, so between two frame windows the same wrong-file answer can happen; that's the frame route's, to bring onto `raised` with the dialogs surface. Next: the window's `Look`, then the tab row.
## 2026-12-17 · Heavy guard runs wait their turn in a queue

- With seven agents sharing the guard and heavy runs (verify, linux-check, tour, scenes) asking for one slot with `CELLIX_GUARD_SLOTS=1`, a scenes run waited over an hour: waiters retried every 2 s, and a job beside another moved into the first slot the moment it freed, so heavy runs lost to every targeted job. A heavy run now takes a ticket named by its arrival, and only the oldest live ticket may take the first slot; while one waits, other jobs take only a slot past the first and don't move up. A dead guard's ticket is dropped. `harness/test_guard_queue.py` (in `check`) failed on the old guard (a heavy run started after two later jobs, and four heavy runs started in reverse) and passes now.
- From 20:19 to 21:45 nothing ran at all. The disk had 19 GB free, the guard admits nothing under 20, and the reason showed only in each waiting job's own output, so agents read it as starvation. A waiting job now writes its reason to `guard.log` once per kind of reason, where `harness/x status` shows it. The new test fails on the old guard and passes now. Clearing Codex's finished scratch builds and the 0.38 release trees took the disk to 38 GB.
- Unverified: guards in worktrees that haven't merged this still race the queue; they follow it once they merge.
## 2026-12-17 · A Ports list in the side pane (#110, 0.39.0)

- The side pane has a Ports tab (View: Show Ports, a globe). It lists the ports the workspace's programs listen on (found every 3 s while it stands, by the process tree of each tab, as the clash check does) and the ports this window forwards to its own computer over SSH, each with Open in browser and Stop forwarding. Open asks the window to open `http://localhost:PORT`, which Desktop's tunnel forwards; Stop sends the window a `StopForward`, which cancels its forward. A narrow pane says Open and Stop, and a narrower one shows a row's buttons only under the pointer, so the number never gets covered.
- Wire 1.19: `ClientMsg::Forwards` (a window tells the server what it forwards, remote and local port) and `ServerMsg::StopForward`. Each is sent and heard only at 1.19 or later; tests attach as 1.18 and see the forward ignored and no stop sent. The model (rows with the remote port as their id, actions as (id, action)) is in `cellix-components::ports`, so a client that draws from state can use it; the drawing is still the cellix crate's, since Theme isn't in the components crate.
- Proved: App tests for rows, Open, Stop, a real program's port and narrow panes; two server tests over the wire; and `over_ssh_a_remote_dev_server_is_listed_opened_and_stopped` (run with `CELLIX_PORTS_SSH`, `--ignored`), which reaches a Linux Cellix in a Docker sshd over ssh, starts `python3 -m http.server 5173` in its terminal, sees it listed with the window's forward, presses Open (the window is told to open `localhost:5173`) and Stop (the window is told to cancel 5173).
- Desktop's half: it reports its tunnel's routes with `Forwards` (when they change, to a 1.19 server) and cancels one on `StopForward`, through claude-browser's `Browser::forwards()` and `stop_forward()`. The drawing moved to `cellix-components::ports` (`PortsView`: layout, draw and press from `PortRow`s, theme and measure), so a client that draws from state can use it; the cellix crate only gathers the rows. Pictured: tour scenes `175-ports-{wide,narrow,narrowest}` (dark, hover, light; `CELLIX_TEST_FORWARDS=5173:51173,8080:51080` stands in for a window's forwards, since a terminal client forwards nothing) and Desktop scenes `ports-dark`/`ports-light` with two forwards. `ui-expert` found no clipping or air failures; the descender of the "g" in "Stop forwarding" is 3 px over its chip's foot, as Problems' "Ask Agent" is in the baseline, so it is accepted for these scenes. The buttons-under-the-pointer state (a pane too narrow for even Open and Stop) is covered by an App test but not pictured: no tour size reaches it. Not proved by a run: Desktop's tunnel over a real SSH link (the live test drives the server over ssh, not Desktop). No terminal client forwards, so its tab lists listeners only.


## 2026-12-18 · Every answer to the workspace's question goes one way, and stale commands and Gones can't reach the wrong work (#115 step 4, #130, batch 2 review)

- From Codex's read of batch 2 (`codex-open/.handover/batch2-review.md`, items 4, 5, 7 and 8), each red first:
  - Every answer goes through `App::answer` (`app/answers.rs`): a frame window's key or click as much as a state window's. It runs under the view that asked, with the file the question was about in front of it for that moment, then puts the pane back. Before, a key called `choose` directly, so Don't Save in a window showing b.txt closed b.txt, and a question raised by a state window's command on a file behind another couldn't be answered about it. This is #130's fix, on both routes; `don_t_save_in_another_window_closes_the_file_asked_about` has two frame windows.
  - A question records every unsaved file at its revision; Quit's Don't Save asks again (under a new id) where that set changed, and Close's Don't Save or Reload where the file did.
  - A document command is refused past the revision it was sent at: a queued undo undid another writer's edit.
  - A folder's id names one life of it: gone from the disk or its parent's names, its id (and those under it) is retired, and the path made again is a new folder. A late Gone closed a folder the window had opened again.
- Tests: six new (five in `server/state_tree_tests.rs`, one in `app/views_tests.rs`); the whole cellix library suite passes. Next: the window's `Look`, then the tab row.
## 2026-12-17 · A state window draws in its person's theme, with its client's measure (#115 step 4)

- `cellix_components::look::Look` is what a window draws with: the theme, and the measure. `Window` has `theme`, which the terminal client sets from its own appearance at each draw; `Window::draw` and `Window::input` (and `state::Client`'s) take the client's measure, since `FontMeasure` keeps `RefCell` caches and can't be shared across threads. `Chrome` draws the tab and status rows in the theme's `tab`, `tab_active` and `status`, in place of fixed colours. Pane drawing takes the `Look` next (claude-state).
- Test: `the_chrome_is_drawn_in_the_window_s_theme`, dark and light, red against the fixed colours first. Unverified: nothing uses the measure yet; the tab row is still the step 3 sketch, not App's. Next: the tab row through one shared component on both routes, then the folder relist driven by the file watcher.
- Codex's batch 1 review (13): tickets were named by the whole second, so two in one second could swap order by pid, and a dead guard's pid reused by a live process kept its ticket at the head for good. A ticket is now named to the microsecond and holds its guard's start time, and one whose pid now runs something else is dropped. `test_guard_queue.py`'s new test failed on the old guard and passes now. Codex's batch 2 review (12) then found the ticket readable before its start time was written, and an older guard's empty ticket dropped as stale, which would leave that guard's heavy run waiting for good: a ticket is now written under a name the scan skips and renamed into place, and an empty ticket holds its place while its pid runs. That test failed on the previous version and passes now.
- Two more for the guard (2026-12-18). A guard whose own ticket vanished while it waited puts it back under its own name: claude-desk's heavy run waited 45 minutes after an older guard dropped its live ticket. Under 30 GB free (`CELLIX_GUARD_PRUNE_GB`), a guard first deletes its own worktree's incremental sessions that no build has touched for 6 hours, once a job, and logs how many: incremental caches held 92 GB across eight worktrees, and the disk fell from 65 to 19 GB free in three hours. Both new tests in `test_guard_queue.py` failed on the previous guard and pass now. Codex's batch 3 review (6) then found the pruning read names back through the shell, so a name with a newline became two removals, and it matched any `*/incremental/*/s-*` under target: it now looks only at sessions directly under a profile's `incremental` folder, lets `find` remove them, and prunes nothing when the disk can't be read; tickets compare start times in UTC, so guards in different zones agree. Its test (a session named with a newline, a decoy folder the split would name, a stale folder outside incremental) failed on the previous version and passes now.
- Codex's batch 4 review (4) then found pruning could still reach a folder at the same depth or a profile linked elsewhere, and counted a newline name twice: it now looks only under Cargo's own profiles (`target/{debug,release}` and one folder deeper for a target triple or air), skips any root with a link on the way, one that resolves outside this worktree's target, or one whose profile folder has no `.cargo-lock` (Cargo leaves one in every profile it builds into), and counts only removals that succeeded. Its test (a same-depth decoy and a profile linked to another folder) failed on the previous version and passes now.
- My UTC change broke the queue for older guards: guards before it wrote start times in the system's zone, so a UTC-only guard read their live tickets as stale and dropped them, and claude-surfaces' verify waited 90 minutes unadmitted. A ticket now matches in UTC or in the system's zone, whatever TZ the reading guard has. Its test (a ticket in the system's zone, read by a guard running with TZ=UTC, holds a heavy run back until its guard ends) failed on the previous guard and passes now.
- Pruning by age now follows how near the disk is to the guard's 20 GB floor: under 30 GB a session left alone for an hour goes, under 22 GB one left for ten minutes (`CELLIX_GUARD_PRUNE_ALL_GB`). Six hours never caught up: the caches regrew 27 GB in five hours across eight worktrees, and every job stopped at the floor twice on 2026-12-18. Its test failed on the previous guard and passes now. A guard prunes nothing while another guarded job runs in the same worktree, whose build may be using the very files that look stale (Codex's batch 7 review, 1); that test failed on the previous guard and passes now, and the queue tests now prune only where a test asks, since the real disk decided before.
- The Linux check no longer installs its packages from Debian's mirrors on every run: they're in an image built once from `harness/linux/image.sh` and named after that file's hash (`cellix-linux-check:<hash>`), and a check without it builds it (three tries) or, failing that, installs them in the container as before. Twice on 2026-12-18 a mirror's dropped connection or mid-sync index failed a check before any test ran. The runner and image.sh are found beside check.sh, not from the current folder (batch 7 review, 11), and test-check.sh's stand-in accepts only those two mounts. Unverified until batch 7's Linux check runs with it.
- Every guarded job now takes a queue ticket, named with how many slots it may use, and slot N goes to the oldest waiting job that may use it. A job allowed two slots used to take none, so after full verifies moved to CELLIX_GUARD_SLOTS=2 claude-gate's verify waited 90 minutes and gave up (exit 75) while about eleven later jobs ran. An older guard's ticket, named without its slots, counts as one slot. Its test (two slots held, a two-slot job waiting, four later two-slot jobs) failed 3 times of 3 on the previous guard and passes now; a one-slot job waiting still leaves the second slot to a later job. A job keeps its ticket until it's admitted, not just until it holds a slot, and moves up to the first slot behind older jobs only, so one held in the second slot by the load rule keeps its turn (claude-review); that test failed on the previous version and passes now.
- Low on disk, the guard also removes this worktree's profile artifacts (`deps`, `build`) that no build has written for a day: each rebuild leaves the last one's hashed files behind, and they held 44 GB in one worktree on 2026-12-19, when every job sat 40 minutes at the floor again. Its test failed on the previous guard and passes now.
## 2026-12-17 · Restart starts the new server only for what keeps it; a broker ends under its lock, and a window waits for the one it started (#116)

- `server_restart_all_restarts_each_folders_server` failed on claude-browser's merged tree at load 45. `cellix server restart` started each new server by connecting and leaving; one with no windows and no agents ends as its last client leaves, so it could be ending just as a window reconnected, and a terminal takes that goodbye as a stop. Restart now starts the new server itself only when agents or jobs run, which keep it; otherwise the windows start it as they reconnect, as they did already. The test also waited for nothing between attaching two windows and listing their servers; it now waits for each window's welcome and for the list to show two new servers.
- `Terminal::stand_in`, behind `closing::a_silent_client_does_not_hold_up_a_system_quit`, gave its client a fixed 8 s and failed once in a verify at load 71. It waits as Desktop does: until live, failing at once if it couldn't connect, up to a minute.
- `a_folders_broker_starts_agents_after_an_upgrade_took_its_program` found its broker's socket gone right after it had attached. A broker with nothing to do decided to end under its lock, then let go of it before marking itself ended and removing its socket, so a window accepted in between was welcomed into a broker that was going. It now ends under that lock, and a window that comes as it ends is told so and starts another, as it does when none answers. A read-only review found two more ways in, both closed: a connection accepted as the broker ended was dropped unread, and a window took that silence for a Cellix from before brokers and held the folder itself, so each connection is now answered; and a server stepping down ended its route outside the lock, so every end now goes through it. The test also attached only after the broker answered, and a broker started alone ends after two idle seconds: on a busy machine it could be gone first, so the test starts it again, as a window does.
- `a_window_attaches_again_once_its_broker_is_ended` failed in claude-state's verify with NotFound: a window gave the broker it started 5 s to answer, and beside a full check it took longer, so the window held the folder itself. A window's `launch` now says what it started (`route::Launched`), and the window waits for it as a client waits for a server it started: while it runs, up to a minute, and at once no longer if it ended without answering. A launch that can't tell keeps the 5 s. The broker's own end now removes its socket under the same lock as its idle end. `a_window_waits_for_the_broker_it_started_while_that_runs` starts a broker seven seconds late and one that exits at once.
- Left as it was: a plain request (not an attach) accepted as a broker ends is still passed to its server, and its caller hears "no reply" rather than finding no broker; the window is narrow and older than this.
- Unverified: neither race is reproduced on demand; the fix rests on the reasoning above. The Linux flake in `a_terminal_waits_for_restart_workspace_before_replacing_an_older_server` (in-process servers only, not seen again in four runs) now prints the old server's stderr if it recurs.

## 2026-12-17 · Restart a hung server only once confirmed, found from its socket (#116)

- `cellix server restart` ended a server that didn't step down by itself, and found its process only from what the server said of itself, so one stopped dead (or from before 0.39, which didn't say) couldn't be found. Now a server that doesn't answer is found as the system says of its socket: the peer of a connection to it (LOCAL_PEERPID, SO_PEERCRED), known before anything accepts it, or, where its backlog is full and no connection can be made, the process holding the socket (`lsof -t` on macOS, `/proc/net/unix` and `/proc/*/fd` on Linux). Connections on that path are bounded (2 s): on Linux a connect to a full backlog waits for good, and restart hung with it.
- Before any signal the process must be this user's and run a program named `cellix`, so a number taken by another program since is never signalled (`only_this_users_cellix_is_ended_as_a_server`).
- Ending a hung server loses the edits it hadn't saved, so it's done only once confirmed: asked in a terminal, otherwise exit 5 with the reason, what keeps running and the `--force` command. Afterwards it says what was lost and what kept running.
- Proved on a server stopped with SIGSTOP while an agent runs in it: unconfirmed it's left alone; with `--force` it's ended, the agent's process is the same, and the agent answers `cellix agent send` through the new server (`server_restart_ends_a_stopped_server_and_its_agent_answers_from_the_new_one`). Agents run in hosts of their own, holding their PTYs, so "agents keep running" is what the test shows. A full backlog: `server_restart_ends_a_stopped_server_whose_backlog_is_full` (on macOS a full backlog refuses at once, found by lsof).
- Mixed versions: 0.38.3 understands the step-down (`Shutdown { keep_sessions }` is in its wire) but not the facts request; `server_restart_replaces_a_server_that_doesnt_say_its_process` stands in for it, and `server_restart_replaces_a_0_38_3_server` (ignored; needs `CELLIX_OLD_FOR_TEST`) passed here against the installed 0.38.3.
- Unverified: the Linux paths of the full-backlog test (blocking connect, `/proc` lookup) run only in the batch's Linux check. Next: Desktop's Restart Workspace Server on these.
## 2026-12-17 · The harness gets out of the agents' way (#123, first landing)

- What a harness's agents are told is now the goal, the reasons and what done looks like. Delegating is the lead's call, with when it pays; finished work is checked once against its criteria; a contract that asks for an independent review (science, publication) has it once, with two rounds of fixes before the lead tells the person what's open. Gone: "Have the reviewer review what you change", "Don't start helpers of your own", "Don't do those steps yourself", the five-command step list and "at once". The words came from Anthropic's "Unhobbling agent harnesses" (8 December 2026) and a `/claude-api prompt-audit` of the role files, the assignment note, the plan's fan-out words and the skills. Role files written before are put right in what a session is told (`roles/before.rs` keeps the old text word for word), and still count as approval's when the harness is taken off.
- One way in, one command out: assigned work reaches its session as a message carrying the work, its criteria and the pace, sent to the session that takes it rather than through the lead; `cellix harness done N` reports it (Cellix runs pull, acknowledge and finish, which still work for a release). `cellix harness report "…"` records what stops an agent, shown under Now in Manage harness until cleared (approval record schema 13). Manage harness's settings have Pace (Take the time needed, Finish fast) and a time limit, also `cellix harness pace`; agents hear it with their work, and the prompt hooks (and Claude Code's after a tool call) add the time gone at most every quarter of an hour.
- The eval (`harness/eval`): real Claude Code sessions (Sonnet 5.5), isolated from the person's setup, the same three tasks, 3 runs each, the old words against the new, scored by checks the agents don't see. Every run met its criteria in both. Per run, before → after: merge $0.32, 0.34, 0.32 → $0.09, 0.11, 0.10, output tokens 3709, 3348, 2878 → 1755, 2176, 2049; export $0.34, 0.26, 0.26 → $0.11, 0.11, 0.11, output 4758, 4238, 3961 → 2958, 2346, 2482; the task with its data file missing, $0.11, 0.09, 0.10 → $0.09, 0.09, 0.09, all three runs reporting the file missing either way (before in their reply, after with `cellix harness report`), none making prices up. The old words ran a second session, the reviewer, on every task, which the new left to the lead, and none chose one. The ranges don't overlap for merge and export; for the missing file they do. Wall time ran from 20 s to 12 min with no relation to the work (one run with 400 output tokens took 740 s), so it measures the API's latency here, not the words. Spent $3.35, plus about $0.10 for a run cut off by a quiet window.
- The eval caught a regression in the new words: on the first version, both runs started on the open to-do in their first turn, before anything was assigned. The words now say an open to-do waits for the person, and with nothing assigned or typed, start nothing and ask; those two runs ($0.31) are set aside in `results/superseded` and counted in the spend.
- The ui-expert's review of the pictures found a card scrolled part way off the page painting over the tab row (before this change too): panels are now cut to the page's body. Pace and Time limit end on the column's edge, a report's words take the column's width, and who reported it is in the warning colour. The air check's mark on "HARNESS SETTINGS" in the new scenes is its "TT" read as a line, accepted.
- Unverified: the new words on Opus or Codex (the eval ran Sonnet, on small tasks a single session suits; a task that splits would test when delegation is chosen). The stand-in `cellix` can drift from the real one; the commands the words name pass the App and PTY tests. Next in #123: effort per role and a pinned model or effort passed to the agent instead of blocking its start; a reviewer for work the person marks as needing a second look; `cellix harness evaluate` with cost.

## 2026-12-17 · `cellix agent` and agents' hooks reach Cellix from a linked worktree (#124)

- Run from a linked worktree (`.claude/worktrees/<name>`), `cellix agent send` said no Cellix had the folder open, and an agent started there with `cellix agent run --cwd` was never heard to be ready, so its task wasn't typed in. Both looked for the socket at the folder and at `git rev-parse --show-toplevel`, which in a linked worktree is the worktree itself; the Cellix with the project open serves the main checkout. The commands (`agent`, comment replies, `browser`, `harness offer`) and the hooks now try the main checkout last (`hook::sockets`), the hooks only when nothing else answered. Where an agent's to-dos are logged is unchanged.
- Tests, red first with a real `git worktree add`: the hook's session start from a worktree is heard by the Cellix serving the main checkout (it failed without the fix), and the real binary's `cellix agent ls` and `send` from a worktree reach the Cellix. Unverified: a real Claude Code started with `agent run --cwd` in a worktree; the hook path it takes is the one the test drives.

## 2026-12-17 · Reading a to-do no longer clears it (#125)

- `cellix todo describe N` with no words cleared the description; an agent in the harness eval ran it meaning to read the to-do. It now prints the description, `describe N ""` clears it, and `cellix todo show N [--json]` says the whole to-do: state, owner, priority, sub-tasks and description. The skill says so. Tested through the real binary in `todo_verbs_write_the_workspace_list`, which asserted the old clearing and now asserts all three.

## 2026-12-17 · The person can see and reach every agent's helpers (#128, #129)

- Seven helpers stood nowhere in the Agents list. A Claude Code helper is linked to its conversation by what Claude Code writes of its process, and a helper's own row was taken to stand for it from then on, but that row only exists once its hooks say something, and from a linked worktree they never reached Cellix (#124). A helper now has its row until its hooks report, and the same one after.
- A press on a helper's row opened peek where nothing drew it: the agents layout skipped peek. It's drawn there now, and a notification asking for a helper opens it in peek rather than making it the pane's tab. Keep as Tab (peek's header) gives it a pane.
- Desktop's agents layout gave the list's room to the panes, for a sidebar of Desktop's own that lists workspaces, not agents: four panes and no way to the agents. The workspace now draws the list itself under Desktop, and both lists keep each agent's helpers right under it, a step in (they were sorted apart by state). The header says "1 session · 8 helpers" where it said "1 sessions" over nine running.
- `env -u CELLIX_NAME cellix agent run` still recorded the caller as the parent, since its session was found by where it's held: a parent is now only a caller that names itself.
- Tests: an App test with a Claude helper linked before its hooks report (red, then green), a Desktop-shaped App test (direct Desktop, agents layout: the list beside the panes, the helper under its agent, its screen on a press, keys reaching it, Keep as Tab, the header's count), and a PTY test where a real lead starts one helper as itself and one with its name put aside (red: both had it as parent). The test that kept the list out of Desktop's layout now keeps it in.
- Pictures: tour scenes 175-layout-helper and 176-layout-peek (new), 172, 173, 250, 253 and 254 again, and Desktop's agents and local-agents scenes; the air check passes. The ui-expert's review found the layout's helper row joined nothing (its line nearly unseen, its mark nowhere near its agent's): it now has the side pane's bent line and "helper" word, its mark under its agent's name. Peek in a pane stood 28 px from its left line, 18 from its right and 55 over its foot; it stands a column from each now. Desktop's list took half the window beside its sidebar, and is narrower (26 columns). The peeked helper's row is the chosen one while peek shows it. Left as it was: the gaps round the "·" in peek's header.
- Unverified: a real Desktop window driving it end to end (the App test drives the grid Desktop paints); Desktop's scene shows the list with no agents running, the terminal tour the list with a helper. Light theme pictures of the new scenes weren't taken.

## 2026-12-17 · A program's lines keep their numbers as they scroll (#115 step 4)

- A session watched on the state route numbers its lines: the screen's top row is `base`, and a line keeps its number as it scrolls into history, so a window will keep what it holds by number and nothing has to move when output scrolls (plan §8). The count is exact: while counted, the main screen's history limit is raised by 1024 lines around each chunk of output, so its growth is the number of lines that went in, and the oldest go in a batch once half that room is used. A region scrolled under a fixed top row counts nothing. A resize, a cleared history, the alternate screen, a chunk that fills the room, or numbers near the top start a new epoch. `Session::row(line)` gives any numbered line as data. Nothing calls it yet but the test; the server's link comes next.
- Tests: `a_programs_lines_keep_their_numbers_as_they_scroll_into_history` writes 12,000 lines a hundred at a time past a full history and checks that every line kept its number, that a fixed-top region scroll counts nothing, and that each epoch event starts a new epoch.
- Correction to the entry before: a tour was taken after it. The seven terminal scenes are pixel-identical before and after the painter, apart from spinner frames. A grid dump of a screen with every attribute, light and dark, with keys on and off, differs only in the combining mark, which is now drawn. The ui-expert's four findings in those scenes were already there before (#126); the terminal's 7 px inset is mine to fix next.
- Unverified: the margin adds up to 1024 lines of history (about 5 MB at 200 columns) to each counted program while a window watches it. Next: the 7 px inset, then wire 1.17 once 1.14–1.16 are on int-039.

## 2026-12-18 · Fixes from batch 1's review (Codex's findings 1, 2, 5, 6, 9, 11, 12)

Each finding was shown by a test that failed first, then fixed.

- **12** (`a_wide_char_alone_on_an_agents_neutral_panel_is_drawn_as_a_panel`): the shared painter (22f52b1f) changed one cell on the default frame route. In an agent's chat a wide char alone on a neutral panel the agent painted kept the agent's light background, where the old loop drew the theme's. The old loop's neighbour was the next terminal column, which for a wide char is its own spacer with its background, and the painter skips spacers. A wide cell now counts as a run of two of its background. The parity test painted with `agent: false` against a frame drawn as an agent's; both sides now use `Session::drawn_as_agent`. The test also checks that a single narrow cell stays a swatch, and that a run cut by a narrower pane is a panel at its edge, which already held: a row's cells are all kept and only the padding stops at the pane.
- **1** (`pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart`, and an assertion in `a_terminal_offering_state_draws_the_file_and_types_into_it`): the terminal's loop shows a whole frame only once `frame_fits`, which wanted a frame sequence a state connection never gets, so the real binary with `CELLIX_STATE=on` left its first screen up for good. A window drawing from data now always fits.
- **2** (the same PTY test): after a reconnect, only a frame cleared "Reconnecting…", and the notice took every key. A snapshot that applies now clears it too. A new gap the test found: after a server restart the window starts afresh, its caret at the top, because document ids don't outlive a server. Keeping the place by path is still to do.
- **5** (`the_wheel_scrolls_a_state_window_itself`): a batched wheel went straight to the connection, so the server scrolled its own view and the window stayed put. It now goes to the window like every other input.
- **6** (`a_state_workspace_leaves_the_bar_its_own_row`): the window replaced the terminal's grid with one of its own size, a row short where the workspace bar has a row of its own, and the bar was drawn off its end. The window's grid is now fitted into the terminal's, as a frame is.
- **9** (`one_unreadable_snapshot_is_repaired_and_two_fall_back_to_frames`): the first snapshot with something unreadable sent the window back to frames before its repair could arrive. The replica now counts unreadable snapshots in a row: one is asked for again, and a second means frames. An unreadable change in a delta counts as the first.
- **11** (`copy_takes_text_across_chunks_and_waits_for_lines_not_held`): copy needed one held chunk to span the selection and otherwise put an empty string on the clipboard. Select-all over a last line not held copied nothing and asked for nothing. Copy now joins what's held. Where lines are missing it asks for them, leaves the clipboard alone, and copies once they come at the same revision. If the text changed first, it says so instead. Select-all ends at the last line's end even before that line is held.
- Unverified: Linux (the batch's check). Next: the 7 px terminal inset (#126), then wire 1.17.
## 2026-12-18 · A program goes to a state window as numbered lines (#115 step 4, wire 1.23)

- Wire 1.23 has all of the program object agreed in plan §8: `ProgramTab` in the shell, `Object::Program` and the changes `Program` (head), `Lines`, `Found`, `Pictures`, `Copy`, and the actions `Key`, `Paste`, `Mouse`, `Resize`, `Focus` and `Find`. Golden `wire-1.23.bin` covers each. This commit uses the shell's programs, the head and the lines; the rest come next.
- The server (`server/state_program.rs`) sends each program a window watches as its head and its screen's lines, plus the history lines it asks for, each by number. It keeps a hash per line sent and sends only lines whose content differs, checking every line the window holds. A program is numbered only while some window watches it. The replica (`replica/programs.rs`) keeps the screen and the watched lines and nothing else, so it holds exactly what the server compares. A new epoch drops all of it, and a line the head doesn't number refuses the batch. Sessions now have an object id, and count bells.
- Tests: `a_watched_program_comes_to_a_state_window_as_numbered_lines` checks the held screen equals the frame route's rows and head, and that two printed lines send 2 to 4 lines, not the 28-row screen. Resending every line makes it fail with 672. `a_programs_lines_are_held_by_number_and_go_with_their_epoch` covers the replica's rules. It first caught the replica keeping a line the server had stopped comparing, and a snapshot dropping what the watch kept. `a_window_from_before_programs_is_not_told_of_them` checks a 1.16 window. The shell cross-version test now carries a program tab.
- Unverified: nothing draws programs on the state route yet. Next: the program part of the window (`state/window/program.rs`: drawing, selection, viewport, input), with claude-surfaces placing the side pane. Then input actions on the server, history scrolling, Find, copy and pictures.

## 2026-12-18 · Fixes from batch 5's review (Codex's findings 10 and 11)

Each was shown by a test that failed first.

- **10** (`a_state_window_reconnected_to_a_frames_only_server_draws_its_frames`): a window carried its whole state client across a reconnect, so on a server that draws frames only (`CELLIX_STATE=off`, or a Cellix from before #115) it went on drawing the old replica and sent keys as actions no one took, which broke the rollback to frames. Only where it stood (`state::Kept`) goes across now. The new connection's state window is made when its own server starts the route, standing there (`state::Client::resuming`). The test hands the window a frames-only server over a socket pair: before the fix the old file stayed drawn; now the server's first frame is drawn and a typed key reaches it as input.
- **11** (`a_tab_with_no_file_has_no_path`, `a_restored_window_takes_only_unambiguous_paths_and_steps_on_from_a_gone_file`): a tab with no file, such as a test's output, was listed with its title as its path, so after a restart its place went to a file of that name. Such a tab now has an empty path, and the window stands only where a path names one tab: two tabs of one path leave the server's front shown. With the file in front gone, Ctrl+Tab and Ctrl+Shift+Tab did nothing; they now go to the first and the last tab. The word that a file is gone now goes when its path comes back, not at the next key. The status row names a pathless tab by its label. `Tab.path`'s meaning changed for pathless tabs; claude-surfaces was told.
- Unverified: Linux (the batch's check). Next: merge int-039 once batch 5 lands, then wire 1.17.

## 2026-12-18 · Keys typed just after a resize arrive at once (cellix-crossterm)

- After the Mac's restart, `pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart` still failed one run in eight at a load of 3, with batch 2's state fixes (below) in, with no "Waiting…" on the screen. A trace showed "small " never reached the window: on macOS crossterm's input source returned the resize's event and dropped the readiness of the input that came in the same kqueue batch. kqueue's readiness is edge-triggered, so the keys waited for the next key typed, while the loop went round 212,000 times on a stdin its own `poll()` saw readable. Every window lost keys this way, frame or state. `cellix-crossterm` is crossterm 0.29.0 with that fixed: every token of a batch is taken before an event is returned. It's a crate of the workspace, published with ours, so crates.io installs get the fix too (DESIGN.md, "We carry a fork of crossterm"). `pty_keys_typed_just_after_a_resize_all_arrive` types a letter after each of 30 resizes and failed at its first letter before the fix. A first fix read the tty until it would block, but crossterm's stdin is a blocking descriptor, so every key then waited for the next; the fix keeps upstream's reads. With it, the new test and the restart test passed 30 runs of 30 together. A draft upstream report with the patch is with the lead, to file if the person agrees.
- Seen and not fixed: the cell-size question asked once a resize settles (`cellix_term::cell_size`, on terminals that answer it) reads input until the answer comes, and keys typed in that moment are dropped with the answer.
- Unverified: Linux (the batch's check; Linux reads through `use-dev-tty`, which this doesn't touch); a real Mac terminal dragged and typed into by hand. Next: batch 2's findings, below, then batch 5's findings 10 and 11.

## 2026-12-18 · Fixes from batch 2's review (Codex's findings 9, 10, 11), and a flake in the restart test

Each finding was shown by a test that failed first, then fixed.

- **9** (`a_large_copy_comes_in_batches_within_the_budget`, `a_copy_lets_go_of_the_lines_it_asked_for_once_done`): a copy asked for its whole selection, and the server sent every line it was asked for in one batch. Past 64 MiB that's more than a frame may carry, and the client was dropped. Once copied, the window stayed watching all of it. A batch now carries at most 8 MiB of lines (`BATCH_TEXT_MOST`). The rest stays owed and goes in the batches after, as the client applies them, from snapshots as from deltas. A new watch keeps only what's owed inside its lines. A copy that's done, or given up because the text changed, lets go of its document's watch, so the panes ask again for what they show and the rest is evicted. The test copies a 3.6 MB file with a 512 KiB budget under test: its largest batch was 3.6 MB, and now every batch is within the budget, the clipboard has the whole file, and under 64 KiB is held after. The window test failed with no narrower watch ever sent.
- **10** (`typing_over_select_all_replaces_the_whole_document_with_lines_not_held`): Select All over a document whose last line isn't held left a selection that had no byte offset, so typing over it sent nothing. Select All now marks the selection as the whole document, bytes 0 to its end at the selected revision. A splice of the whole document leaves the replica holding what was put in, as everything there is. `an_empty_document_has_one_empty_line` expected an insert into an empty document to ask for its line again. That insert is now known whole, so the test asserts the line is held. The expectation is more exact, not weaker.
- **11** (`every_flush_of_the_parser_is_counted_and_a_split_clear_seen`): only the parser's `advance` was counted. A synchronized update flushed when its time ran out, or by a picture, scrolled lines that weren't counted (base 0 where an ended update gave 19). A cleared history was looked for only within one read. Every flush now goes through the same count. A clear or switch of screen is looked for across read boundaries, from the last six bytes of the read before. One in text an update still holds starts a new epoch when that text is flushed. The test's first case failed before the fix. The split and held cases follow from the code paths that changed, and weren't run against the old code on their own.
- **A flake the verify found** in the restart PTY test (c97193cd): about one run in three, "small " typed after the resize never landed. The client test `typing_after_a_resize_lands_at_the_caret` reproduces it in-process every time. Three bugs:
  - A chunk overlapping part of a held one replaced it whole, so lines in view went while the window believed them asked for, and it never asked again (`a_chunk_over_part_of_what_is_held_keeps_the_rest`). It now keeps the lines before and after it.
  - An edit where the caret's line wasn't held yet was dropped. Keys typed as the caret ran ahead of the lines, or just after a resize, were lost. Such input now waits, in order, until the line comes. The window always watches the caret's line, and asks for it again when input has to wait, even if it had asked for that line already (`typing_waits_for_the_carets_line`). Eviction keeps each watched range rather than the span from the first to the last, so a caret far from the view doesn't pin everything between.
  - A window made shorter left the caret below the screen (`a_shorter_window_keeps_the_caret_in_view`).
  
  The server also merges what's owed, since lines asked for twice were sent twice. The PTY test then passed five runs in a row alone, and failed in two verifies. Asking again on every wait had its own loop: asking again bumps the watch's generation, and the replica drops an older watch's answers, so under load each answer was overtaken by the next question and the typing waited for good. The replica now keeps what the newest watch is still owed, and the window asks again only for a caret's line that's neither held nor on its way (`typing_waiting_for_a_line_on_its_way_doesnt_ask_again`). While input waits, the status row says "Waiting for the file's lines…", so a stuck wait shows on the screen.

  The one run in eight that still failed after the Mac's restart was crossterm's: see the entry above.
- Unverified: Linux (the batch's check). Next: batch 5's findings 10 and 11, then wire 1.17.

## 2026-12-18 · A state window keeps its place across a server restart (#115)

- A restart has to feel like nothing happened. The terminal client made itself afresh on a new connection, its state window with it, so after `cellix server restart` the window came back at the top of the file in the server's front tab. It now carries the state window across the reconnect, and when the server starts the state route again the window keeps where it stood by path (`state::Kept`): each pane's file in front, and its scroll, caret and selection in each file. On the new server's first list of tabs it finds those paths' new ids, asks for lines where it stood rather than from the top, and stands there; the server's own front tab doesn't move it. Within one server's life the paths lead to the same ids. Unsaved edits are as the server kept them. A file no tab has now was renamed or deleted, and its pane says so, with the status row, until the path comes back or another tab is picked. A window that fell back to frames stays on them across a reconnect.
- Tests: `a_window_keeps_its_place_by_path_when_the_server_restarts` drives `state::Client` through two restarts with new ids in another order and a different front tab. The window comes back on a.txt at the same first line, `Ln 46, Col 4`, with the same selection, then says a.txt was renamed or deleted when it's gone. `pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart` now scrolls to row 41 of an 80-line file, types, resizes, and restarts the real server. The first shown line comes back the same, and typed text lands at the caret ("kept small again row 41"). Without the change it came back at row 1, `Ln 1, Col 1`.
- Unverified: Linux (the batch's check). A rename during a real restart isn't driven through the PTY: whether the old server closes the tab first races its file watcher. Desktop doesn't offer state yet. Next: batch 2's findings 9, 10 and 11, then wire 1.17.
## 2026-12-18 · Codex's review of batch 2: findings 13 and 15

- 13: Desktop's agents list drew its rows down to the bar at the foot but took presses there too, so a press under the list opened the first row it hadn't drawn, and it swallowed the wheel, so helpers past its foot couldn't be reached. It scrolls three rows a notch, as the terminal's list does, and a press counts only on a row it drew. Test (red first: a press on the foot opened h10): `desktop_scrolls_its_agents_list_and_takes_presses_only_on_its_rows`.
- 15: when a pace reminder was due, a failed tool call's hook answered as PostToolUse, though Claude Code runs it for PostToolUseFailure. It answers under the event it was run for. `an_agent_holding_harness_work_hears_its_pace` now runs a failed call too (red first).

## 2026-12-18 · A fresh read recommended for risky changes, and the eval's harder tasks (#123 follow-up)

- The lead's words recommend, and don't require, that a large or risky change (a protocol or file format others read, data or money that can be lost, many files at once) be read by someone who didn't write it before it's called done: the reviewer where there is one, or a subagent of the lead's own. On a small change it costs more than it finds, so it's the lead's call. Asked by claude-1 after an independent review of batch 1 found 13 bugs its authors and tests missed; it costs nothing where the lead judges a change small.
- Two harder eval tasks, each with a bug seeded where the visible tests don't look, checked first against a correct implementation (passes) and one that keeps the bug (fails): `ledger` (a bank CSV import; `dates.from_bank` reads 03/04/2026 as 4 March) and `notes` (two-way sync; `Store.merge` lets a late or repeated change from a server that delivers in any order replace a newer one). The stand-in learned `todo show` and `describe N` reading, as #125 made them. Opus runs keep to `results/opus`, and count against the same budget.
- Sonnet, 3 runs each, every run passed its hidden checks, the seeded bugs included: ledger before $0.48, 0.20, 0.45 (2 sessions each) and after $0.14, 0.12, 0.12 (1 session); notes before $0.22, 0.68, 0.36 and after $0.16, 0.14, 0.14. On both tasks the "after" leads found the bug themselves, with no subagent (one wrote that it didn't ask the reviewer). Completion overlaps, so the tasks don't show what a fresh read adds; as claude-1 asked, the tasks weren't tuned until they did. Cost doesn't overlap on either.
- Opus on export, 2 runs each, all passed: before $0.85, 0.70 (2 sessions each), after $0.40 (1 session) and $0.84 (2: the lead sent the change to the reviewer, "since this adds an output format other people will open", as the new words recommend). The spreads overlap; no claim.
- Spent in all $9.35 of the $40. Unverified: a task where a fresh read is what catches the bug; Codex's runs.

## 2026-12-18 · The bottom bar's hovered items are one fitted chip (to-do 121, 0.39.0)

- In Desktop the hovered branch showed a box wider than its name, running to the window's foot, over a second, fitted chip. Desktop lights a control under its pointer over the control's region, and every bottom-bar item's region was its cells: a column per letter, the row's full height. Each item (branch, problems, zoom, workspaces, Compass, bell, Settings, Quit) now draws its chip as measured, fills it only when lit, and tags its region with that chip. In Desktop the server doesn't fill a hovered chip, since Desktop's tint does; terminals keep the server's fill. The branch's mark is the bar icons' size, the chip keeps as much air after the name as before the mark, and what follows starts two columns after the chip, measured rather than by the name's letters.
- `the_bottom_bars_hovered_branch_is_one_chip_fitted_to_its_name` rasterizes the bar as Desktop and a pixel terminal lay it out: one chip, which is the region; even air round the mark and the name; clear of the row's edges; the hints on the name's baseline. It failed on the old code with an empty chip list against a cell-wide region. Desktop scenes `bar-hover-light` and `-dark` rest Desktop's own pointer on the branch and take their picture after it has rested (eframe's own capture came before the grid was laid out). An 8 px clamp on the chip's height was tried and dropped: it squeezed the bell's count in the terminal tour, and the region fix alone leaves 18 px over the window's foot.
- Air clean on the scenes and on 13 tour scenes of the bar; ui-expert measured the chips and baselines. The Quit glyph's 5 px inside its chip predates this and goes to #126. Next is the Explorer's header (to-do 122).

## 2026-12-18 · Every answer to the workspace's question goes one way, and stale commands and Gones can't reach the wrong work (#115 step 4, #130, batch 2 review)

- From Codex's read of batch 2 (`codex-open/.handover/batch2-review.md`, items 4, 5, 7 and 8), each red first:
  - Every answer goes through `App::answer` (`app/answers.rs`): a frame window's key or click as much as a state window's. It runs under the view that asked, with the file the question was about in front of it for that moment, then puts the pane back. Before, a key called `choose` directly, so Don't Save in a window showing b.txt closed b.txt, and a question raised by a state window's command on a file behind another couldn't be answered about it. This is #130's fix, on both routes; `don_t_save_in_another_window_closes_the_file_asked_about` has two frame windows.
  - A question records every unsaved file at its revision; Quit's Don't Save asks again (under a new id) where that set changed, and Close's Don't Save or Reload where the file did.
  - A document command is refused past the revision it was sent at: a queued undo undid another writer's edit.
  - A folder's id names one life of it: gone from the disk or its parent's names, its id (and those under it) is retired, and the path made again is a new folder. A late Gone closed a folder the window had opened again.
- Tests: six new (five in `server/state_tree_tests.rs`, one in `app/views_tests.rs`); the whole cellix library suite passes. Next: the window's `Look`, then the tab row.

## #106 Opening happens on your computer (claude-ports, wire 1.18)

- Reveal in Finder, Open with Default App and Open in Browser (pages: html, htm, xhtml, svg) in the Explorer and editor-tab menus run on the window's own computer. A remote file is copied down first (cache under Cellix Desktop's data dir `opened`, cleaned after 24 h); scripts, apps and executables are revealed, not opened. Download... (remote only) brings a file or folder to ~/Downloads without overwriting, then reveals it.
- Dropping a file larger than 20 MB from Finder streams it to the server (progress banner with Cancel, 512 MiB most, folders refused); smaller drops keep the old paste path. It lands in the Explorer's chosen folder, else the workspace root, private until Commit, never over an existing name.
- Wire 1.18: `cellix_wire::files` Request/Reply (`ClientMsg::Files`, `ServerMsg::Files`); golden `wire-1.19.bin` re-blessed. Server reads downloads relative to a held directory handle with no symlinks (new dependency: rustix, fs). Terminal windows never see any of this.
- Proven: server and App tests, Desktop unit tests for the pull and upload machines, and a live test over SSH to Linux in Docker (file down with matching sha256, folder with an empty file, chunked upload, duplicate refused).
- Desktop over real SSH to Linux in Docker (2026-12-18): `over_ssh_desktop_opens_downloads_and_uploads_files` (ignored, needs `CELLIX_PORTS_SSH`; run with `--features cli-smoke -- --ignored`) drives Desktop's own terminal and view against the Linux CLI: Open with Default App copies a file with spaces and accents down and asks the app for the copy; a 40 MB file and a folder (empty file included) download whole; a link out of the workspace brings nothing; a 30 MB upload with accents is seen part way, lands byte for byte; a second upload cancelled part way leaves nothing. HOME is a temporary folder and `open` a stand-in, so nothing touches the real Downloads or starts an app.
- The upload banner has a progress bar (accent fill, tinted track visible in light and dark) under its percent; refusals state the limit. ui-expert's other notes (Ports header and empty state, button weight, byte counts) are left for the lead to decide.
- Unverified: Windows and Linux Desktop opening by hand; the labels say Finder on every system; no linux-check by me. In Desktop's cell text the Explorer menu cuts "Open with Default App" to "…Ap" (the painted word is whole).
- ui-expert's notes done (2026-12-19): the Ports tab has a bold `PORTS · n` heading (`HEADER_ROWS`, one row; `ports_last` allows for it), an empty state that names the next step ("No ports yet. / Start a dev server in a terminal and it appears here, / with a button to open it in a browser."; no machine name, the list is per workspace), and a fixed 5-cell port column so the arrow and address line up. The upload banner reads "Uploading name · 12.4 of 30.0 MiB · 41%" (`files::of`, with a unit test; GiB from 1 GiB). Buttons already used the quiet button with a lighter fill on hover, and say Open/Stop when narrow; left as they are.
- Test changes, said here as the rules ask: `a_narrow_pane_shortens_the_buttons...` now sets the dock to 46 columns, not 44, since the fixed column costs a four-digit port one cell; same behaviour, shifted threshold. The Desktop `ports-*` scenes wait for the `PORTS · 2` heading, not `localhost:51080`, which Desktop's cell text elides. Air baseline: the "g" in "Stop forwarding" is still 3 px over its chip, one row lower under the heading (entries re-accepted).
- Explorer menu "Open with Default App" cut to "…Ap" is only in Desktop's cell-text fallback; the painted text is whole (the live test reads it from `grid.paint`). Not changed: menus measure proportionally, and widening each to the character count would move every menu and scene baseline. Asked the lead.
## 2026-12-18 · The Explorer's heading fits its sidebar (to-do 122, 0.39.0)

- With a long folder's name, the heading's branch showed only "m", with no "…", and its chip, the whole name's width, ran past the sidebar into the editor: the heading was laid out by the cells. It's measured as drawn now (`explorer::header_layout`) and stays a column inside the sidebar. The name gives way first, to eight letters; the branch then, cut in its middle at a "/" or "-" so its end stays; the name to four letters only where the branch would keep fewer than six. A cut branch's chip runs to the heading's end.
- From the ui-expert's and claude-1's review: the picker is the bottom bar's branch button with a chevron (mark, name, no fill at rest, where the lavender fill read as a chosen row; lit under the pointer, its region its chip, the bar's chip height). The heading is raised into the row over it, and its controls' regions are raised with it now (`Grid::lift_regions`), or Desktop lit the picker a third of a row under its words. The branch is raised a device pixel onto the name's baseline. On cells the picker stands two columns after the name with "▾".
- `the_explorer_header_fits_its_sidebar_with_a_long_folder_and_branch` checks 20 to 70 columns, painted and on cells: everything inside the sidebar, the chip fitting the words drawn, the region on its words, one baseline by the rasterized ink. It failed on the old code (the name ran past the sidebar), and its baseline check fails with the lift taken out. Desktop scenes tree-header-tiny, -narrow, -wide (light) and tree-header-hover (light, dark) are air-clean; ui-expert measured them. Next is #127's design options.
## 2026-12-18 · Codex's review of batch 3: findings 9 and 11

- 9: Desktop's agents list still took every press and wheel in its columns, the bar at the foot included, so the branch drawn there under the list never opened Switch Branch. It takes only what lands on the rows it draws now. `desktop_scrolls_its_agents_list_and_takes_presses_only_on_its_rows` presses the branch too (red first: no Switch Branch).
- 11: `harness/eval/run.py --rescore` looked for every record's run under Sonnet's name, so an Opus record was scored on Sonnet's project of the same task and repeat, or failed without one. Making a run and rescoring it now build its folder in one place, from the record's model, condition, task and repeat. `harness/eval/test_run.py` (run by `the_eval_rescores_each_run_from_its_own_folder`) rescores a passing Opus run beside a failing Sonnet one (red first: Opus was scored on Sonnet's). No eval was rerun.

## 2026-12-18 · The session host Desktop's tests left running, and naming the next one

- Three times (batch, 01:54; codex-server, 07:04; batch 5's verify) a `cellix session-host` holding a shell in a removed test folder was left after Desktop's step, with every test passing, and failed the verify. The cause: a Local workspace over the wire (`Profile::legacy`) was started in tests with no cache of its own, unlike the terminal's children, which keep theirs in the project (`terminal.rs`). Its server and the hosts it started were in the run's shared cache (`/tmp/cxc.*`), which outlives each test's folder, and a host ends only when its socket's folder goes: one a test left ran on until the guard ended it.
- Test-only: a Local workspace a Desktop test opens keeps its sessions in a cache of the test's own (`recovery::test_cache`), a folder beside the project removed when the test's thread ends, so a host a test leaves ends with the test. Only where the test hasn't chosen one: the run's cache is the one harness/x gives, the same folder as TMPDIR, and the finder test, which sets its own, keeps it. Users keep their real cache.
- Test-only too: the next one names itself. Desktop's tests set `CELLIX_TEST_NAME` to the running test's name on what they start, over the wire and in a terminal; a host keeps it beside its socket (`<socket>.test`, cleared and set aside with the rest), and `harness/reap.py`'s line ends "started by test NAME". Nothing else a host does changes with it.
- Tried and dropped: the cache inside the project, as the terminal's children have (a `.cache` row came first in a project whose rows a test presses, and the finder test lost the cache it sets), and a host ending on its folder going when the name is set (product behaviour under a test's variable; claude-1 preferred the cache).
- Tests, each red first: `a_test_workspace_keeps_a_cache_of_its_own_and_its_host_ends_with_the_test` (Desktop, cli-smoke: a Local workspace on a thread of its own starts a shell; its host is in that thread's cache, named for it, and the cache goes with the thread; red: no host in the test's cache, and before the marking, no host named), `a_host_keeps_the_name_of_the_test_that_started_it` (hold.rs) and `test_a_host_left_running_names_the_test_that_started_it` (test_guard_reap.py).
- Also: `harness/guard.sh` takes a queue ticket's start in UTC or local time, as batch 5 does (claude-1's fix: a batch 3 guard writes local time, and this branch's dropped its live tickets).
- Unverified: which test left the hosts; the reaper will name one if it's left again. Three loops of Desktop's cli-smoke suite under load, with an earlier form of the fix, left none.

## 2026-12-18 · Codex's review of the host-leak fix (b0e8a9c5), items 1-5

- 1: the Desktop test called `libc`, which Desktop has only on macOS, so Linux's build broke. It asks `ps` now: for the host, by the socket path its command names, and for the shell, by its pid.
- 2: the test lived in `start_tests`, built only with cli-smoke, so Linux CI's log never named it. A wrapper in `terminal.rs`, built on every Unix and ignored without cli-smoke, runs its body, as the picture-paste test does.
- 3: both tests could pass on a host that never served, or that ran on after its shell ended, and could SIGKILL a reused pid. Each now waits until the host answers on its socket, then watches the host and its program end separately: hold.rs by the host's own child handle (its exit status must be success), Desktop by `ps` on the socket's path. Neither kills by a bare pid.
- 4: the Desktop test gave its workspace 5 s. It now starts the server with the 7 s delay `a_slow_server_start_…` uses, keeping its own cache, and waits as Desktop does: live, or failing at once on couldn't-connect, up to a minute.
- 5: a test's name inside its cache went with the cache, and a name that wasn't UTF-8 crashed the reaper before it signalled anything, with the guard taking its empty answer for nothing left running. The test's cache now has its name beside it (`<folder>.test` in the run's cache), the reaper looks beside the socket and then beside each folder above it, reads the name as bytes, and a failure to describe one host no longer stops the sweep. The guard logs a failed reaper ("reaper failed … unknown") and fails the job instead of counting zero. `test_a_host_whose_test_cache_went_is_still_named` and `test_a_name_that_isnt_text_stops_nothing` (test_guard_reap.py) were red first: no name, and the old reaper crashed and ended neither host.
- Seen and left: after a test ends, the workspace server and the shell's startup (mise) write into the removed cache again as they exit, recreating empty folders there. Nothing runs on; harness/x removes them with the run's cache.
- Not done: item 6 (guard tickets across time zones and old guards), which wasn't asked for here.
- Unverified: Linux. The test builds without libc and its wrapper is plain Unix, but no Linux build ran here.

## 2026-12-18 · Codex's review of d9a7afea: four more before the host-leak fix lands

- 1: the reaper looked for a test's name in a `.test` beside every folder up to `/` and read the first it found whole, so a decoy higher up named the wrong test and a pipe there would hold the guard forever before it ended anything. It looks in two places now: beside the socket, and beside the Desktop test's own cache that the socket's path names (`<cache>/cellix/sessions/<project>/<socket>`, `<cache>` a `.cache…` folder). It opens regular files only, without blocking or following a link, reads 512 bytes at most and takes the first line; every field the reaper prints is one line with no tab. Tests (red first): the deleted-cache case gains a host whose cache left no name, a decoy beside the run folder and a second line in the name; `test_a_name_that_isnt_a_file_stops_nothing` puts a pipe where the name would be beside a second leftover (the old reaper hung there and ended neither).
- 2: the Desktop test said the cache had gone right after the test's thread ended, while the server, which writes its state as it ends, can make the folder anew. It writes a file in the cache and checks that file, and the socket, are gone; the test makes the folder again itself before looking, as a late writer would (red first: "outlived its test").
- 3: a `ps` that failed read as nothing running, in the Desktop test's checks and in the reaper's first listing. Both check `ps`'s status now: the Desktop checks panic "inconclusive" (`a_process_listing_that_failed_is_inconclusive`, red first), and the reaper exits 3, which the guard logs as "reaper failed" and reports in words of its own, no longer as one program ended (`test_a_listing_that_failed_is_not_taken_for_nothing_left`, with a `ps` stand-in that answers the guard but not the reaper; red first: the job passed).
- 4: the hold test waited with `left_running`, which clears away a socket that doesn't answer yet; it only connects now, as the Desktop test does. No red test: the failure needs a connect refused in the moment before the host listens.
- Unverified: Linux, as before.

## 2026-12-19 · A Desktop test's cache goes though what it started still writes in it

- A verify failed the host-leak test with its cache's sentinel still there after the test. The cache was a `TempDir`, removed once when the test's thread ended, and what the test started (the server writing its state, mise in the shell) may still be writing in it then: one removal stops at the first folder written to meanwhile and leaves what's after it, and `TempDir` drops that error. The cache is now removed until it's gone, for up to 5 s. `a_test_cache_goes_though_what_the_test_started_still_writes_in_it` writes into a folder in a cache while it's dropped (red first, 3 of 3: the folder outlived the test; green 5 of 5). DESIGN also says now that the reaper reads only two `.test` files, as cb16df97 made it.
- Unverified: Linux. The verifies of this branch also failed twice on `pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart`, the crossterm resize bug batch 6 fixes. Next: merge int-039 once batch 6 is on it, then Codex's batch 6 finding 15.
## 2026-12-18 · Save on leaving writes a notebook as a notebook (Codex's batch 3 review, 2)

- Close Tab's and Quit's Save wrote each unsaved file with `Buffer::save`, which for a notebook is the editable page it's shown as: the .ipynb was overwritten with Markdown and its outputs were lost. That path is in 0.38 and is now shared by every answer. It now writes through `Editor::save`, as Save does, so a notebook goes out as its JSON with its outputs and counts. It also tidies by the project's `.editorconfig`, as Save does.
- Test: `saving_a_notebook_on_close_or_quit_keeps_its_json_and_its_outputs` edits a notebook's cell, then takes Close Tab → Save and Quit → Save, and parses what was written (red: Close Tab wrote the page).
- Not changed: an IDE `saveDocument` from Claude Code still calls `Buffer::save` and has the same fault for a notebook. Next: 3.4, Stop by the session rather than its place.
## 2026-12-18 · Fixes from batch 5's review (Codex's findings 10 and 11)

Each was shown by a test that failed first.

- **10** (`a_state_window_reconnected_to_a_frames_only_server_draws_its_frames`): a window carried its whole state client across a reconnect, so on a server that draws frames only (`CELLIX_STATE=off`, or a Cellix from before #115) it went on drawing the old replica and sent keys as actions no one took, which broke the rollback to frames. Only where it stood (`state::Kept`) goes across now. The new connection's state window is made when its own server starts the route, standing there (`state::Client::resuming`). The test hands the window a frames-only server over a socket pair: before the fix the old file stayed drawn; now the server's first frame is drawn and a typed key reaches it as input.
- **11** (`a_tab_with_no_file_has_no_path`, `a_restored_window_takes_only_unambiguous_paths_and_steps_on_from_a_gone_file`): a tab with no file, such as a test's output, was listed with its title as its path, so after a restart its place went to a file of that name. Such a tab now has an empty path, and the window stands only where a path names one tab: two tabs of one path leave the server's front shown. With the file in front gone, Ctrl+Tab and Ctrl+Shift+Tab did nothing; they now go to the first and the last tab. The word that a file is gone now goes when its path comes back, not at the next key. The status row names a pathless tab by its label. `Tab.path`'s meaning changed for pathless tabs; claude-surfaces was told.
- Unverified: Linux (the batch's check). Next: merge int-039 once batch 5 lands, then wire 1.17.

## 2026-12-18 · Keys typed just after a resize arrive at once (cellix-crossterm)

- After the Mac's restart, `pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart` still failed one run in eight at a load of 3, with batch 2's state fixes (below) in, with no "Waiting…" on the screen. A trace showed "small " never reached the window: on macOS crossterm's input source returned the resize's event and dropped the readiness of the input that came in the same kqueue batch. kqueue's readiness is edge-triggered, so the keys waited for the next key typed, while the loop went round 212,000 times on a stdin its own `poll()` saw readable. Every window lost keys this way, frame or state. `cellix-crossterm` is crossterm 0.29.0 with that fixed: every token of a batch is taken before an event is returned. It's a crate of the workspace, published with ours, so crates.io installs get the fix too (DESIGN.md, "We carry a fork of crossterm"). `pty_keys_typed_just_after_a_resize_all_arrive` types a letter after each of 30 resizes and failed at its first letter before the fix. A first fix read the tty until it would block, but crossterm's stdin is a blocking descriptor, so every key then waited for the next; the fix keeps upstream's reads. With it, the new test and the restart test passed 30 runs of 30 together. A draft upstream report with the patch is with the lead, to file if the person agrees.
- Seen and not fixed: the cell-size question asked once a resize settles (`cellix_term::cell_size`, on terminals that answer it) reads input until the answer comes, and keys typed in that moment are dropped with the answer.
- Unverified: Linux (the batch's check; Linux reads through `use-dev-tty`, which this doesn't touch); a real Mac terminal dragged and typed into by hand. Next: batch 2's findings, below, then batch 5's findings 10 and 11.

## 2026-12-18 · Fixes from batch 2's review (Codex's findings 9, 10, 11), and a flake in the restart test

Each finding was shown by a test that failed first, then fixed.

- **9** (`a_large_copy_comes_in_batches_within_the_budget`, `a_copy_lets_go_of_the_lines_it_asked_for_once_done`): a copy asked for its whole selection, and the server sent every line it was asked for in one batch. Past 64 MiB that's more than a frame may carry, and the client was dropped. Once copied, the window stayed watching all of it. A batch now carries at most 8 MiB of lines (`BATCH_TEXT_MOST`). The rest stays owed and goes in the batches after, as the client applies them, from snapshots as from deltas. A new watch keeps only what's owed inside its lines. A copy that's done, or given up because the text changed, lets go of its document's watch, so the panes ask again for what they show and the rest is evicted. The test copies a 3.6 MB file with a 512 KiB budget under test: its largest batch was 3.6 MB, and now every batch is within the budget, the clipboard has the whole file, and under 64 KiB is held after. The window test failed with no narrower watch ever sent.
- **10** (`typing_over_select_all_replaces_the_whole_document_with_lines_not_held`): Select All over a document whose last line isn't held left a selection that had no byte offset, so typing over it sent nothing. Select All now marks the selection as the whole document, bytes 0 to its end at the selected revision. A splice of the whole document leaves the replica holding what was put in, as everything there is. `an_empty_document_has_one_empty_line` expected an insert into an empty document to ask for its line again. That insert is now known whole, so the test asserts the line is held. The expectation is more exact, not weaker.
- **11** (`every_flush_of_the_parser_is_counted_and_a_split_clear_seen`): only the parser's `advance` was counted. A synchronized update flushed when its time ran out, or by a picture, scrolled lines that weren't counted (base 0 where an ended update gave 19). A cleared history was looked for only within one read. Every flush now goes through the same count. A clear or switch of screen is looked for across read boundaries, from the last six bytes of the read before. One in text an update still holds starts a new epoch when that text is flushed. The test's first case failed before the fix. The split and held cases follow from the code paths that changed, and weren't run against the old code on their own.
- **A flake the verify found** in the restart PTY test (c97193cd): about one run in three, "small " typed after the resize never landed. The client test `typing_after_a_resize_lands_at_the_caret` reproduces it in-process every time. Three bugs:
  - A chunk overlapping part of a held one replaced it whole, so lines in view went while the window believed them asked for, and it never asked again (`a_chunk_over_part_of_what_is_held_keeps_the_rest`). It now keeps the lines before and after it.
  - An edit where the caret's line wasn't held yet was dropped. Keys typed as the caret ran ahead of the lines, or just after a resize, were lost. Such input now waits, in order, until the line comes. The window always watches the caret's line, and asks for it again when input has to wait, even if it had asked for that line already (`typing_waits_for_the_carets_line`). Eviction keeps each watched range rather than the span from the first to the last, so a caret far from the view doesn't pin everything between.
  - A window made shorter left the caret below the screen (`a_shorter_window_keeps_the_caret_in_view`).
  
  The server also merges what's owed, since lines asked for twice were sent twice. The PTY test then passed five runs in a row alone, and failed in two verifies. Asking again on every wait had its own loop: asking again bumps the watch's generation, and the replica drops an older watch's answers, so under load each answer was overtaken by the next question and the typing waited for good. The replica now keeps what the newest watch is still owed, and the window asks again only for a caret's line that's neither held nor on its way (`typing_waiting_for_a_line_on_its_way_doesnt_ask_again`). While input waits, the status row says "Waiting for the file's lines…", so a stuck wait shows on the screen.

  The one run in eight that still failed after the Mac's restart was crossterm's: see the entry above.
- Unverified: Linux (the batch's check). Next: batch 5's findings 10 and 11, then wire 1.17.

## 2026-12-18 · A state window keeps its place across a server restart (#115)

- A restart has to feel like nothing happened. The terminal client made itself afresh on a new connection, its state window with it, so after `cellix server restart` the window came back at the top of the file in the server's front tab. It now carries the state window across the reconnect, and when the server starts the state route again the window keeps where it stood by path (`state::Kept`): each pane's file in front, and its scroll, caret and selection in each file. On the new server's first list of tabs it finds those paths' new ids, asks for lines where it stood rather than from the top, and stands there; the server's own front tab doesn't move it. Within one server's life the paths lead to the same ids. Unsaved edits are as the server kept them. A file no tab has now was renamed or deleted, and its pane says so, with the status row, until the path comes back or another tab is picked. A window that fell back to frames stays on them across a reconnect.
- Tests: `a_window_keeps_its_place_by_path_when_the_server_restarts` drives `state::Client` through two restarts with new ids in another order and a different front tab. The window comes back on a.txt at the same first line, `Ln 46, Col 4`, with the same selection, then says a.txt was renamed or deleted when it's gone. `pty_a_state_window_shows_types_resizes_and_comes_back_after_a_restart` now scrolls to row 41 of an 80-line file, types, resizes, and restarts the real server. The first shown line comes back the same, and typed text lands at the caret ("kept small again row 41"). Without the change it came back at row 1, `Ln 1, Col 1`.
- Unverified: Linux (the batch's check). A rename during a real restart isn't driven through the PTY: whether the old server closes the tab first races its file watcher. Desktop doesn't offer state yet. Next: batch 2's findings 9, 10 and 11, then wire 1.17.

## 2026-12-18 · A program in the side pane keeps 16 px from the sheet's line (#126)

- With pictures, the side pane's sheet starts half way across its first column, the frame's, and a terminal or agent beside the file started in the next column, so its text stood half a column less the line from the sheet's edge: 7 px in the tour (ui-expert, #126). The pane beside the file now starts its program as many columns in as keep `PROGRAM_AIR` (16 px) from that line, as the agents layout keeps from its border: two columns at the tour's size, so the text stands about 30 px in. The program is a column narrower for it; `fit_dock` sizes split groups by the same inset. A pane under the file, a split group beside a divider, the agents layout and the cell tier are unchanged.
- The review found the asking line's wash, which starts where the program does, now began 27 px in and still ran flush to the right line. Beside the file it now runs from the sheet's line, its dot and words where they were (`a_waiting_agent_says_so_in_its_tab_and_its_pane` measures it with pictures). The air is 27 px at the left and 18 at the right; the reviewer suggested centring the program with a sub-cell offset (22/22), which a terminal grid can't do in whole cells, so it's left as a later choice. The air check's one new finding, in 108-terminal-find, is a found word's own highlight at the start of a row, there because the narrower program now wraps the word whole; accepted.
- Tests: `a_program_in_the_side_pane_keeps_its_air_from_the_sheets_line` measured 6.5 px before and checks both sides of the window, the size the program is given, and the cell tier. Tour of the fourteen terminal and agent scenes before and after (`target/tour-inset-before`, `-after`), including the narrowest, `m1-agent-tabs-narrow`, reviewed by ui-expert.
- Unverified: Linux (the batch's check). Next: a window keeps its place across a server restart, then batch 2's findings 9, 10 and 11.
## 2026-12-17 · Folders, questions and commands go to a state window as data (#115 step 4, wire 1.16)

- Wire 1.16, agreed with claude-1 and claude-state. The `Shell` also carries each tab's remote and incomplete marks, the folder's name and the branch. A window watches a folder's id (`TREE` for the root) and is sent its entries as a `Folder`, then what changes as `Entries` from a journal of 16 steps, past which the whole folder goes again. The workspace's question (`Confirm`) is a `Question` object every window gets, answered by an `Act` on its id and `Gone` from all once answered. A command goes as its stable id (`cellix_components::commands::IDS`, 180 of them, one per palette command, tested unique), run only where the palette could run it, refused with the reason otherwise. `Discard` closes a document without saving. A peer before 1.16 gets none of these kinds; golden `wire-1.16.bin` and a test reading a Shell across 1.13 and 1.16 both ways.
- The server (`server/state_tree.rs`) lists a folder on its first watch, as the frame route's expand does, and after that every 2 s on a thread, taking the result in on the loop: for 5,000 files the read takes 44 ms on its thread, starting it 0.02 ms of the loop's time and taking it in 3.9 ms. It keeps no listing no window watches. The replica checks a folder's order and names and applies a folder batch whole or not at all, as it does documents. The links' shared state (origins, folders, the question) is one `state::Shared` on `Core`.
- Trace on a git repository of 5,000 files: opening it costs 205,198 B plain, 13,257 B remote; every file's letter changing 210,109 B / 13,254 B; one new file 291 B / 175 B. Grid draws stay 0.
- Unverified: no window draws the tree, the question or a command yet (the tree is the next surface, the dialogs later). A question the frame route raised for its own window (Close's Save / Don't Save) answered from a state window runs as that state window's answer. Next: the window's `Look` (theme and measure), then the tab row through a shared component on both routes.
## 2026-12-17 · Heavy guard runs wait their turn in a queue

- With seven agents sharing the guard and heavy runs (verify, linux-check, tour, scenes) asking for one slot with `CELLIX_GUARD_SLOTS=1`, a scenes run waited over an hour: waiters retried every 2 s, and a job beside another moved into the first slot the moment it freed, so heavy runs lost to every targeted job. A heavy run now takes a ticket named by its arrival, and only the oldest live ticket may take the first slot; while one waits, other jobs take only a slot past the first and don't move up. A dead guard's ticket is dropped. `harness/test_guard_queue.py` (in `check`) failed on the old guard (a heavy run started after two later jobs, and four heavy runs started in reverse) and passes now.
- From 20:19 to 21:45 nothing ran at all. The disk had 19 GB free, the guard admits nothing under 20, and the reason showed only in each waiting job's own output, so agents read it as starvation. A waiting job now writes its reason to `guard.log` once per kind of reason, where `harness/x status` shows it. The new test fails on the old guard and passes now. Clearing Codex's finished scratch builds and the 0.38 release trees took the disk to 38 GB.
- Unverified: guards in worktrees that haven't merged this still race the queue; they follow it once they merge.
## 2026-12-18 · Codex's review of batch 4: finding 5

- `harness/eval/run.py --rescore` built a run's folder from its record's fields as they stood, and scoring removes a `check` folder in it: a condition of `..` or an absolute path put that outside the scratch folder. A run's folder is now built only from a condition and task the eval runs, a repeat from 1 and the model running, and only as a folder right in scratch once links are resolved; a record that names anything else is skipped and said so, before anything is removed. The same check stands where a run is made. `harness/eval/test_run.py` rescores ten such records beside a good one and a run folder linked out of scratch (red first: all ten reached scoring); the 34 records in `results/` pass it. No eval was rerun.

## 2026-12-18 · Scenes capture on every Unix, the Explorer picker's hits, #127's design boards (0.39.0)

- Codex's batch 3 review, item 10: the scenes that wait for Desktop's own pointer to rest (bar-hover, tree-header-hover) take their picture with `visual::capture`, which the browser scenes' capture now calls too, on every Unix and not only macOS; on Linux a scene that took its picture lets its tabs go and closes, as macOS's does. The tree-header-hover scenes wait for the picker's "Switch Branch" region, which #122 tags. The whole default list of 80 scenes ran through, air clean.
- Codex's batch 4 review, items 4.6 and 4.7 on #122: a press on the Explorer's heading opens Switch Branch only on the picker as it's drawn (`Header::on_branch`); one beside it on the name, or on a heading too narrow to show it, did too. The heading test's "20 columns" was clamped to the sidebar's least, 26: it's a compact window's drawer now, and every case asserts the heading is as wide as asked and that a press on the name opens nothing and one on the picker opens the list.
- #127's options as Desktop scenes for the person to pick from: `notice-{a,b,c}-{light,dark}` draw a board (`desktop/src/design127.rs`) of the inbox with one of each kind, the banner with the macOS title's wording, and agents' tabs. A is a tinted mark and the kind's word, B an edge in the kind's colour, C a verb in a pill and a shape per kind. In dark, approval's salmon is near failed's red. Nothing of #127 is built until the pick.

## 2026-12-18 · Cellix ends no session by itself (#116, batch 5 and orphans reviews)

- Four rounds of review found each sign that a shell was idle wrong somewhere, and each fix of the listing and stopping that followed grew the change (Codex's orphans review held 4cee62ee with 13 findings). So, for 0.39 (claude-2), the smallest safe step: nothing ends a session automatically, and listing and stopping stay as they were. The design for what a gone folder leaves (Codex's orphans findings 3 to 6, 8, 9 and 12) is a later item. 804633bc and 4cee62ee don't land.
- Server: once its folder is gone it ends nothing (b9f61afd's `end_idle_sessions`, which ended idle agents and shells at their prompt, is gone). It exits only once it holds no session at all (`App::sessions_running`: any whose program runs, a browser's too), and only if the folder, looked at again then, is still gone; a folder back clears "gone", which no longer latches. It says what it stays for in its windows and `server.log`.
- Host (orphans findings 1, 2): it no longer exits when its socket's path looks gone (`Path::exists` is false on any error too). `finish` takes away the socket and the files beside it only while the path is still the socket it bound (its device and inode), so a host bound there since keeps its own. `left_running`, which every look at what runs goes through (the broker's, `cellix ls`, `server ls`), puts a host aside only when it's known dead: nothing listens (or the path isn't a socket) and the program it ran is gone. Any other connect error leaves the socket and its files.
- A host whose program has ended, waiting to tell someone how, goes once its socket is known gone (not found, or another file in its place); any other failed look leaves it. Without this it waited for good once its socket's folder was cleared, which Desktop's Finder test showed (`a_host_whose_program_ended_unseen_goes_once_its_socket_is_gone`, red without it).
- Desktop's pointer tests stop what their workspace started when they end (`StopWhatRuns`: `cellix server stop`, then each session still held in their cache, through its host).
- `global_compass_reads_the_machine_tracking_file_and_escape_restores_the_editor` (Desktop) left its workspace's server and a session running in one verify. Desktop's tests share a `StopWhatRuns` guard (`desktop/src/tests.rs`, the same as #116(b)'s) that stops each folder's server through the test's own CLI and then what each host left in its cache; that test makes one for both its workspaces.
- `desktop_starts_the_approved_project_lead_in_local_and_ssh_workspaces` stops its server through its own `cellix` when each round ends: its stand-in lead ends by itself, but the server stays until its folder has been gone two looks, and a verify that ended just after the test found it running.
- They end that program with `kill -KILL <pid>`, not `libc::kill`: Desktop has libc only on macOS, and these tests build with `cli-smoke` on Linux too, as the Linux check's Clippy does, so 80ef762d's wouldn't compile there (2026-12-19).
- Orphans findings 7, 10 and 11 go with the rule: no session is told apart by its name, and one whose program still runs keeps the server, a finished ACP tab and a shell running an agent included.
- Tests, each red on int-039's code: `held_programs_run_on_through_a_rename_a_failed_lookup_and_a_failed_connect` (Codex's fixtures as held shells: a marked idle prompt, an unmarked one, a `read` with no mark since its prompt, a startup file that prints a mark and reads, a stopped job, an `exec`, and a script; their folder renamed, where they're held unreadable for four looks, each socket refusing connections during a look; all answer after, and stop when stopped), `a_host_runs_on_when_its_socket_is_gone` (replacing `a_host_whose_socket_is_gone_ends_its_program`), `a_host_ending_leaves_a_socket_bound_again_at_its_path`, and `a_gone_folder_ends_nothing_and_its_server_stays_while_it_holds_sessions` (replacing b9f61afd's test: idle and working agents run on with no window, the server stays and says so, and `server stop` ends them once the folder is back).
- Tests that leaned on automatic ending now stop what they start, as the person would: `the_host_names_the_program_in_front_of_a_shell` stops its shell, `pty_an_acp_agent_is_started_asked_and_allowed_in_its_tab` runs `cellix server stop` (its server runs the ACP agent), and `a_host_that_dies_with_the_machine_leaves_what_resumes_it` ends its host and program by their exact processes rather than `pkill -f` on a path (orphans finding 13).
- PTY tests whose Cellix quit or was killed with sessions running (the ACP agent, three resumed agents, Copilot and Cursor stand-ins, a lead and reviewer in two harness tests, the font test's shell and agent) relied on their temp folders going to end them. A `StopServer` guard, made after the folders, stops each when the test ends or fails: `cellix server stop` with the test's own environment, then each host still answering in its cache by its own socket. The older `pkill -f <cache>` lines already on int-039 (three agent tests, three rejoin tests and a Desktop one) aren't touched here.
- The tests' `alive` counts a zombie as ended: a server restart ended stayed one until launchd reaped it, which made `server_restart_ends_a_stopped_server_whose_backlog_is_full` fail now and then (batch 5).
- `harness/test_guard_reap.py`'s `test_what_runs_under_a_leftover_is_named_and_ended_with_it` failed in two verifies at once (2026-12-19): it looked once, machine-wide, for its `sleep 121` just after the guard's reaper returned, and the reaper's last signal is a kill it doesn't wait on. Its child now has a duration of its own (`121.<pid>`), and the test waits up to 10 s for it to go. Twelve runs of the old test, four at a time, didn't fail, so which of the two it was isn't shown.
- Not done: listing and stopping what a gone folder left (a later item, designed first). A gone folder's server can't be named by its old path in `cellix server stop`, nor is it among `--all`'s: the person puts the folder back to stop it.


## 2026-12-18 · Restart Workspace Server from Desktop (#116)

- Desktop restarts a workspace's server from the workspace row's menu (right press) and from Connection details (Restart Server), by running `cellix server restart` on the workspace's machine over Desktop's own connection there: the CLI beside Desktop, or on another machine the Cellix Desktop installs there (`desktop/src/servers.rs`, which #107's server list builds on; the install now also checks that the CLI there has `cellix server restart`). It works while the server is hung and its own palette can't answer. The workspace follows the new server by itself, here and over SSH (`desktops_restart_replaces_a_workspaces_server_and_it_follows`, `over_ssh_desktops_restart_replaces_a_workspaces_server_and_it_follows`, through the same ssh stand-in as Desktop's SSH tests).
- A server that doesn't answer (the CLI's exit 5) isn't ended unasked: Desktop says that ending it loses the edits it hadn't saved, and what keeps running, as the machine's Cellix said it, and asks (Cancel, End and Restart). Ended by force, the server says no goodbye, so the workspace is refused when it asks for that server again, or finds its session ended; Desktop then joins the folder's new server, without the old identity (`Recovery::join_new_server`; `desktop_asks_before_ending_a_server_that_doesnt_answer`).
- The workspace's banner says what came of it: restarting, done (with what was lost and what kept running), or why it couldn't, with the command that does it on that machine and Copy Command (`a_restart_that_fails_says_why_and_the_command_that_does_it`). Where no server ran, the workspace starts one.
- Scenes: restart-menu, restart-hung, restart-done, restart-failed, and details; air passed. A real right press opens the menu at the pointer; the scene draws the same menu under the row, as a popup's first frame only sizes it.
- ui-expert reviewed the pictures. Fixed: both banners cut off what they existed to say (now short, without the folder, the next step kept beside Copy Command); End and Restart looked safe (now styled as Remove is); the question's wording ("Unsaved edits in Orchard will be lost"). Left as they are, being the existing patterns every banner and dialog shares: no severity icon on banners, the light Connection details in the light-theme scene, the banner's right edge.
- Verify failed once on `terminal::pictures::tests::a_pasted_picture_is_offered_then_sent_only_to_its_password`: the test took the password after the first `pw=` in an offer, and a base64 password can itself end in `pw==` (about one in 256), so it read with half a password and was refused. It now finds the field by its name, as the product does.
- Not done yet: the offer to restart servers when a newer Cellix is installed (#95's offer extended), next.

## 2026-12-18 · Restart asks only the server it means, and a step-down's wait has an end (#116, batch 3 review 3.5 and 3.12)

- 3.5: between restart's look at the socket and its step-down, the socket can be bound again by another server, which the step-down then asked to stop. The step-down now checks the peer of its own connection before writing anything (`a_step_down_asks_only_the_process_meant`, with an endpoint that records what it was sent), and restart looks at the listener again after the prompt and right before the first signal; a socket bound again gives "another process listens on its socket now; nothing was signalled" and nobody is asked or signalled (`a_socket_bound_again_while_asking_leaves_both_servers_alone`, a fake process table that records signals).
- 3.12: the drain after the server's answer waited read by read, so a server that kept talking held it for good, and a read that timed out counted as gone. It now has an overall deadline (10 s), and only end of file or a reset says the server went (`a_step_down_to_a_server_that_keeps_talking_gives_up_by_its_deadline`, `only_the_end_of_its_connection_says_a_server_went`).
- Red first: with the peer check and the old drain put back, all three serve tests failed (Went where Elsewhere and Not were wanted, and asking never gave up); with restart's second look taken out, the process-table test failed. All pass with the change, three runs in a row, and the real restart tests (`server_restart_*`) pass.
- The endpoint stand-in first answered after its first read and closed, which failed the asking's later writes now and then: it reads until the line falls quiet.
## 2026-12-18 · Every action on a server needs its process known for certain, and every wait has an end (#116, batch 5 review 5, 6 and 9)

- Finding 5: an unknown no longer counts as fine. Ending a hung server looks at its socket's listener before the step-down, the term and the kill (`ending::end` takes a `still` check). It stops there if another process listens, none does, or the look can't tell (`Look = Result<Option<u32>, String>`). A restart acts only on a listener known for certain that agrees with what the server says of itself (`ending::target_of`). The unrestricted `step_down(folder)`, used when no listener was found, is gone, since whatever answered could be another server.
- Finding 6: a step-down has one deadline over its first frame and its going (`Until`, a reader whose reads wait only what's left). Before, the first frame had none, so a server sending unknown frames or an answer a byte at a time held the asking for good.
- Finding 9: a host that's launched but doesn't answer in time, or ends as it starts, is a launch of unknown outcome (`hold::Launched`, `start_within`). The App no longer starts the job directly after one, which could run it twice; it says why instead.
- Tests: `a_look_that_cant_tell_who_listens_signals_nothing`, `a_socket_bound_again_during_the_terms_grace_gets_no_kill`, `a_restart_acts_only_on_a_listener_known_for_certain` (fake process table), `a_step_down_to_a_server_that_trickles_before_answering_gives_up_by_its_deadline` (a socket that trickles bytes), and `a_job_whose_host_launch_has_an_unknown_outcome_isnt_started_again` (a host that's launched and never answers).

## 2026-12-18 · Desktop ends only the server the person was asked about, asks about each in turn, and follows only a real forced end (#116, batch 5 review B)

- B1: `cellix server restart` names a server that doesn't answer when it exits 5: `{"hung":{"pid","started","socket","id"}}` on standard output, where `id` is `PID-STARTED-INODE` (the socket file's inode, made anew by each server that binds it). `--force --expect=ID` ends it only while it's still that one. It refuses another before asking it anything, and looks again right before the end; the socket made again since also stops it. Desktop carries the id from the question to the end it asks for. A Cellix there that names none gets no End button, only the command.
- B2: the questions queue (`Desktop.hung` is a list), one per restart, each with its own id, dialog and answer. Answering one leaves the rest waiting, and a later question for the same workspace takes the place of its earlier one.
- B3: the banner's copied command is the plain `cellix server restart FOLDER`, which asks there before ending (`ssh -t` over SSH, so it can), never `--force`. The banner names the machine as Desktop's list does (`machine_label`), not its host string.
- B4: a follow starts only when the CLI says its server was ended by force, holds the runtime the workspace had when asked, joins the new server only once refused on that runtime, and is retired once the workspace is on another.
- Tests: `a_forced_restart_ends_only_the_server_it_was_asked_about` (CLI, a real hung server; refusing only after a step-down's wait took 258 s, which is why the identity is now checked first), `hung_questions_wait_in_turn_and_each_end_names_its_server` (Desktop with a stand-in CLI), `a_hung_server_is_asked_about_by_the_identity_its_machine_gave`, `only_a_real_forced_end_is_followed`, `a_follow_acts_only_on_the_runtime_that_was_ended` and `a_failed_restart_names_the_command_that_does_it_there`.
- Unverified: the dialog and banner look the same, so no scenes were retaken. `desktop_asks_before_ending_a_server_that_doesnt_answer` (now answering by id) runs in verify, with a pty.
- `hung_questions_wait_in_turn_and_each_end_names_its_server` failed once under load: its two restarts run at once and are asked about in the order their machines answer, which the test had taken as the order they were asked. It now finds each question by its workspace (8 runs in a row pass).
- Built on "Cellix ends no session by itself" (80ef762d), so none of the shell ending that (B) was first written beside (fe310e06, 38621f14, 63c33431) is here: `restart` keeps int-039's folders as given, and the tests and PROGRESS sections of that ending were left out.
## 2026-12-19 · Batch 7 into noend: its tests end their hosts through their own connection

- Batch 7's `.test` beside a host joins the files a host removes as it finishes, and `Stopped::forget`'s; the host writes it once its name is held. Its two tests assumed a host ends once its socket's folder goes, which noend removed (Cellix ends no session by itself): `a_host_keeps_the_name_of_the_test_that_started_it` now checks the name, stops the host through a connection of its own (`Held::kill`) and asserts the host and its program ended; Desktop's `test_cache::Own` stops what it still holds through each host (`tests::stop_held`, out of `StopWhatRuns`) before it removes the folder, so `a_test_workspace_keeps_its_own_cache` holds as written.
- In the merge itself: the hook verifies each commit's tree, and batch 7's tests fail under noend as they came.

## 2026-12-19 · Codex's review of the noend fixes: a host owns its name, signals only its own child

- 1: two starts in one process could come to the same name; the second wrote over the first's notes and was handed the first's host. A start now takes a name by making its lock with `O_EXCL` before writing anything, passes over a name with a lock, socket or notes at it, and gives the name back if the host never comes up (`start_named`). `a_start_never_takes_a_name_in_use` hands a second start the first's name first (red: the first's notes were written over).
- 2: a host locked its name, then started its program and wrote its pid, then bound; one whose bind failed left a free lock beside a socket that was another's, which a look then took away. The host now binds before it starts anything, and writes the socket's device and inode into its lock; a look puts an entry aside only when the free lock names the very socket there. A non-socket placeholder with no lock is taken away under a lock made for it. `a_free_lock_that_never_said_it_bound_the_socket_leaves_the_entry` (red: the socket went).
- New, 4: a FIFO at the lock path held the look, and so the broker, for good. The lock is opened with `O_NONBLOCK | O_NOFOLLOW` and used only if it's a plain file. `a_fifo_at_a_lock_never_holds_up_the_look` (red: the look never came back).
- 3: the waiter reaped the program before the rest of the host heard it had ended, and a stop meanwhile, or its kill 3 s later, signalled a number free for reuse. `Program` waits with `waitid(WNOWAIT)`, then reaps under the lock every signal takes, and signals nothing once reaped. `a_reaped_program_is_never_signalled` (red: it was signalled).
- 5: `EndHeld` keeps a connection of its own to each host a test starts and ends it through that, so a host whose socket went is still reached; `a_tests_teardown_ends_a_host_whose_socket_went` unwinds a panic over one (red: the host outlived it). Desktop's `StopWhatRuns` and the PTY tests' `StopServer` connect within 1 s, as a connect to a full queue on Linux waits for good. Not shown by a test: the full-queue connect itself.
- Binding first opened a gap: the host answered before it had started the program and written its pid, and the broker reads that pid as it records a harness lead's start, so the lead's end was never confirmed (`survey_opens_one_subscription_lead_with_its_role_as_its_first_turn`, failed 2 of 8 and 8 of 16 runs, 0 of 8 before this round; the receipt showed `"pid": null`). The host now binds without listening, which refuses a connect and a start waits out, and listens once the pid is written. `a_host_answers_only_once_its_programs_pid_is_written` connects with no pause (red: no pid as the host answered).
- Next: batch 7's merge and the teardown for claude-harness-leak's tests.

## 2026-12-19 · Codex's review of the noend change: findings 4, 1, 2 and 6

- 4: Desktop's test guards no longer signal a pid a file names, which may be another program's by then. `StopWhatRuns` (one, in `desktop/src/tests.rs`; the pointer tests use it too) asks each host still answering in the test's cache to stop its program (the `k` frame `Held::kill` sends), and a `server stop` that hangs is ended by its own handle after 10 s; the PTY tests' `StopServer` bounds its stop the same way and fails if it hung. `stopping_what_a_test_left_never_signals_a_pid_a_file_names` drops the guard over a pid file naming a process of the test's own (red: it was killed).
- 1 and 2: a host takes an exclusive `flock` on `<name>.lock` before it makes anything at its name and holds it for life. `left_running` puts an entry aside only once it can take that lock, the socket still the file it saw fail, and holds it until the entry is gone; a refused connect, a pid that's gone or a missing pid file no longer counts. A socket with no lock (a host from before) is left; a non-socket file with none goes, as before. `finish` takes away files only while its lock file is still its own, and the socket and notes only while the socket there is the one it bound or none (it took another's notes). `unreachable` uses its one look's answer rather than looking twice. `an_entry_is_put_aside_only_once_its_hosts_lock_is_free` (red: an entry with no pid file and no lock was taken away). Not shown by a test: the interleavings with barriers Codex proposed; names are unique per start, and the lock is what keeps a recovery and a host apart.
- 6: `held_programs_run_on_through_a_rename_a_failed_lookup_and_a_failed_connect` keeps what came with its stopped job's `go-42` (the shell's "Stopped" could be in the same read and was dropped), ends every host it started through its socket if it fails (`EndHeld`), and checks that a socket with no permissions refuses it before relying on that, which root wouldn't. No red for the read: it's a race in the test.
- 5: the broker took one failed look at its socket (a permission error, say) for another's having taken it, and the server stepped down, ending what it ran itself. Only a different file there, or none, counts now; any other failure is looked at again next time. A server stepping down for another still serves the windows it has while something that ends with it runs (an ACP agent, or a terminal no host holds: `sessions_ending_with_server`), and goes once none does. `a_failed_look_at_its_socket_leaves_the_server_running` shuts the sockets' folder for a second (red: the server ended). Not shown by a test: a replaced server staying for an ACP turn.
- 3: an ACP tab counted as running for as long as it was open, since only a terminal's program says it ended. A session runs while its program does (`Session::running`): for an ACP tab, while its agent's process or a command it had Cellix run is going. The gone-folder check and `Dock::running` use it. `an_acp_tab_whose_agent_ended_runs_nothing` (red: it counted as running).
## 2026-12-18 · Stop stops the session it asked about (Codex's batch 3 review, 4)

- A busy pane tab's Stop question carried the tab's place in the dock. If a tab before it ended while the question was up, Stop stopped the session that had moved into that place. This is in 0.38. The answer now carries the session's `local_id` and finds it when answered. If that session has gone, Stop does nothing.
- Test: `stop_stops_the_session_it_asked_about` asks about B among A–D, ends A, then answers (red: C was stopped). It then asks about D, lets D end first, and answers: nothing else stops.
- Next: 3.1, a frame answer to a question asked again before that window has seen it.

## 2026-12-18 · A frame answer waits for the question asked again to be shown (Codex's batch 3 review, 1)

- A stale Don't Save asks again under a new id. A state window's answer names its question, but a frame window's keys acted on whatever question was current when each was handled. So one input of "nn" after another writer changed the file meant the first n asked again, and the second threw the newer edit away before any frame showed the new question. Two queued key messages did the same.
- Now a question asked again carries `reasked`, and the app records which windows have drawn the current question. A frame window's key or click picks an answer to a re-asked question only once that window has drawn it. Esc and moving between buttons still work. A first question is answered as before, so typing ahead of its first frame still works.
- Test: `a_frame_answer_waits_until_the_question_asked_again_is_shown` (red: "nn" closed a.txt and lost the edit). DESIGN's paragraph on the workspace question says so.
- Next: 3.3, Quit's discard scoped to what it asked about.

## 2026-12-18 · Quit's Don't Save throws away only what it asked about (Codex's batch 3 review, 3)

- Don't Save on Quit set a workspace-wide `discarded` flag, and nothing reset it. Every unsaved edit was then left out of what's kept for next time, including an edit the server took after the answer (a state link's queued Edit), and edits made after Keep Running and a reconnect. Now the answer records the unsaved files at the revisions it was answered at, the set the answer already checks. Only a file still at one of those revisions is left out. An edit since, in that file or another, is kept.
- Test: `edits_after_quit_s_don_t_save_are_kept` answers Don't Save, then edits another file through the state route before finishing (red: nothing came back). It then does the same with a later edit in the file it asked about.
- Not done: the server still takes edits on a link after its window answers Quit. They are now kept, not lost, so this is left for the departing-link work. Next: 3.7, closing a file behind a split.

## 2026-12-18 · Closing a file behind a split keeps the split (Codex's batch 3 review, 7)

- A window that names a file, by a state command or by answering its question, acts on it in the focused pane for that moment. Closing that file closed the pane it was shown in for the moment, and putting back what the pane showed then wrote it over the split's other pane. Both places now go through one `App::in_front`, which, when the file shown for the moment took a pane with it, puts back every pane whose own file is still open, in order, with the focus on the same one.
- Test: `closing_a_file_behind_a_split_keeps_the_split` closes a clean file by command and an unsaved one by Don't Save from another window, and checks both panes' files (red: the clean close already left one pane).
- Next: 3.8, folder polling without the quadratic search.

## 2026-12-18 · Folder polling without the quadratic searches (Codex's batch 3 review, 8)

- Retiring a folder scanned every known folder, then retired each folder found under it the same way, so a folder holding 4,000 known folders took 4,001 passes. Now `Folders::retire_all` takes every folder to retire at once and makes one pass, retiring a folder if it or a folder above it is one of them. A poll finds the folders that went from a set of the new listing's folder ids, not by searching the new listing for each old one, and retires them together.
- Test: `retiring_a_big_folder_looks_over_the_folders_once` retires a folder holding 4,000 known folders and counts passes (red: 4,001), and checks only the folder outside it is left.
- Unverified by a test: the set for a poll's folders that went has no timing test. Next: the Look follow-up (the pane drawn from its Look), then tabs.

## 2026-12-18 · The state window's pane draws from its Look

- DESIGN said every part of a state window draws through the `Look` it's handed, but the pane drew its text, line numbers, selection and missing lines in four fixed dark colours, so a light theme had dark panes under light tabs. The fixed colours are gone: the pane takes `Look` and draws in the theme's text, gutter, selection and disabled colours, and the window's grid starts in the theme's text style.
- Test: `the_pane_is_drawn_in_the_window_s_theme`, dark and light (red: even the dark theme's gutter wasn't the theme's).
- Not done: `Window::input` still takes a measure it doesn't use. Pane text sits in whole cells under a font measure too, so a press maps to a column by cells. Unverified: no tour scene shows the state window yet. Next: tabs, from the stashed work.

## 2026-12-18 · A question asked again is answered only once its window has it (Codex's batch 6 review, 4)

- 3.1 counted a re-asked question as seen by a frame window when the server drew it, before the frame was sent or acknowledged. So one n, a server step, then a second n could still throw away an edit the window never saw asked about. The re-ask also had the same words as the first question, and an unchanged grid sends no frame. Now the server's App records which question a view's draw showed, and the server keeps it with the frame that carried it (or with the last frame sent, when nothing changed). The view counts as having seen it only when its client acknowledges that frame. A question asked again adds "This changed since you were asked." to its words, so it differs from the one answered. Windows drawn in-process (the local client, the pane) still count a draw as seen, because they present what they draw at once.
- Test: `a_frame_answer_waits_until_the_window_has_acknowledged_the_question_asked_again` sends two n's in separate inputs with server steps between and nothing delivered or acknowledged (red: a.txt closed). Then it takes the frame, checks the new words, and answers.
- Next: the tabs (set aside in a stash for this), then the side pane for programs.
## 2026-12-18 · A program in the side pane keeps 16 px from the sheet's line (#126)
## 2026-12-18 · Keep a stopped forward's port out of reuse, and never forward an address twice (#117, review 5.12)

- A stopped forward's local port stays bound and unlisted, so a page still open on it can't reach a different service, and `original` still maps it back to the old address. Retired ports are kept up to 64, oldest dropped first.
- Opening an address whose stop is still running now waits for it. If SSH refuses, the first listener is reused. If SSH cancels, a new forward starts then. Tests: `a_stopped_forwards_port_is_not_given_to_the_next_service`, `opening_an_address_waits_for_its_stop_instead_of_forwarding_it_twice`, both red first.
- Unverified: Linux check (batch rule). The Ports list must still call `settle_forwards` each frame.

## 2026-12-18 · Emulation and full-page and element capture for background checks (#117 item 2, step 1)

- New browser actions `Emulate` (viewport with touch, color scheme, reduced motion, forced colors, print, CPU and network throttling, geo, timezone, locale, reset) and `Capture` (full page, element), wire 1.22. DevTools drops overrides when its session ends and both transports open one per action, so each tab keeps its emulation (Desktop `Web`, terminal browser by DevTools target) and `act` applies it first in every session. Reset clears it; closing the tab drops it.
- Tests, red first: `emulation_belongs_to_the_tab_and_returns_at_the_start_of_every_session` (emulate, click, scroll, capture as separate actions), `a_full_page_capture_...`, `an_element_capture_...`.
- Unverified: against a real Chromium (no live proof yet), Desktop build. Not done: the marker that shows a tab is emulated, the sweep verb, audits, CLI, Desktop background tabs.
## 2026-12-18 · Every notification says what it wants of you (#127, 0.39.0)

- The person picked option C of three Desktop boards, with approval in amber: each notification says at a glance whether it wants approval, an answer, or is a failure or news. `cellix_components::want::Want` gives each one colour from the theme (`Theme::approval`, a new amber in light and dark, and the accent, red and green), a verb in a pill (APPROVE, ANSWER, FAILED, DONE) and a shape of its own (a ring round a dot, ?, ×, ✓). The App's Notifications rows lead with the pill, every pill as wide as the widest verb so the titles line up; on cells it's the shape's character and the verb. Desktop's inbox has the same pill, and a system notification, which can't be coloured, starts with the word: "Needs approval: …", "Question: …". An agent's tab shows the shape where its dot was, drawn on the dot's own footprint (four new dot-sized icons), and a turn cut short now shows the cross.
- A question is its own inbox kind, on the wire from 1.21 (golden file added); a client before 1.21 is sent it as a request for leave, which it already raises as needing you. Which agents give one: Claude Code, whose AskUserQuestion its hook words "<agent> asks: …"; not Codex or Gemini, whose hooks ask through permission or notification events that don't say, so theirs show as approval; OpenCode's question.asked reaches Cellix as an elicitation notification and isn't classified yet. An ask from an Agent Client Protocol tab is a request for leave, though its card reads "<agent> asks: …" too.
- Tests: each_notification_says_what_it_wants_in_a_pill_of_one_width (both tiers: one width, 8 px of air, one title column), each_kind_reads_on_its_pill_and_its_ground_in_both_themes (pill words 4.5:1, shapes 3:1, amber apart from red), a_question_reaches_an_older_client_as_a_request_for_leave, the 1.21 golden and an older peer reading a question as Unknown, and the macOS words in a_local_ask_is_said_and_a_remote_one_is_not. Twelve tests pinned the old asking dot (●, the attention colour, herdr's blocked red in dark) or found the tab's mark as a spinner's paint; they now look for the shapes in approval's amber and done's green, through a helper that reads a tab's shape as the dot it stands in for, so where a mark stands is still measured as before.
## 2026-12-18 · Codex's review of batch 5: finding 13

- Rescoring trusted a record's fields over its file's name: `after-notes-1.json` holding repeat 2's fields scored run 2 and wrote it into record 1, and a run folder linked to the run beside it passed, since its target was still in scratch. A record is rescored only when its file is named for its own condition, task and repeat, and only from the folder of exactly that name in scratch once links are resolved. The summary leaves out, and says so, a record rescoring skips: one with no repeat stopped it while sorting. `harness/eval/test_run.py` has both runs and the summary left real (red first: the summary raised on the record with no repeat). The 34 records in `results/` are all listed as before. No eval was rerun.
## 2026-12-18 · A restart test's flake: an ended server counted as alive while a zombie

- `server_restart_ends_a_stopped_server_whose_backlog_is_full` failed now and then (batch 5's Mac verify, batch 6's Linux check: "the stopped server was ended"). Restart had ended the server, but it stayed a zombie until its parent (launchd, or init in a container) took its status, and the test's `alive` asked only `kill(pid, 0)`, which a zombie answers. Shown with a stand-in zombie: `kill(pid, 0)` succeeds while `proc_pidpath` and `proc_pidinfo` fail. `alive` now also asks `ps` for the state and counts `Z` as ended. 30 runs in a row passed on the Mac before; this commit carries only the test's fix, ahead of the change it came with ("nothing ends by itself", batch 7).

- Codex's batch 3 review, item 10: the scenes that wait for Desktop's own pointer to rest (bar-hover, tree-header-hover) take their picture with `visual::capture`, which the browser scenes' capture now calls too, on every Unix and not only macOS; on Linux a scene that took its picture lets its tabs go and closes, as macOS's does. The tree-header-hover scenes wait for the picker's "Switch Branch" region, which #122 tags. The whole default list of 80 scenes ran through, air clean.
- Codex's batch 4 review, items 4.6 and 4.7 on #122: a press on the Explorer's heading opens Switch Branch only on the picker as it's drawn (`Header::on_branch`); one beside it on the name, or on a heading too narrow to show it, did too. The heading test's "20 columns" was clamped to the sidebar's least, 26: it's a compact window's drawer now, and every case asserts the heading is as wide as asked and that a press on the name opens nothing and one on the picker opens the list.
- #127's options as Desktop scenes for the person to pick from: `notice-{a,b,c}-{light,dark}` draw a board (`desktop/src/design127.rs`) of the inbox with one of each kind, the banner with the macOS title's wording, and agents' tabs. A is a tinted mark and the kind's word, B an edge in the kind's colour, C a verb in a pill and a shape per kind. In dark, approval's salmon is near failed's red. Nothing of #127 is built until the pick.
## 2026-12-18 · Tabs on the state route (#115 step 4)
- Red seen for the two tests first written with their fixes (2026-12-19): with `i32::abs` back, `a_coordinate_at_the_edge_of_the_integers_is_refused_without_overflow` panics "attempt to negate with overflow"; with the minor check disabled before the pending call, `a_desktop_without_the_page_checks_is_told_so_at_once` fails at its first assertion. Both pass with the fixes restored.
- Merged batch 6 (`int-039`, MINOR 22) into claude-ports and renumbered Ports and #106 to wire 1.24 (MINOR 24): `files::SINCE` 24, `FORWARDS_SINCE` 24 (the Ports tab's `Forwards`/`StopForward`), the tests that attached "an older peer" at 1.17/1.18 now attach at 1.23, the feature `ports-wire-1-24`, the golden renamed and re-blessed as `wire-1.24.bin` (1.21 and 1.22 stay from the batch). Same tests, new numbers; no test weakened.
- The lead's picks (2026-12-19): (1) A Ports row never cuts a port number: when short, the program and tab go first, then "localhost:" (`→ 51173`, `PortRow::forward_least`), and the buttons wait for the pointer only when even that doesn't fit; the narrow-pane test asserts `51001` shows whole at 26 columns. (2) A menu on a pixel tier is as wide as its longest item's characters (`Menu::width`), so "Open with Default App" shows whole in Desktop's cell text too; the cell tier is unchanged. Test geometry moved with it, said here: `a_menu_takes_the_pointer_from_what_is_under_it` picks its place inside the pane as well as the menu, since the wider menu reaches past the pane's left edge. Air baseline re-accepted for `native-menu` and `native-menu-light` (code text running to the wider menu's edge, as before). Not done: ui-expert on this round (the lead looks at the pictures), a tour scene for the empty state, and the stand-in port in the tour still drifts between scenes (5184 here).
- `a_window_s_forwards_are_listed_and_stopped_by_that_window` and its older-window twin now wait for / refuse the port `51001` rather than `localhost:51001`: a narrow window says `→ 51001` (a port is never cut, `localhost:` goes first). Same behaviour proved.

- The tab strip moved out of app.rs into `cellix_components::tabs` (layout, chips, drawing, regions), with the icons it needs in `cellix_components::icons`. The frame route draws through it unchanged: the tour's 18 scenes of tabs, the Explorer header, the toolbar and the dock are pixel-identical before and after, apart from the status bar's spinner frame.
- A state window's `Chrome` now draws its tabs through the same component. The window keeps the pointer's cell for hover, and the wheel over the tab row turns the strip.
- Test: `the_tab_strip_is_the_same_on_frames_and_on_state` opens 12 files on a frame window and a state window, then points, presses a tab, turns the strip and closes a tab by its ×. After each, it compares the row, the regions and the files open. It also checks that the server drew no grid for the state window (red before the Chrome change: the two rows differed on opening). The test waits out the frame pace after a pointer move, because the server draws a move at that pace.
- Test changed: `the_chrome_is_drawn_in_the_window_s_theme` expected the state window's own look for the tab in front. It now expects the shared strip's (`tabs::front_style`: on cells, the accent in bold on the active tab's background), as the frame route draws it. A tab behind now expects `tab_behind()` for its words, darker in the light theme as on frames, and the rest of the row is compared by colour, since the strip's row now carries the hairline under it.
- Not done: a press on a "‹ 2 more" chip, dragging tabs, and the tab menu on the state route. No tour scene shows the state window yet. Next: the side pane for programs (agreed with claude-state: their program part, my layout and tab row), then the tree.
## 2026-12-19 · The Explorer's tree on the state route (#115 step 4)

- The Explorer's drawing moved out of `explorer.rs` into `cellix_components::tree`: the header (folder name and branch picker, with `header_layout`) and the rows. A window gives it a `Row` per shown row. The helpers it needs moved with it, and the frame route re-exports them: `sidebar::title`, `measures::{clip_as, clip_middle_as, status_chip, status_icon}` and `icons::folder_color`. The frame route draws through it, and its 116 Explorer, branch, sidebar and folder tests pass unchanged.
- A state window has a `Tree` at its left, where the server sends folders (1.16) and the window is 70 columns or wider. Its width follows a frame window's sidebar; a compile-time check ties its least width to the frame route's. It watches the root and each open folder still reachable, and lets go of the others. A press on a folder opens or closes it, and one on a file sends `Open(path)` to the shell. The wheel over the tree scrolls it. A press finds its row by the path drawn there, so a batch that came in between can't open the wrong row.
- Tests: `the_explorer_tree_is_the_same_on_frames_and_on_state` compares a frame window and a state window side by side over a workspace with folders. It checks the header and rows, the rows' regions, the files open and the one in front. It does this on opening, after pressing a folder, pointing at a row and pressing a file inside the folder, and it checks that the server drew no grid. Red before: a state window had no tree. Also `the_tree_watches_the_folders_it_shows` (closing a folder lets go of a folder open inside it, which comes back open with it), `a_file_pressed_in_the_tree_opens_in_front` and `a_refused_open_from_the_tree_says_why`.
- Tests changed for the new layout, not weakened: `the_tab_strip_is_the_same_on_frames_and_on_state` sizes the state window so its strip, after the tree, is as wide as the frame window's, and compares from where it starts. `the_wheel_scrolls_a_state_window_itself` turns the wheel over the file at column 50, since column 20 is now the tree.
- Not done on the state route: the Timeline under the tree (history, step 5); the views above the sidebar or the rail; Ctrl and Shift presses choosing several rows; a double click on a folder counting as one press, which the frame route has and the state window can't tell without a clock; the empty folder's actions; the branch picker; the context menu, drag and drop, and new, rename and delete. No tour scene shows the state window yet. Next: the side pane for programs, once claude-state's program part passes on their branch.
## 2026-12-19 · Choosing several rows of the state window's tree (#115 step 4)

- A state window's tree chooses rows as the frame route's Explorer does, by path rather than by index. Ctrl puts a row in the selection or takes it out, and Shift selects from the row last pressed without it. Neither opens a file or a folder, and Ctrl on the last row chosen leaves nothing chosen. With several chosen, the focused row has the line round it. `Tree::selection` gives them in the order chosen, for the actions that will use them (copy, delete, a drop on an agent).
- Tests: `the_explorer_tree_is_the_same_on_frames_and_on_state` now also presses a row with Ctrl and a folder with Shift on both routes and compares the rows and regions. Red before: the state window opened the Ctrl-pressed row as a plain press. `ctrl_and_shift_choose_rows_in_the_tree_without_opening` checks that no act and no folder watch go out.
- Not done: Esc letting the rows chosen together go, and the actions on a selection.
## 2026-12-19 · The workspace's question on the state route (#115 step 4)

- The question dialog's drawing moved out of `app.rs` into `cellix_components::dialog`: the area, the detail wrapped to the width, the buttons laid out from the right, hover and pick, the lifts, and the region. `popup` and `wrap_words` moved with it, and the frame route re-exports them. The frame route keeps two cases of its own and passes them in: the browser's question puts its last two buttons on a row of their own, and the quit question raises its buttons' words. `Choice::destroys` now decides the error colour for both the frame dialog and the wire's `Button::destructive`.
- A state window draws the replica's first question over everything, with no caret, using the same component. While it's up the question takes every key and press. The arrows and Tab move the pick. Enter, y, n, a label's first letter or a press on a button answers with an `Answer` act aimed at the question's id. Esc answers with the button labelled Cancel. A pointer's move lights the button under it.
- Tests: `the_question_is_the_same_on_frames_and_on_state` closes an edited file in both workspaces. It then compares the two dialogs cell for cell and region for region: when asked, when pointing at Don't Save, and after Right. Pressing Don't Save then closes the file unsaved on both, and the server draws no grid. Red before: the state window never showed the dialog. `the_question_takes_the_window_s_keys_and_answers_by_its_id` checks that a letter or a press beside the dialog sends nothing, and that Right with Enter, then Esc, send `Answer(1)` and `Answer(2)` for the question's id.
- Not done: the browser's two-row question and the quit question's raised words on the state route, since the wire's question doesn't say which it is. Esc where a question has no Cancel button does nothing on the state route, where a frame window cancels. Next: as before, the side pane for programs once claude-state's program part passes, and splits, commands or the palette meanwhile.
## 2026-12-19 · A press on a narrow dialog answers with the button drawn there (Codex's batch 8 review, 2)

- At 20 columns the Save question's buttons were laid out from the right with saturating sums, so [Save] and [Don't Save] piled up from column 0 under [Cancel], which was painted last. A press took the first match, so a press on the visible C of Cancel answered Don't Save and threw the edit away. n did the same, for a Don't Save no one could see. This was on the default route before the dialog moved to `cellix_components`, and reached the state route with it.
- `dialog::buttons` now leaves out the leftmost buttons that aren't the safe one until a row fits inside the dialog's two columns of air, and gives each shown button with its index. Presses, hover and the pick use those same places. `Dialog::safe` is the frame route's `Choice::Cancel` button, or Don't allow on the browser's question (`Choice::is_safe`). On the state route it's the button labelled Cancel until the wire says which (finding 4, wire 1.23). With no safe answer known, a row too narrow shows no button. Keys on both routes pick only among the buttons shown, and Enter on a pick left out takes the safe one.
- Tests: `at_twenty_columns_a_press_lands_on_the_button_drawn_there` closes an edited file in a frame window and a state window, both 20 columns wide, and checks the two dialogs match. It then checks that n answers nothing and that a press on the C of Cancel cancels, leaving the file open and unsaved on both. Red before, on each part separately: n discarded the edit on the frame route, and so did the press. `buttons_never_overlap_and_a_press_lands_on_the_one_drawn` lays out the Save question and the browser's two-row question at every width from 10 to 60 columns. It checks the buttons shown stand apart inside the dialog with the safe one among them, that each is drawn where it's placed, and that a press on any cell lands on the button drawn there or on none.
- Next: findings 4 (with claude-state's 1.23), 1 and 3, 5, 6, 7 and 8, each red first.

## 2026-12-19 · A state window's place goes only between servers from 1.22 (#115, batch 6's review, 10)

- Merged int-039 at 813a3359 (batch 6) first: 850f0721, verify 2082 of 2082.
- From 1.22 a server sends an empty path for a tab with no file. A server before 1.22 sends that tab's title there. So a place kept on one could be found again in a real file of that name after a restart, and the reverse. The client now carries the place across a reconnect only when the old server's and the new server's Welcomes are both at 1.22 or later. Otherwise the window starts afresh on its new server.
- Test: `a_state_windows_place_is_carried_only_between_servers_from_1_22`, a reconnect for each pair of minors. Red first: a place kept on a 1.21 server was carried.
- Batch 5's review 10 (the stale replica after reconnecting to a frame peer) was already fixed and is on int-039.
- Next: batch 7's review 6 and 7 on claude-state, then 5 on 1.23 with Question's default and cancel for claude-surfaces.

## 2026-12-19 · The empty last line's line before is asked for (#115, batch 7's review, 6)

- No chunk holds the empty line after a file's last line end. The replica knows it only from the line before it. A window that had let that line go, with the caret on the empty line, asked for the empty line alone. The server had no bytes to send for it, so typing there waited for good. The focused pane's watch now asks for the line either side of each selection end. The empty line's neighbour comes with it, and a move up or down has the line it lands on.
- Test: `typing_on_the_empty_last_line_asks_for_the_line_before_it`, a 300-line file with the caret on its empty last line, paged to the top so line 299 is let go of, then typed in. Red first: nothing was edited. The review's one Page Up kept the line in the window's wanted lines, so the test pages to the top.
- `a_copy_lets_go_of_the_lines_it_asked_for_once_done` checked that only one line past the screen stays watched. It now allows the caret's line with its neighbours, three lines.
- Next: 7 (moves that measure a line not here yet).

## 2026-12-19 · Desktop as a state client (#111)

- Desktop's `CellixView` hosts `cellix_components::state::Client` as the terminal client does (`desktop/src/cellix_view/state_route.rs`). With `CELLIX_STATE=on` its Hello offers state. Once the server starts the route, the view draws the `Window` into a grid at its own cell size with a `FontMeasure` for the family it paints with, and `grid_paint` paints that grid as it paints a frame. The person's keys, mouse, wheel and pasted text go to the window first (`send` takes them), so a held line scrolled to or a typed letter is drawn with no round trip, and the server's next update confirms or corrects it. Shortcut actions stay the window's while it draws, as in the terminal. A reconnect carries the window's place only between servers from 1.22, and keeps the last grid shown, stale, until the new link draws. A second unreadable snapshot in a row makes the view tell its holder (`Heard::FramesOnly`), which connects again to the same server (`Recovery::reattach`) offering frames only.
- Tests: `desktop_state_window_scrolls_and_echoes_before_its_slow_server_and_takes_its_correction` runs the real CLI behind a link held back 300 ms each way. It opens a file from the server's lines, scrolls 15 held lines and types a letter inside a line, each reaching the grid within one 60 Hz frame (0.41 ms and 0.61 ms in a debug build, measured to the grid, before painting). While the letter is still on its way, a second window on a fast link deletes that line, and the server's text, with no letter, wins in both windows. Red first with the offer switched off: the file drawn from data never came. `desktop_state_view_goes_back_to_frames_after_two_unreadable_snapshots` checks the repair after one unreadable snapshot, the fallback after two, and the next Hello offering no state.
- Scenes: `cellix` and `workspace-font-light` taken on both routes (air 0 on each). ui-expert found Desktop's hosting right: the same cell pitch, edges and row centring as the frame route. Its findings are in the state window's drawing and went to claude-state: the pane is dark in the light theme (a fixed style in `state/window.rs`), the tab and status rows use the code font, the status is short and on the left, and there is no tab icon, current-line highlight or scrollbar.
- Unverified: pictures (`held.fill`) wait for claude-state's 1.30. Syntax colours wait for 1.31. Linux check (batch rule).
## 2026-12-19 · A move waits for the line it measures (#115, batch 7's review, 7)

- Moves took a line not held as empty. End on a file whose lines hadn't come put the caret at column 0, and the x typed after it went in before "abc". Shift+End lost its selection the same way. `Pane::can_step` now says whether the line a move measures is here. A move that measures a missing line blocks the way an edit does: it waits for the line, and what's typed after it waits behind it, in order.
- End and Right measure the caret's line. Left measures the line before when it's at column 0, and the caret's line otherwise. Up and Down measure only the line they land on, so a caret on a refused line can still move away. Home measures nothing.
- Test: `a_move_by_a_line_not_here_yet_waits_for_it_with_the_typing_after`, covering End then x, Shift+End then y, and Down to a shorter line then z, each with its line arriving later. Red first: x went in at byte 0. A first draft made Up wait for the caret's own line too. `a_line_refused_drops_what_waited_and_says_why` caught that, because a refused line could never be left.
- Next: 5 on 1.23, with Question's default and cancel for claude-surfaces.
## 2026-12-19 · Codex's batch 7 review, 2, 3 and 10: the reaper ends only the job's, and nothing malformed stops a reader

- Every reader of `harness/eval/results` opened a record with `json.load` and called `.get` on it: a JSON array beside the records stopped the summary, rescoring and the budget sum, and a file cut short stopped them before their checks. Each now reads through `read_record`, which says why a file isn't a record (unreadable, not JSON, or not an object), and each reports it the same way and goes on: the summary and its set-aside list leave the record out, rescoring doesn't rescore it, and a record whose fields don't format is left out too. The budget sum doesn't take what it can't read for nothing: it reports each file it couldn't count, the summary says "spent at least $X, and an unknown amount in N unreadable record(s)", and a run refuses to start until those files are read or moved. A cost that isn't a non-negative amount counts as unknown.
- `harness/eval/test_run.py` has an array, two truncated files (one set aside) and a cost of "free" beside a good record (red first: `'list' object has no attribute 'get'`). The 36 records in `results/` give the same summary as before, spent $9.35. No eval was rerun.
- Item 10 is batch 6's 15, above. Item 2: the reaper ended any program built in the worktree that started during a job, so one a person started by hand, or a peer job's, was ended too, and it signalled numbers it had saved, which may have been given to another process by then. It now ends only the job's: in the job's process group (the guard's child leads one), under one of those, or naming the run's own folder in its command or folder, which harness/x now gives the guard (`CELLIX_GUARD_OWN`), as a host started apart in a launchd job or session of its own does. macOS doesn't let another process's environment be read, even a child's (KERN_PROCARGS2 gives 32 bytes), so no mark there could say. One built here that nothing ties to the job is logged as "running, not ended, not this job's" and doesn't fail the job. Each process's start time and command are taken when it's found and checked again after the grace, before TERM and before KILL, descendants too; one that's another process by then is logged and not signalled. Item 3: the job description beside a host's socket is read as its `.test` is, without blocking, a regular file only, at most 64 KiB, and ps and lsof each have 30 s.
- Tests in `harness/test_guard_reap.py`, each red first: a program started apart during a job is left alone and said (the job failed with 70, the program ended); a host the job started in a session of its own is ended when its socket is in the run's folder and left when it isn't; a FIFO where the job description is (the sweep hung past 90 s); and `end` signals only numbers still the process found, with a recording signal function. Unverified: a real leak through harness/x since this change, and Linux, where the reaper's tests don't run.

## 2026-12-19 · Codex's reaper review: a process is signalled only once proven the job's

- 608d6aa6 still took ownership and identity from different reads: the group, user and age from one `ps` listing, start and command from another by number, lsof between, so a number given to another process meanwhile passed on the job's ownership. Descendants came from the saved number without checking that root, a run folder named anywhere in a command line counted, a probe that failed or timed out read as a process gone, and harness/x's EXIT trap pkilled by pattern. The reaper now reads processes through libproc and sysctl (pid, parent, group, user and start to the microsecond in one call; the program, folder and arguments), with no ps or lsof. A look reads every process, then the details of this user's started since the job, then each again: one read the same twice was there throughout, so a parent a child named between was that parent.
- Proof, as claude-2 set it: started once the job had (its first process's start, which the guard now records as it starts), and either in the job's group while that group is still the job's (no process has its number but the job's first, and the process started before the job ended, as a group's number can't be taken while anyone is in it), or its folder or an argument in the run's own folder by whole path components, and only a folder of this user's that no one else can read or write, given in full; or under a proven parent that started before it. Each is read again before TERM and before KILL, by its start and program. Anything that can't be told (a failed read, a change while read, a group taken since, one that outlived KILL) is never signalled: it's logged as unsure and fails the job. harness/x's trap only removes its folder now.
- Tests, `harness/test_guard_reap.py`: the `Proof` fixtures run the sweep over a scripted process table with a recording signal function (a stale group, a number taken while read, a parent replaced just before the deciding look with a child of its own, a child older than its parent, a folder named inside another path or by a longer name, a shared or linked folder, failed reads before TERM and after it, a number reused before KILL, a host under a host signalled once). They can't be red against 608d6aa6 but at its interface, which read `ps` by number; the real-process fixture with a decoy whose socket path holds the run folder was red (the old reaper ended it). The fixtures' own teardown ends only processes whose program is in the test's folder, checked just before, and the apart-program test waits for its job to start. 27 of 27, the fixtures 5 times over.
- Unverified: Linux (the guard is the Mac's). Not done: the review's 6 and 7, on eval records (a turn of the wrong type reaching scoring, a results folder that can't be listed, a 400-digit cost), which weren't in this ask.

## 2026-12-19 · The guard finds what a job left running and says it, and never signals it

- Codex's review of c4ee578d found more ways to signal a process that wasn't the job's: a group taken by another trusted once its leader ended between looks, a person's viewer naming the run's own folder, a process started after the job ended in that folder, a parent that started at the same moment as its child, a read that failed or returned nothing passing as gone, a child that outlived its parent during grace, and the moment between the last read and the signal, which no read closes. Three rounds on proving whose a process is, so claude-2 changed the principle, as for ending shells: the guard ends nothing a job left. `harness/reap.py` only finds and reports. Each leftover built here is a line in guard.log: its pid, when it started, its folder, what it ran, the test that started it (from the `.test` beside its socket or its cache, read as before, bounded and without blocking), and the command that ends it (`kill` and the pids of it and what runs under it), for a person or agent to run deliberately. One tied to the job, or that can't be told, fails the job (70); one nothing ties to it, as a program a person started by hand, is said and doesn't.
- Whose it is decides only that, by the same reads: the job's group while it's still the job's, or the run's own folder by whole components, now only for what started before the job ended, and named plainly (no `..` and no slash after a link); under one of those only through a parent that started strictly before. A process read the same twice whose program couldn't be read, in the job's group or under the job's, is unsure, not gone; what a look found unsure stays so while the same process runs; what's running is looked at in full again through grace, so a child that outlives its parent is still said. `check`, `end` and every signal are gone from reap.py, and harness/x has no pkill. The job itself is still stopped for its timeout or a budget, as before (`stop_tree`, its descendants by number): that's the one signal left in the guard, and Codex's c4ee578d review, 6, says it's racy too.
- Tests, `harness/test_guard_reap.py`: the real-process tests now check a leftover is logged with its command, still running, and fails the job, and that the logged command ends it; the `Report` fixtures over a scripted process table (signals patched to fail the test) cover Codex's: a replacement group whose leader ends between looks, a post-job arrival in the run's folder, an equal-start child, a program that couldn't be read, a child outliving its parent through grace, and `own/..` through a link and a link with a slash. Red against c4ee578d: the fixtures recorded TERM and KILL, and the real ones found the leftover ended. The guard's output in those tests now goes to files, not pipes: the first host of `a & b` holds the guard's output, and the test waited on it for its whole two minutes once nothing ended it. 29 of 29, the fixtures 5 times over; the eval's 8 of 8.
- DESIGN's test-cache paragraph, AGENTS (what exit 70 means and that the guard never signals) and harness/x say so.

## 2026-12-19 · Codex's reaper review, 6 and 7: eval records checked before scoring, and nothing unlisted or too large drops out of the budget

- 6: rescoring took a record's turns as they came, so a lead turn whose words were null or a list passed and reached score, which had replaced the run's check folder and run its checks before joining the words failed and stopped rescoring. `rescore_turns` now checks every turn is an object with words for its agent and what it said before score is called, and a record that fails is reported "not rescored" like any other and left.
- 7: `spending` walked results/ with os.walk, which passes over a folder it can't list, so an unreadable results/superseded gave a whole-looking total and let another paid run start. A folder that can't be listed is now an unread entry, so the summary says the total is "at least" and `one` stops before making a run. The summary's own listing of superseded says it couldn't. `amount` reads every cost: a JSON integer of 400 digits passed the type and sign check and overflowed when added to the total or put in the table; now it, and anything not a finite amount, is unknown, its value cut short in the message.
- Tests, `harness/eval/test_run.py`: a null and a list as a lead's words before a good record; superseded with no permissions; a 400-digit cost among records and set aside. Each was red against c4ee578d (TypeError, PermissionError, OverflowError). 8 of 8, three times over, and `--summary` on the real records still says spent $9.35.
## 2026-12-18 · What needs you is amber everywhere; red is a failure only (#131, 0.39.0)

- The person's call after #127's pick: every sign that something needs them follows approval's amber, and red means a failure and nothing else. The theme's `attention` is now the `approval` amber (dark #E3A93E, was herdr's blocked #F0705F; light #8E5F00, was peach #B34A05, a shade deeper than the pill's #9A6700, which ui-expert measured at 4.30:1 as words on the bar), so the bell, Needs you's filter and count, the Agents' "needs you" chip, workspace chips, "An agent needs you" at the foot and the tabs' dots all turn amber. The dark diff's removed wash keeps the old red.
- Compass's ▲ for a change of plan wore the warning yellow, in light the attention colour itself and in dark a tan beside the new amber: it's now the quiet words' colour, so amber there is only what waits on you (ui-expert, 202-compass-all).
- Uses that meant a failure moved to `error`: Compass's "The catch-up didn't finish" card, a failed run's row, and its two "could not read/verify" notes. A result that didn't beat its bar or didn't hold stays amber, as a finding to look at.
- News (a finished turn or run) wore the yellow of what changed, which in the light theme is #8A5A00, beside the new amber: it now wears the accent (`Theme::news`), as Desktop's unread marks do, on the bell, the Notifications tab's count and the Finished chip. The bell's dot for needs-you stays.
- Tests changed: `the_bell_is_yellow_for_news_and_red_when_something_needs_you` is renamed `the_bell_is_the_accent_for_news_and_amber_when_something_needs_you` (ledger `bell-news-yellow` retitled) and asserts the accent and the amber in both themes; `a_dark_window_wears_herdrs_graphite` pins the foot's words at the amber (they pinned #F0705F); the components test pinning dark attention at herdr's blocked now pins the amber and that attention equals approval in both themes. New ledger entry `needs-you-amber`.
- Scenes, both themes: 141, 142, 145-bell-news(-light), 146-bell-needs-you(-light), m2-agents-urgency(-light, -cells), 201, 202-compass-all, 202-compass-notifications, 213; air clean; ui-expert reviewed and its findings on the colours are fixed. Left as they were, for the lead: the bell's needs-you dot notches the bell and sits 7 px from its count (the existing layout, in the air baseline); the bell drops its dot while Notifications is open (deliberate since 0.25.0); "Decided" on a decision that waits for a yes stays amber, as it waits on you.
- Unverified: no scene shows Compass's moved failures (a catch-up that didn't finish, a failed run), so their red is seen only in code. Desktop draws no needs-you colour of its own beyond #127's pills.

## 2026-12-18 · A shared question reaches an older server as a request for leave (#127 follow-up, 0.39.0)

- Codex's batch 6 review, 3: the server sent a question to a client below 1.21 as Permission, but a window's shared inbox went the other way, in Chrome, always as Question, so a folder whose server runs 1.16 dropped it as unknown and the question vanished from that folder's Notifications. Chrome now maps each item by the server's negotiated minor: Permission below 1.21 and before the Welcome says which (every server reads it), Question from 1.21; once a newer server's Welcome arrives, `send_chrome` sees the change and sends the question again. One rule, `InboxKind::for_minor` in cellix-wire, serves both directions; the server's `for_peer` uses it too.
- Test: `a_shared_question_reaches_each_server_in_a_kind_it_reads` (ledger `notice-question-shared-older-server`), at 1.16, 1.20, 1.21 and the current minor; it failed with the old mapping (Question before the Welcome).
- Unverified: not run against a real 1.16 server binary, only the negotiated minor in the client.

## 2026-12-19 · Four of claude-state's #126 findings, and air between the bell's dot and its count (0.39.0)

- Agents list (14-agents): every row kept room for a state chip after its time, so where no row shows a state the times stood about 130 px short of the row's end, where every other row's last word ends. The room is kept only while some row in the list shows a state (`agents.rs`, `draw_row`'s `states`).
- Code beside the minimap (02-code-other-terminal): the text area ended where the map began, so a long line's letters ran to the map's edge. A column of air (`MINIMAP_AIR`) now stands between them, outside the map's track. The map's pictures found the pane again from the track, so they laid the page out a column short, a third width each frame that pushed the other window's page out of its cache (`two_windows_reuse_their_pages_and_minimaps_until_an_edit` caught it). The air check's known 2 px between the minimap's change marks and the sheet's edge is renamed in the baseline only: it is keyed by line 4's visible words, which now end a letter sooner.
- Quit at the foot (13-quit-hover): its chip was a fixed 1.3 columns either side, leaving the power mark's ink 5 px from the edge; it's now sized as Settings' is, the mark's square and `STATUS_PAD` either side.
- Cell tier pane actions: a narrow strip read "C T  W AI L", AI being short enough for its span while the rest fell to letters. A strip is all words or all letters now, and on cells letters use their own spans (`LETTER_SPANS`, [2,2,2,2,4], as many columns as before) so they stand two columns apart.
- The bell's needs-you dot stood 4.5 to 7 px from its count (ui-expert, 146-bell-needs-you; the lead asked for it fixed rather than kept in the air baseline): the count starts 9 px past the dot's ink, a pixel over 8 so placing it on the grid's units can't take it under, and the ring is cut from the chip's own fill where the chip is filled. The dot still hides while Notifications is open, as decided. ui-expert's review of the pictures found the dot's ring cut the bell's right shoulder away, leaving its wall under the dot to read as an "i" ("Li 1"): the dot now sits 3 px further out on the bell's top right corner with a 1.5 px ring, and the bell stays whole. It also found the bell's place kept a column past its digits (73 px to Settings where every other gap is 54), now as many columns as its digits, and the news count 7 px from the bell, now 9.
- Tests (each failed without its fix where run red: the times 10 columns short, the count 4.5 px from the dot): `with_no_state_shown_the_times_end_at_the_rows_end`, `code_stops_short_of_the_minimap`, `the_quit_mark_has_the_air_settings_has_in_its_chip`, `the_cell_tiers_actions_are_all_words_or_all_letters`, `the_bells_dot_keeps_air_from_its_count`.
- Not done here: #126's terminal match under the Find bar (its own commit next). The light theme's modified amber against needs-you's amber waits on the person's pick (options rendered for the lead).

## 2026-12-19 · A terminal's match is drawn clear of the Find bar (#126, 0.39.0)

- 108-terminal-find: Find over a terminal stands its bar a row under the screen's top, and the match it was on sat under it. At the top of the terminal's text there was nothing to scroll it out from under, so it couldn't be seen at all. As VS Code's editor makes room over its first line while its Find is open, the terminal is now drawn lower, by the rows down to the bar's foot and a row of air, while the match Find is on would be under the bar (`find_lift`, `shown_screen`). Presses and the cursor go by where it's drawn. The program keeps its size, so nothing is told to redraw; its last rows are out of sight until Find moves on or is put away.
- Test: `a_terminal_match_under_the_find_bar_is_drawn_below_it` (red first: the match wasn't drawn anywhere in sight), with a press on the drawn match landing on its line and the terminal back in place after Escape.
- New tour scene `108-terminal-find-first`: Find gone on to the first match, on the row the bar stands over, with the terminal drawn lower. The air check's six findings there are letters beside the found-match boxes, which a terminal draws cell for cell round the word; accepted into the baseline. 11-find and 40-hover-find take the minimap entry renamed in the last commit (its key is line 4's visible words, a letter shorter now); the whole tour will rename it in any other scene that shows that line.
- Next: #107/#108.

## 2026-12-19 · Windows see each other (#108, wire 1.25, 0.39.0)

- Each client says the machine it runs on as it attaches (`Display.machine`; a local link without one counts as this machine). The server tells every view which other windows are attached as they come and go (`View::others`), and each window says so quietly in its status bar when nothing else is said: "Also open in Desktop on studio", the same kind on the same machine counted together ("2 terminals on dev-box"). Desktop's summary carries the list too (`Summary.others`, `Elsewhere`), for its chrome; today Desktop shows it in the bar it draws from the grid.
- Wire 1.25: both fields are named and skipped when empty, so an older peer reads past them; the golden file `wire-1.25.bin` is blessed, and 1.21's is replayed. MINOR is 25 on this branch with 22–24 not in it yet: they land in int-039 first (batch 6 and after), per TEAM-039.
- Tests: `windows_see_each_other_come_and_go` (red first: the terminal's summary listed no Desktop after it attached), `the_other_windows_are_said_by_kind_and_machine`.
- Two real windows: `pty_each_window_says_another_has_the_workspace_open` drives two terminals on one workspace through PTYs; each says the other has it open, and the note goes when one quits (red with the note switched off: it never came). Still unchecked: a Desktop window and a terminal across machines, on the SSH test host.
- Next: #107, once claude-life's #116 is in int-039 (asked claude-2).

## 2026-12-19 · What changed is blue (the person's pick, 0.39.0)

- The light theme's modified brown (#8A5A00) stood all but on needs-you's amber (#8E5F00). Of the two options rendered for the lead, the person picked A: what changed becomes VS Code's blue, deepened to read as words, #2C5DB5 (6.3 to 1 on white), and amber means only needs-you. The dark theme's match is #7DB4F5 (7.2 to 1 on the sheet, 4.7 on a picked row in the sidebar, apart from the lavender accent). It reaches everything `git_modified` colours: the tree's names and folder dots, Source Control's and Review's M, the worktree's "N changed", the gutter's and minimap's marks, a workspace's and a file header's dirty dots, a graph lane.
- What used `git_modified` to mean a warning keeps the yellow: `Theme::warning` (graphite's #d8be87 dark, the attention amber light), which a Context check that warns, its heading count and its file tails, and the setup page's guess now use.
- Tests: `what_changed_is_a_blue_apart_from_what_needs_you` (red first: the light colour was the brown) and `a_warning_check_is_marked_in_the_warning_colour` (red first: dark, the ▲ was in what changed's colour). A picked row in the light sidebar is held to 4 to 1 rather than 4.5: the pick is 4.34 there, where the brown was 4.09 and the added green is 3.76.
- New tour scenes: `13-source-control-light`, `311-agent-worktree-tab-light`, `320-changed-marks` and `-light` (a line edited: the gutter, the tree and the tab). Air: the five findings are the known minimap marks 2 px from the sheet's edge (1 px light), accepted.
- ui-expert: the blue reads as modified and apart from amber, green and the accent. Left for the lead: blue folder and Markdown icons beside blue names and M letters (file-type icon colours, VS Code's own look has the same); the tab's unsaved dot is neutral on purpose, as VS Code's.
## 2026-12-18 · Batch 6 review fixes for the browser checks (#117, items 2, 11, 12, 13, 14)

- A Desktop below wire 1.22 is refused at once for Emulate and Capture, before a pending call is registered; older Computer inputs still go through (`browser_checks`).
- An emulation is kept only once the browser accepted all of it; a failed Reset keeps what was set. Light is now asked for apart from the host's own scheme (`scheme: Option<bool>`).
- Geo validation uses `unsigned_abs`, so `i32::MIN` is refused instead of overflowing.
- A retired forward's port stays reserved and mapped for as long as an open tab is on it (`Tunnel::pages_on`, fed each frame); the 64-port limit only lets go of ports no tab uses. Red proven by disabling the protection.
- golden.rs now writes an Emulate and a Capture task; wire-1.22.bin re-blessed. Unverified: live Chromium, Linux.
## 2026-12-18 · Fixes from batch 6's review (Codex's findings 5 to 9, the state route)

- 5: input waiting for a file's lines is bound to the pane and document it waited in (`Window::waiting_for`). If another window closes that file, or it leaves the pane, before its lines come, what waited is dropped and the status row says so. Typing and a Save went into the file in front after, here another file, and saved it.
- 6: Select All is of the revision it was made at (`DocView::whole` holds it). Once the document moves on, typing over the selection takes what it highlights. Typing over "abc" after another writer appended "xyz" removed all six bytes. A window kept for a restart doesn't carry it.
- 7: a document whose head hasn't come (a tab just picked) isn't taken for an empty one. Its stand-in head has no empty last line, typing waits, and Ctrl+A waits in the queue as typing does. Ctrl+A then x put x in at 0, removing nothing.
- 8: the selection's other end is watched with the caret's line, a wait asks again for either end if it isn't on its way, and `Pane::clamp` keeps the anchor inside a file another writer shortened. Typing over a selection whose start was let go waited for good, every key behind it.
- 9: the server refuses a single line longer than `BATCH_TEXT_MOST` and names its number, file and size in a `Reply` of serial 0. It used to send the line whole in one message, past what a frame holds. The window drops what waited for it and the copy waiting on it. It notes which documents were refused at which watch, so typing on that line again asks once more and is refused again, never left waiting.
- Tests, each red first: `input_waiting_for_a_file_that_closes_is_dropped_and_said`, `select_all_covers_only_the_text_it_highlighted` (removed 6 bytes, not 3), `a_file_not_yet_known_is_not_edited_as_an_empty_one`, `a_selections_far_end_is_asked_for_and_kept_inside_the_file` (the anchor's line wasn't asked for; the anchor stayed at line 50 of 11), `a_line_refused_drops_what_waited_and_says_why`, and the server's `a_line_too_long_for_a_batch_is_refused_and_said` (a 640 KiB batch against a 512 KiB budget in tests).
- Unverified: Linux (the batch's check). Next: finding 10 once batch 6 is on int-039, then wire 1.23.

## 2026-12-19 · A state window's program part (#115, wire 1.23, side branch)

- `state::window::program::ProgramPart` draws one program into the area the window gives it: its screen from the lines held of it by number, through `terminal::draw_rows` as the frame route paints, on the side pane's ground, and drawn as an agent's chat where its tab is an agent's. It holds its own view back through history (the wheel, where the program doesn't take the mouse) and its own selection (a drag, Shift past a program that takes the mouse), copied with Cmd+C or Ctrl+Shift+C. Keys, text, and the mouse where the program takes it go out as 1.23's actions; `resize` gives the program its area's size once each time it changes. `Window::programs` holds the parts and `Window::program_out` turns what they say into messages. The side pane's layout, which places them, is claude-surfaces'.
- Signatures as agreed with claude-surfaces: `draw(&self, look: Look, replica, area, focused, grid)`, `input(&mut self, replica, input, area) -> Vec<Said>`, `watch`, `resize`.
- Tests: `a_program_part_draws_its_screen_and_cursor_in_its_area`, `a_program_part_scrolls_its_history_and_sends_keys_and_mouse_to_the_program`, `a_program_part_selects_and_copies_and_sizes_its_program`. The part was drafted before its tests, so they weren't seen red first.
- Unverified: the server still refuses 1.23's input actions, so nothing typed reaches a program end to end yet; that's next, with Find, pictures and copies. This is on the side branch `claude-state-wire123`, behind batch 6 and finding 10.

## 2026-12-19 · A state window types into a program and sizes it (#115, wire 1.23, side branch)

- The server takes 1.23's `Key`, `Paste`, `Mouse` and `Focus` from a window that reads programs and hands them to the session as the frame route does (`App::state_program_act`): keys through `cellix_wire::key_event`, the wheel and presses at their cells. A program that doesn't take the mouse has its text selected by the window itself, so the server's own selection isn't used.
- Sizing keeps the frame route's rule (tmux's `window-size latest`): the window that acted last sizes the programs. A state window that types, pastes or presses in a program becomes it (`Views::programs_by`). Each program is then given the size its area last asked for with `Resize`, kept per window (`ProgramLink::sizes`), and `fit_dock` stops fitting the pane to a frame view's layout. A frame window's key or press takes it back, and a state window that goes lets go of it.
- Test: `a_state_window_types_pastes_presses_and_sizes_a_program`, a program reading a typed line, a pasted line and an SGR mouse press at its cell, with its size unchanged until the window acts. Red first: the keys were refused, so nothing was read.
- The same test then attaches a frame window: its size stays the state window's until the frame window presses a key, then it's the frame pane's again (red without the hand-back in `App::handle`).
- Unverified: Find, pictures and OSC 52 copies still to come. On the side branch `claude-state-wire123`.

## 2026-12-19 · Find in a program in a state window (#115, wire 1.23, side branch)

- A window's `Find` on a program is answered in its next batch with a `Found`. It holds every match in the program's history and screen, found as the frame route's Find finds them (`cellix_core::pattern`, at most 10,000), by line number, with the epoch of the numbering. `App::state_program_find` numbers them from the oldest history line, `base − history`.
- `ProgramPart::find` asks, and `step_found` steps through what came, from the newest, each way round. A match off the view is scrolled to a line below the area's top, and its lines are asked for. The part marks matches as the frame route does: the one it's on in `current_match`, the others in `found`. Matches from an older numbering aren't marked.
- Tests: `find_in_a_program_comes_back_by_line_number` (red first: Find was refused and nothing came) and `a_program_part_finds_and_steps_through_what_was_found`, written before `find` and `step_found` existed. Its first draft had two mistakes of its own, which I fixed in the test: it expected no watch on the first step, though the part had never watched its view, and it expected a wrap where the steps don't wrap.
- Unverified: Find doesn't follow new output; the window asks again. Pictures and OSC 52 copies still to come. On the side branch `claude-state-wire123`.

## 2026-12-19 · A program's OSC 52 copy reaches the state window that pressed (#115, wire 1.23, side branch)

- A program's OSC 52 copy is still kept only when it follows a key, paste or press within `COPY_AFTER_PRESS`. A state window's key now counts as one, because it goes through `Session::key`. While a state window is the one that last acted on a program (`Views::programs_by`), `App` queues the copy for that window (`Views::program_copies`). Its link sends the copy in its next batch as `Change::Copy`, and the window puts it on its clipboard. Otherwise the copy goes to the frame view as before. `Dock::take_copied` now also says which program copied.
- Test: `a_programs_copy_after_a_state_windows_key_reaches_its_clipboard`, a program that copies "copied text" after a line the window typed (red first: the copy went to no window).
- Unverified: pictures (`Pictures`) still to come. On the side branch `claude-state-wire123`.

## 2026-12-19 · A program's pictures in a state window (#115, wire 1.23, side branch)

- A watched program's pictures (kitty graphics) go to a state window as `Pictures`, placed by line number (`Session::numbered_pictures`). Their bytes go as the frame route's `Bitmap`, ahead of the batch, once each, and only for a picture in the window's view: its screen and the lines it keeps. A window that doesn't watch the program gets nothing.
- Bounds, as the lead set them: each window has a budget for pictures, the frame route's for its link (256 MiB local, 64 MiB remote, 64 KiB in tests). It is kept by the frame route's own ledger (`ledger::Sent`). Past the budget the picture shown longest ago is let go of with `ForgetBitmaps`, and it is sent again when it's shown again. A picture bigger than the whole budget isn't sent. It is placed with `Placed::withheld` saying why, and the program part draws a dashed box of its size with the reason.
- The client fills a drawn window's pictures from what it holds (`Held::fill`), as a frame's are filled; one not held yet isn't drawn. `wire-1.23.bin` is blessed again with `withheld`.
- Tests: `a_watched_programs_pictures_come_by_number_within_a_budget`, `a_state_window_lets_go_of_the_picture_shown_longest_ago_and_gets_it_again`, `a_program_part_draws_pictures_and_says_why_one_is_withheld` and `a_grid_drawn_from_data_gets_its_pictures_pixels_from_what_is_held`. All were written first, but they were red only by not compiling, since `withheld` and `fill` didn't exist. The eviction test's first draft watched lines before the window knew the numbering, and the server rightly drops that interest; the test now learns the head first.
- Unverified: views showing more pictures than the budget at once keep them all, as the frame route does, because nothing shown is let go of. The pictures haven't been seen in a real terminal through a state window. On the side branch `claude-state-wire123`, which is complete for 1.23 once this lands. Next: finding 10, then bring 1.23 onto claude-state.

## 2026-12-19 · A refusal says what it's about (#115, wire 1.23, batch 7's review, 5)

- A refusal not of an action (a `Reply` of serial 0, a line too long to send) named no document. The window dropped every wait: typing and Save waiting in pane A went when pane B's line was refused, and a stale refusal did the same after switching tabs. From 1.23 the server names the document, the watch's generation and the lines (`Reply::refused`, `Refused`), only to a window from 1.23 (`Link::refusals_named`). The window then drops only a wait in that document that needs those lines (each selection end with the line either side), and a copy over them. A refusal under another generation drops nothing. Without the field, from a server before 1.23, every wait goes as before, and the window now adds ": what waited for lines was dropped".
- Also in 1.23, for claude-surfaces: `Question::default` and `Question::cancel`, the answers Enter and Esc give. The server fills them as `None` for now; claude-surfaces fills them and reads them after merging this.
- `wire-1.23.bin` is blessed again with a named refusal and a question carrying both answers. The older files are unchanged.
- Tests: `a_refusal_drops_only_what_waited_for_its_own_lines` covers another file's line, another line of the same file, a stale generation, and the line the typing waits for. Red first: all of A's typing and Save went. `a_line_refused_drops_what_waited_and_says_why` is the fallback, and now expects the drop to be said. `a_line_too_long_for_a_batch_is_refused_and_said` runs at 1.23 and at 1.22: the subject is named to the first and not sent to the second. The server half wasn't seen red, because it couldn't compile before the field existed.
## 2026-12-19 · An Agents list test no longer needs an agent installed (batch 7's Linux check)

- `with_no_state_shown_the_times_end_at_the_rows_end` compared the times' end with the `claude` command under START, which is listed only where Claude Code is installed: the Linux container has no agent CLI, so it failed there with "no command". It now pretends `claude` is installed (`pretend_installed`), as the other list tests do. Red on the Mac with nothing pretended installed ("no command"), green with it.
## 2026-12-19 · The command palette on the state route (#115 step 4)
## 2026-12-19 · A press on a narrow dialog answers with the button drawn there (Codex's batch 8 review, 2)

- The palette's drawing, geometry, matching and list stepping moved out of `palette.rs` into `cellix_components::palette`. That covers the field, each row from its `Parts`, the thumb, `row_at`, `field_place`, `picked_out`, `fuzzy_score`, `command_rank`, `step`, `in_view` and `wheeled`. `runs`, `path_cut`, `raised`, `box_selection`, `caret_nudge_in` and `hidden_before` moved with it, and the frame route re-exports them. The frame's `Palette` keeps its items, filtering, the folder finder and Quick Open, and draws through `Shown::draw`. Of the 17 palette tour scenes, 12 are byte for byte the pictures from before the move, and 5 differ only in the status bar's spinner (130-run-task also in a timeline age). New scenes `09-commands-state` and `09-commands-state-cells` show a state window's palette.
- A state window has a command palette (`state/window/palette.rs`). Ctrl+Shift+P or F1 opens it. While it's open it takes every key and press, under the question. It sends `Action::Command(id)` to the file in front, and does Select All and the next or previous tab itself. The commands picked lately lead its list under RECENTLY USED, as on frames.
- Tests: `the_palette_is_the_same_on_frames_and_on_state` drives both routes with the same keys and presses. It compares the palettes cell for cell and region for region after typing, moving the caret, Down and pointing at a row. It closes them with Esc and with a press outside, then runs Toggle Comment by a press in both. Both files change the same, and RECENTLY USED leads next time. Red before: the state window had no palette. `the_palette_runs_a_command_on_the_file_in_front` checks the acts, the headings stepped over, Select All and the closing.
- Unverified: a state window lists its commands whether or not the server can run them on the file in front, where a frame window lists only what it can run, so with nothing typed the two lists differ. The server's refusal is said on the status row. The person's own keys aren't shown beside the commands, which show the default keys. Pasting into the palette's field and dragging to select in it are on frames only. The recently picked commands aren't saved.
- Next: Comments' and Review's component extraction (threads.rs, review.rs).


## 2026-12-19 · Text boxes and section headings into cellix-components (#115)

- `Input`, `input`, `input_press`, `input_with_air` and `raised_bar` moved unchanged from the app's palette.rs into `cellix_components::palette`, and `section_heading` with `SECTION_SIZE` into `cellix_components::sidebar`. The app's palette.rs re-exports them, so its callers are as they were. claude-gate needs them for Compass's view in components.
- The code moved as it was, so what's drawn can't have changed; the App tests that draw through them prove it, and no tour was taken.
- Next: review.rs's drawing into components, then threads.rs with the markdown body behind a trait.

## 2026-12-19 · claude-state with batches 6 and 7 merged into wire 1.23 (#115, side branch)

- Merged claude-state at 288b43cf, which holds int-039's batches 6 and 7, into `claude-state-wire123`. MINOR stays 23. Both sides' window tests are kept. DESIGN is claude-state's, with the Wire 1.23 bullet and the named refusal put back. The ledgers are joined by id. `wire-1.23.bin` is blessed again; 1.21 and 1.22 are as int-039 has them.
- Batch 7 split the needs-you tab mark into asking for leave and asking a question (#127, #131), and added a cut-short turn. The 1.23 `Mark` a program's tab carries gains `Question` and `Failed`, so a state window can draw what the pane draws. The golden file has a tab with each.
- Unverified: no state surface draws program marks yet; claude-surfaces' side pane will.

## 2026-12-19 · The state route's programs renumbered from wire 1.23 to 1.30 (#115, int-040)

- The person decided that 0.39 ships with the state route opt-in, and that #115's steps 5 and 6 go to 0.40 (#134). 0.39 keeps 1.24 to 1.29, so this work, which said 1.23, is now 1.30: `MINOR` and `PROGRAM_MINOR` are 30, `wire-1.30.bin` replaces `wire-1.23.bin` and is blessed again, and every 1.23 in code, ledger titles and DESIGN now reads 1.30. The entries above keep the number they were written with.
- The mixed-minor tests now pose as a 1.29 peer, the newest 0.39 may reach: `a_window_from_before_programs_is_not_told_of_them` and `a_line_too_long_for_a_batch_is_refused_and_said`.
- This lands on int-040, along with batch 6's review 10 and batch 7's 5 to 7, which only reach the state route. Next: highlighting as 1.31.

## 2026-12-19 · A state window's panes in its own theme (#115, int-040)

- claude-dstate's Desktop scenes showed a light state window with a dark pane body under a light tab row. `Window::draw` cleared to a fixed dark style and the panes drew in fixed styles, while the chrome took the window's theme. The panes now draw from the theme (`Ink::of`): text, line numbers, selection on `theme.selection`, and the mark of a line not here yet.
- Test: `a_panes_body_is_drawn_in_the_windows_theme`, in the dark theme and the light. Red on the old drawing, even in the dark theme, whose selection colour differs from the fixed one.
- The rest of claude-dstate's ui-expert review is open for 0.40. The tab and status rows (font size in a proportional look, status contents, tab icon and underline) are the chrome's, claude-surfaces'. The pane's border, current-line highlight, emphasised line number and scrollbar are mine, after highlighting.

## 2026-12-19 · Highlighting on the state route, wire 1.31 (#115, int-040)

- Wire 1.31 adds `Change::Colours`: a document's lines' runs (`Run`: bytes within the line and a `Token`) at a revision. The server sends them after a batch's text for each line a 1.31 window watches, from the editor's spans (`Editor::spans_now`: inline up to 32 KiB, from the worker past it, none for a large file). It keeps per window which lines it sent at which revision, and resends all of them after an edit.
- The window keeps colours by line (`Doc::colours`), ignores those of another revision, moves them with the lines after a splice, drops those of touched lines until new ones come, and draws them through its theme (`Ink::token`).
- Tests: `a_window_is_sent_its_codes_colours_from_1_31` (red with the server's colours off; a 1.30 window gets none and meets no problem), `colours_stay_with_their_lines_across_an_edit`, `a_documents_code_is_coloured_by_the_windows_theme`. The golden file `wire-1.31.bin` has a `Colours` batch.
- Not yet: a large file's colours (the frame route colours its window from a range parse), and sending only the lines whose colours changed after an edit rather than every watched line. Next: the pane's border, current line and scrollbar from claude-dstate's review, then suggestions and Find.
## 2026-12-19 · The App suite on the state route (#115 step 5's gate)

- `harness/x test-state` runs the lib's tests with `CELLIX_APP_ROUTE=state`. Each test's App is then the server's: `App::draw` (test builds only) draws what a `cellix_components::state::Client`'s window draws from the server's own `state::Link` batches, over a `Pipe` that encodes every message. Keys, pastes and presses go to that window, which reaches the App only through actions the link carries out. `server/state_harness.rs` holds the route. It does what `Core` does for a state client, in the test's thread. An App held by a `Core` stays on frames.
- The waits of tests that never see what they wait for sleep 20 s to 2 min each, so the run goes in guarded parts of 250 tests on 16 threads (`harness/state_run.sh`), about 35 minutes. `target/test-state/gaps.md` lists each failing test with its panic, by surface and owner (`harness/state_gaps.py`, sorted by module, then by name, a first guess). CI's `app-state` job runs the same, `continue-on-error` until step 6, with the list in the job summary.
- First run, on int-039 2655add0: 764 passed, 1,271 failed. claude-surfaces 863, claude-panels 274, claude-state 118, 16 not sorted.
- Test: `the_app_suites_state_mode_draws_and_types_through_a_state_window`. The frame route's Quit and Explorer row aren't on the state route's screen, a typed letter reaches the buffer as the window's action, and back on frames the App draws itself with the edit.
- Unverified: the CI job hasn't run on GitHub yet (no push). The window's clipboard isn't readable by App tests, so a test of copying fails there whatever the window does.
## 2026-12-20 · Settings' drawing into cellix-components (#115)

- The app's settings_page.rs moved whole into `cellix_components::settings_page`, with its 18 tests: sections, filter, cards, switches, keycaps, scrolling, focus and where a press lands. The app's `settings_page` re-exports it and keeps `look`, which was `Found::look`: it asks the PATH, the hooks and `install` what's on this machine.
- What the page lists came along as values: `servers` (the language servers, their ways to install and `Plan`; install's fetching stays in the app as a trait on `Release`), `agents` (the agents Cellix knows and what each is called), and `settings` (the person's own agents, the choices `ask_agent` and `compass_summaries` can name, and `scope_of`). Each is re-exported from where it was. The layouts' `Miniature` is drawn from components; the app's layouts builds one from a layout's cuts.
- Test: `what_was_found_reaches_the_page_as_values`, a `Found` made by hand whose first server needs a command to copy, shows Copy there and Install beside it. Red with the page ignoring the plan.
- Tour: 24 Settings scenes before and after (every section, hover, filter, key search and recording, the layouts' miniatures, light theme, Interface size 90, the left side pane, installs, notifications and scoped agents). 6 are byte for byte the same; in the other 18 the pixels differ only in one glyph-sized patch of the status bar's spinner, and in 17-settings-integrations also an agent's age in the sidebar (2 min, then 1 min). The air check finds the same in both (13-settings-hover's code at a line, from before). No ui-expert pass, as nothing drawn changed.
- Unverified: a state window's Settings, which needs `Found`, the settings' values and the page's state on the wire.
- Next: tasks and to-dos, once claude-gate's b2 (give, wrap) is in int-040.

## 2026-12-20 · The Comments pane's drawing into cellix-components (#115)

- The app's threads.rs moved whole into `cellix_components::threads` (5,950 lines and its 15 tests): the list's head, the cards, the comment being written, the bulk rows, where a press lands, and `Laid`. The app's `threads` re-exports it. `Laid::times` and emoji's `rank` became plain pub, as they're read from the app's tests and picker now.
- A card's Markdown is behind `cellix_components::markdown::Markdown`, as claude-2 chose (plan b): the client gives it as `View::markdown`, with its rows as `PageRow`. The terminal and the frame route give `card_page::Pages`, which lays out with `rendered` and colours code with the grammars, as before; Desktop's state route will give `Plain` (words as written) until rendered Markdown has a light home. `rendered::Figure`, `card_page::link_span` and `char_spans` moved beside it and are re-exported. DESIGN's components section says who fills it.
- A thread's values (`Thread`, `Reply`, `About`, `Remote`, `Sent`, `Validation`, `Verdict`, `Polished`, `Basis`, YOU, ADDRESSED) and the pure quote-finding (`word_changes`, `span_from`, `span_in`, rewrapped and reworded) moved into `cellix_wire::review::threads`; cellix-review keeps load, save, `next_id` and `now` and re-exports the rest. Wire gains `similar`, for `word_changes`.
- Emoji's names and suggestions moved to `cellix_components::emoji` (components gains `emojis`, which brings only phf); the picker stays the app's. `remote::FOLDER`, `DOC`, `slug_of` and `words` moved to `cellix_components::remote`.
- Test: `a_cards_markdown_is_drawn_by_what_the_client_gives`, a card drawn with a stand-in Markdown that shouts and with `Plain`. Red with `paged` ignoring the client's Markdown.
- Tour: 26 scenes that draw cards, before and after (comments, emoji and its picker, pictures, links, selection, reply editing, Review's resolved list, the dock, the Ask answer in Markdown made a comment and on cells, and six remote-doc scenes). 25 are byte for byte the same; 177-code-comment-mark differs only in the status bar's spinner. The air check finds the same two in both, from before (177's code at a line, r8's age beside a line). No ui-expert pass, as nothing drawn changed.
- Unverified: a state window's Comments pane, which needs the threads, the draft and the pane's view state on the wire.
- Next: tasks and to-dos (tasks.rs, todos.rs, agent_task.rs), then settings.

## 2026-12-19 · Review's drawing into cellix-components (#115)

- Review's view moved into `cellix_components::review`: its constants, `Hit`, `Fixed`, `Suggested`, `Discarded`, the branch work types, the list's and cards' rows, and a `View` with every method that draws Review or says where a press lands (61 of them). The app's `Review` keeps the loading (off-thread git reads, a proposal's highlighting, Accept, Commit, choosing a base, turn or file) and reaches the view through `Deref`, so its callers are as they were.
- What Review shows moved into a new `cellix_wire::review` (Change, Comment with `message` and `quoted`, Turn, Waiting, Evidence, Record, Commit, FileDiff and its rows, Hunk, LineUndo, `name_from`), with serde, as claude-gate did for Compass; cellix-review re-exports each from its old path and gains cellix-wire, and wire gains serde_json for `quoted`. `FileDiff::new` and `::stat`, which diff with `similar`, became `cellix_review::file_diff` and `diff_stat`. cellix-components depends on cellix-wire's types only, not on cellix-review, which runs git. The view is generic over a highlighted span's kind with a `colour` function, so it needn't carry the highlighter; whether a hunk is staged is read through an `index` function the app gives it. Test runs come in as the view's own `TestRun` (command and result), since cellix-agent brings a websocket. Undoing a hunk or a line (`rejected_text`, `line_rejected_text`) stays with the app.
- `context::elide` and `elide_in` moved into `cellix_components::measures` (claude-gate takes them from there for Compass).
- `review_draws_a_proposed_change_without_a_repository` draws a `View` from plain data and presses its Accept.
- Tour: 17 Review scenes before and after. Of the 15 taken both times, 11 are byte for byte the same; 13-review and 273-review-discarded differ only in the spinner, 84-git-compare and 89-git-stashes only in the fixture's commit hashes, which change with the time the commits were made. The pictures didn't change, so no ui-expert pass; the air check finds the same in both (89-git-stashes' code at a line, from before). 13-source-diff and 35-hover-review fail on both, before the change too: they wait for docs/PLAN.md in the Changes list, which isn't in the rows shown. Not from this change; left for whoever owns those scenes.
- Unverified: the state route's Review, which waits for the files, diff, index state and test runs in a wire minor.
- Next: threads.rs, with the markdown body behind a trait the client fills.

## 2026-12-20 · 1.31's colours for large files, and only what changed (#115, int-040)

- A file past the highlighter's 2 MiB whole-file limit is coloured on the state route as the frame route colours it: a window of its text at a time around the lines watched, asked of the worker (`Editor::colour_window`, factored out of `large_colours`). Each line is sent once the window holding it is read (`Editor::line_spans`).
- After an edit the server sends only the lines whose colours changed. It keeps a hash of each line's runs per window and moves that record across a one-splice revision by the replica's own rule. The window now keeps colours only of lines it holds (it takes none of a line it doesn't, and prunes them with the text it lets go). Where a splice isn't in what it holds, it moves them by bytes with their chunks instead of dropping them all, so the server knows exactly what the window keeps. A file no highlighter reads is sent none.
- Found by `the_trace_on_the_state_route`, whose 10 MB file went from no colours to every watched line resent per letter (468 B plain against its 400) once large files were coloured. It's back to the old figures, since the file is plain text.
- Tests: `a_large_files_colours_come_a_window_at_a_time` (red before: it never got colours), `an_edit_sends_only_the_colours_that_changed`, `colours_are_kept_only_with_held_lines_and_move_past_an_edit_not_held`.
- Unverified: a large highlighted file pays one extra batch per letter, the colours that follow the worker's answer. Next: merge int-040 batch 2 (claude-surfaces' tabs, tree and question) and start the side pane on it.
## 2026-12-20 · A Desktop state window reconnects and resizes over a slow link (#111)

- Two tests now run Desktop's state route against the real CLI, behind a link 300 ms slow each way. The main test's setup moved into a shared `Bench` for this.
  - `desktop_state_window_keeps_its_place_across_a_slow_reconnect`: the link drops after a scroll to row 016. The window keeps its last grid, stale. Over a new link as slow, every frame until the new server's lines are drawn shows row 016 at the top, never the file's top or an empty pane.
  - `desktop_state_window_resizes_from_the_lines_it_holds_over_a_slow_link`: smaller, the window lays out the lines it holds in 0.11 ms. Taller than before, it shows the held lines in place in 0.53 ms, and the rest come after the round trip, never a wrong line on the way. Debug build, measured to the grid.
- Both passed at once, because the code was already there. Red was shown by breaking it: with no kept place carried, the reconnect showed row 001; with no redraw on resize, the grid kept its old size.
- Desktop's Clippy, with its tests and `cli-smoke`, passes for Linux in the Linux check's image (claude-2 asked, after batch 8 broke there).
- Next: pictures (`held.fill` and a redraw when a bitmap comes), once claude-state's side pane places programs in the window.
## 2026-12-19 · Compass's values move to the wire (#115 step 5, Compass (a))

- claude-2 gave claude-gate Compass on the state route and chose where its types go: `cellix-wire::compass` (option A), with cellix-review re-exporting them, so cellix-components never depends on a crate that reads files. 67 types moved: `Project` and everything it holds (events, needs, runs, research, manuscript, scoreboard, the brief's values, the runtime's drafts and reviews, `brief_actions::State`, `brief_synthesis::Saved`, `compass_ask::Asked`), with their pure methods and the helpers those read (`lower_is_better`, `number`, `join_names`, `is_false`, `DRAFT_WORDS`). Callers don't change.
- What reads cellix-review's own logic stayed there as traits on the moved types: `Weigh` for `Research` (the scoreboard's rules) and a private `Build` for `Brief` (the harness file's name). Types that only derived `Serialize` derive `Deserialize` too, and fields skipped when empty read back as empty.
- `commit_times` and `stands_read` now cross the wire, since the view reads the first commit. `cellix compass --json` removes them, so its output is unchanged. `engineering` isn't sent.
- Test: `a_projects_values_cross_the_wire_unchanged`, a research product with a paper, runs, a published row and a note waiting, with its brief and its drift, through the wire's own encode and decode. Red first: the commit times and `stands_read` came back empty.
- The 16 tests nobody's list placed are placed by reading them (`harness/state_gaps.py`'s `PLACED`), and Compass's 79 list under claude-gate.
- Next: (b) the view into cellix-components, frame route pixel-identical; (c) `Object::Compass` and its actions on 1.32, and the state window's Compass.

## 2026-12-20 · The side pane on the state route (#115, int-040)

- A state window shows the workspace's programs in a side pane at its right (`state::window::side`), with the frame route's widths (46%, at least 40 columns, leaving the editor 44; dragged, 24 each side). It is taken off the window's right before the editor's area is laid out, so claude-surfaces' splits divide what's left, and the status row runs under both. The strip is the shared `tabs` strip, with a program's icon as its mark (`tabs::Mark::Program`, the room a file's mark takes). `program_icon` moved to `cellix_components::icons`, and dock.rs re-exports it until the frame route's callers move. Only the program in front is watched, at the body's size, and the others are let go (`ProgramPart::unwatch`).
- A press in it gives it the keyboard: keys and pastes go to the program, and the editor's caret is drawn unfocused. Ctrl+J brings it or puts it away, as on the frame route. With no program, Ctrl+J asks the server for a terminal (`toggle_terminal`, sent to the file in front, since the server runs palette commands on a file). The line between them drags. Below 70 columns the pane takes the window while it has the keyboard. A question over the window still takes keys and presses first.
- Two server tests about program pictures watched a program by hand from a window that now watches it itself, sized to its side pane. That reflowed the program under them, so a picture scrolled off. They put the side pane away (`StateClient::side_away`) before the program starts.
- Tests: `a_window_shows_its_side_panes_program_beside_the_editor`, `the_side_pane_takes_the_keyboard_when_pressed_and_ctrl_j_puts_it_away`, `the_side_panes_line_is_dragged_and_a_question_comes_first`, `ctrl_j_with_no_program_starts_a_terminal_in_the_side_pane` and, through the server, `ctrl_j_starts_a_terminal_a_state_window_shows_in_its_side_pane`. That last one would have caught Ctrl+J's first version, which sent the command to the shell and was refused; the tour found it first.
- Tour: `108-terminal-state` and `108-terminal-state-light` (the window with `CELLIX_STATE=on`). The air check found nothing new. The ui-expert's review moved the program's text a column off the line, level with its tab's icon.
- Not yet: the review's other two findings. The editor's code runs to the line with no padding, which is claude-surfaces' pane, told. The dark line is faint, which comes with the pane border next. The strip has none of the frame route's `+`, maximise or icon row. Desktop draws the pictures once it fills a drawn window (claude-dstate). Next: the pane's border, current line and scrollbar from claude-dstate's review, then 1.33 (Find and suggestions), then merging int-040 batch 3.
## 2026-12-20 · Compass's views read through a Source (#115 step 5, Compass (b1))

- `cellix_components::compass::Source` is what Compass's views (sidebar, page, All projects) ask of it: projects and what's tracked, the tracked project of a folder, briefs, drifts, figures, the running catch-up, a preview, and its agents' state. The window's `Compass` implements it. A `Replica` holds what a server sends a state window, built by `Compass::replica`, which finds each folder's tracked project on the server. `Running`, `Waiting` and `LocalBrief` moved to `cellix-wire::compass` with the rest, and `now_ms` to components.
- The view's code is unchanged apart from reading methods for fields, so the frame route draws as before: the 99 Compass tests pass unchanged.
- Test: `compass_draws_a_replica_of_what_it_read_as_it_draws_itself`, a tracked research project whose sidebar, page (with its research table) and All projects draw equal grids from the Compass and from its replica. Red first: it didn't compile before `Source` and `Replica` existed.
- Not yet: the view's files are still in cellix. They move to cellix-components (b2) once claude-panels' palette pieces (a0fd2c20) and threads::wrap_in reach int-040; `give.rs` and `elide` move then too. No tour for this one: it draws nothing new, and b2's move is toured before and after.

## 2026-12-20 · Compass on the wire at 1.32 (#115 step 5, Compass (c1))

- Wire 1.32: `Object::Compass` and `Change::Compass` carry `cellix_wire::compass::Shown`, which is what Compass read and is doing, whole, but for figures' pixels. `Action::Compass(Press)` carries the window's presses on `COMPASS` (id 3). The golden conversation holds a snapshot, a batch and five presses, and `wire-1.32.bin` is blessed.
- The server's `server/state_compass.rs` (`CompassLink`, on for a hello of 1.32 or later, `COMPASS_MINOR`) sends Compass in the first snapshot and again when it changed. It looks at most every 250 ms and after each press. `app/compass_state.rs` runs a press through the same handler the window's own press uses. Track and Preview carry whether research is picked, since that's the window's state. The components replica holds it as `replica.compass`.
- Tests: `compass_comes_to_a_state_window_and_its_presses_act_here` (track from the window, an agent's note comes as a need, its yes clears it on both ends) and `a_window_from_before_compass_is_never_sent_it` (1.31: no kind, no object or change as what's tracked changes, and its press is refused). Red first: neither compiled before the wire had Compass. The second fails with the gate removed.
- MINOR is 32 here. claude-state's 1.31 (colours) is still to come, so whichever lands second re-blesses `wire-1.32.bin` with both. Nothing draws the replica's Compass yet: the state window's part comes once the view is in components (b2). Every 1.32 state window is sent Compass, whether it shows it or not.
- Next: c2, the brief's actions (they carry the window's selection), and the window's Compass page, tab and sidebar after b2.

## 2026-12-20 · A Brief's presses on the state route (#115 step 5, Compass (c2))

- `Press::Brief { root, preview, press }` carries Refresh, Write, Evidence, Give (to the default agent), one recommendation's Request, Defer, Ignore, Restore or Schedule, and those on a selection with the recommendations as the window saw them. `Press::Ask` carries a question. `wire-1.32.bin` is re-blessed: 1.32 hasn't shipped.
- `brief_hit` is split. The window keeps what moves its own view of the Brief (select, select all, Show all, expand). The rest is `brief_do`, which takes the project, whether it's the preview, and the selection, so a state window's press and the window's own run the same code. The frame route's 130 Compass, brief and give tests pass.
- Test: `a_state_windows_brief_presses_act_on_the_servers_compass`, on a workspace's preview: evidence opens in the workspace's tabs, Refresh reads the changed proposal, an action does nothing as in a preview, and a deferred selection is refused. Red first: it didn't compile before `Press::Brief`. A tracked project's Request and Ignore can't be tested here. `brief_actions::apply_many_with` reads the machine's own tracking file (`Tracking::load`), and tests keep tracking in memory: the press reached it and it answered "no longer tracked". The frame route has no such test either.
- Not sent yet: Give's menu of agents and Discuss, which open surfaces of their own (a menu, a comment draft). Asking from a state window also clears a question being typed in the server's own window.
## 2026-12-19 · A start keeps its name until it has seen its host fare, and a host that started its program never fails leaving it running (Codex's recheck of 259c30a9)

- 1: a start keeps the lock it made open (`Reservation`) until it knows how its host fared. It takes a host that answers at the name for its own only while the lock there is still that one, checked before and after it connects, and when it gives up it lets go only of that one, and only once no host holds it. A host that fails before it answers takes away only its own socket: the name, notes and lock are its start's. A host that failed used to take them all away, so the name was free while its start still looked there. The start could then reach another start's host there, or take that start's reservation away. A name where a look fails other than "not found" is passed over.
- 2: a host does all that can fail before it starts the program: reading the notes and putting them back without the environment, the terminal, and its reader and writer. After that come only the pid (now checked: a directory at `.pid` let a start answer with no pid) and listening. If either fails, the host ends the program through its own handle and waits for it. It writes `launched` in the lock first, so the start returns an error `hold::launched` recognises, and App doesn't fall back to running the program itself a second time. A host whose notes couldn't be written back used to leave the program running, its socket taken away. No host error is left after it listens.
- 3 and 4: the hold tests' teardown (`EndHeld`) ends only the hosts it was given, through the connections it made to them. It no longer goes through the folder, chmodding and sending a stop to whatever was at a path, a replacement or a link's target. Each waits for its connection to close, with a deadline. The PTY tests' `StopServer` and Desktop's `stop_held` skip links. They wait on the connection they sent the stop through closing, not on what's at the path. A look at what runs (`left_running`) connects without waiting (`answers`), as a connect to a full queue waits for good on Linux.
- 5: `EndHeld`'s connection only watches, and a thread reads everything it's sent. It no longer counts as someone looking at the program, and output left unread no longer gets it let go before the teardown uses it.
- The waiter (`Program::wait_with`) never waits under the lock a signal takes. Where `waitid` can't tell, it asks again every 100 ms, so a stop still reaches the program.
- Tests: `a_host_that_fails_before_answering_leaves_its_name_to_its_caller`, `a_host_that_cant_write_its_notes_never_starts_the_program`, `a_start_whose_program_ran_ends_it_and_says_so_when_its_host_fails`, `a_tests_teardown_leaves_another_at_its_hosts_path_alone` (a replacement at the path and a link to another), `a_tests_teardown_outlasts_output_nobody_reads`, `a_look_at_what_runs_never_waits_on_a_full_queue`, and the host's `a_start_reaches_and_lets_go_of_only_its_own_name` and `a_program_whose_end_cant_be_told_is_still_stopped`.
  - Each failed against the code before (the last two with the old identity check and waiter put back).
  - The full-queue one can fail only on Linux: macOS refuses a connect to a full queue at once.
- Unverified: Linux (the batch's check).

## 2026-12-20 · A start never runs a program twice, and only a host that says its token is taken for one (Codex's final noend review)

- 1: a start that doesn't reach its host gives a plain error only once the host is seen to have ended and its lock says it started nothing. A start that gave up waiting, or whose name is another's by then, now says its program may be running (`hold::launched`) and App doesn't run it again: the person chooses. A timeout used to give an ordinary error, App ran the program itself, and the late host started it as well. The host says `launched` in the lock before it starts the program, checked, and takes it back only if the program couldn't be started. A lock that can't be read says nothing either way. The pid is written without waiting and never through a link: a FIFO there held the host up after its program had started.
- 2: each start makes a token, kept in the notes, and its host says it first on every connection (an `n` frame, which a Cellix from before ignores). `Held::connect` reads the token from the notes, and `Held::connect_as` takes it in hand. Either refuses anything that isn't a socket itself, makes the connection and hears the token within five seconds, and refuses a host that says another. A listener put at a start's path, or a link there to another's host, with the start's lock still in place, was taken for its host and got its input and its stop. The host binds at a name beside its socket and links it into place, which fails rather than take another's. Notes from before tokens name none, and that host is taken as before.
- 3: a look at what runs never follows a link at a socket's path, and rejoining goes through `Held::connect`, so a link to another workspace's host is never found or stopped.
- 4: a program Cellix runs itself, with no host (`dock::Owned`), is held behind a lock its waiter looks through, and a stop hangs up on it only while it's unreaped. portable-pty's killer signalled the pid after the waiter had reaped it, by then perhaps another program's.
- 5: the host opens its log (without waiting, never through a link, optional) and starts every thread it serves with, each through `Builder::spawn`, before it listens. A FIFO at the log held a host that had answered, and it never served. A failed look at whether the program has ended is no end: only one saying it has, or ECHILD, is (in the host and in `dock::Owned`).
- 6: `EndHeld` stops a host through the connection the test was given (`Held::stopper`), takes its process from that connection (`Held::peer_pid`), and keeps a watching connection only where the host at the path says the token it was started with.
- 7: the PTY tests' `StopServer` and Desktop's `stop_held` follow no link above or in the cache and reach only a host that says its notes' token first. Anything else at a session's path gets no stop.
- 8: notes, logs and agents' word are read without waiting, never through a link, only from a plain file and within a bound (`read_plain`), in the look at what runs, in putting aside, in what stopped, in `job_beside`, and by the host.
- Tests: `a_start_that_gives_up_waiting_says_its_program_may_run`, `a_host_that_cant_write_its_programs_number_says_it_ran`, `a_start_takes_only_its_own_host_at_its_name` (a listener and a link, lock in place), `a_look_at_what_runs_never_takes_a_host_through_a_link`, `a_host_whose_log_cant_be_written_serves_all_the_same`, `a_tests_teardown_registers_only_the_host_it_was_given`, `a_look_at_what_runs_never_waits_on_its_notes_or_a_full_queue`, the host's `a_failed_look_at_the_program_is_no_end`, dock's `a_program_of_cellix_own_is_never_signalled_once_it_ended`, pty's `a_tests_teardown_reaches_only_its_own_hosts` and Desktop's `stopping_what_a_test_left_reaches_only_its_own_hosts`. Each failed against the code before.
- Decision for review: notes from before tokens (hosts left running by an earlier Cellix across an update) are joined without a token, as before. Refusing them would leave those programs unreachable until they end.
- Unverified: Linux (the batch's check). The full-queue half of the last hold test can fail only on Linux.

## 2026-12-20 · Only what proves nothing ran is run again, and what an earlier Cellix left is stopped only once the person says (Codex's review of d7a28be9)

- 1: a host from before tokens is joined without one only when its notes have no `id` field at all. A wrong or `null` one is refused: serde had read both as none. It must also be a socket itself of this user's, right in the workspace's own hold folder (`Held::connect_in`, used by rejoin and the broker), which must be private and this user's. claude-2's decision: refusing such hosts would strand programs the person started, so they're joined, but never stopped without asking. A session joined that way counts as busy (`Session::left_by_earlier`). Closing its tab asks, and says an earlier Cellix left it, though its shell waits at its prompt. `cellix server stop --yes` asks, or refuses away from a terminal, rather than stop it. An agent's Stop is refused, and its parent's end leaves it.
- 2: a hold folder that's a link, or one in a folder that's a link, is never looked through, joined through or started in (`own_folder`, `ensure_private`). A link to another workspace's folder found its genuine hosts, whose tokens agreed, and its Stop ended them.
- 3: a start runs the program itself only on proof that nothing ran or can: it holds its name's lock again (`Reservation::claim`) and the lock says nothing started. An inconclusive look at whether the host runs, as a failed `launchctl list` on macOS, or a launcher error after its grandchild may have started, used to let it run the program a second time. The name and notes are let go only after that claim, so a host that comes later finds nothing to run.
- 4: the host binds at a name beside its socket made with a random part, which nobody can foresee, and only where nothing is. It takes away only that name, and only while it's the socket it bound. The old `n.bind` was taken away whatever was there.
- 5: each connection's threads are spawned fallibly (`Outbox::try_new`, `Builder::spawn`), and a connection is told who answered only once they run. One whose thread can't be had is let go, and the host and its program go on. A failed spawn there used to bring the host down with its program. In debug builds, `<name>.refuse` beside a socket fails a connection's writer (1) or reader (2) once, for the test.
- 6: the PTY tests' `StopServer` and Desktop's `StopWhatRuns` and `stop_held` check first that the cache is a folder itself of this user's, before `server stop` or any look.
- 7: five seconds covers the whole connect and greeting, however slowly the token comes. The token's length must be the expected one. Desktop's teardown gives all its handshakes two seconds together.
- Tests: `notes_that_name_a_token_that_isnt_one_are_never_joined_without_one`, `a_host_from_before_tokens_is_joined_only_in_its_own_private_folder`, `a_look_at_what_runs_never_goes_through_a_linked_folder`, `a_host_never_takes_away_what_another_has_beside_its_name`, `a_connection_the_host_cant_serve_is_let_go_and_the_program_runs_on`, `a_host_that_says_who_it_is_too_slowly_is_given_up_in_five_seconds`, the host's `a_start_whose_host_holds_its_name_is_never_said_to_have_run_nothing` and `only_a_private_folder_and_socket_of_ones_own_are_joined_without_a_token`, `yes_never_covers_what_an_earlier_cellix_left`, App's `what_an_earlier_cellix_left_is_stopped_only_once_the_person_says`, pty's `a_tests_teardown_never_goes_through_a_linked_cache`, and Desktop's `stopping_what_a_test_left_never_goes_through_a_linked_cache` and `stopping_what_a_test_left_keeps_to_its_time`. Each failed against d7a28be9.
- Changed test: `a_start_that_gives_up_waiting_says_its_program_may_run` is now `a_start_that_gives_up_waiting_never_lets_its_program_run_twice`. A start that gives up before its slow host has taken the lock now claims the lock and lets the notes go, so the late host runs nothing and the plain error is right. The test checks either way that the program runs only once.
- Left as it is: a same-user process that swaps a folder between the look and the use. The checks are on each path before it's used, not on descriptors held through.
- Unverified: Linux (the batch's check). macOS's `launchctl` lookup is unchanged; the claim makes its answer matter only for when a start stops waiting.
- At 20 columns the Save question's buttons were laid out from the right with saturating sums, so [Save] and [Don't Save] piled up from column 0 under [Cancel], which was painted last. A press took the first match, so a press on the visible C of Cancel answered Don't Save and threw the edit away; n did the same, for a Don't Save no one could see.
- `App::confirm_buttons` now leaves out the leftmost buttons that aren't the safe one (`Confirm::safe`: the `Choice::Cancel` button, or Don't allow on the browser's question) until a row fits inside the dialog's two columns of air, and gives each shown button with its index. Presses, hover, the pick drawn and the keys all use those same places, and Enter on a pick left out takes the safe one. With no safe answer, a row too narrow shows no button.
- This is the default route's fix alone, from int-039, so it can land before the state route's findings. claude-surfaces has the same fix in the shared `cellix_components::dialog` (ecf47f71), which takes this one's place when they merge.
- Test: `a_narrow_dialog_answers_only_with_the_buttons_drawn` closes an edited file at 20 columns, checks Cancel is drawn whole and alone, presses its C, then tries n, s and Right then Enter: the edit is kept and never saved. Red before: the press on C discarded it.

## 2026-12-19 · Dialogs answer only with what the window drew, and no letter loses work (Codex's review of a8cdda61)

- Codex held a8cdda61 on four frame-route cases, each red first:
  1. A press or Enter after a resize resolved against the new layout before it was drawn: the C of Cancel at 20 columns was Don't Save at 26. Each view now keeps the dialog as it last drew it (`View::dialog_drawn`: its question, its buttons where they stood and the pick); a resize leaves it stale, and keys and presses do nothing until it's drawn again. Enter answers with the pick drawn, or a safe one picked since.
  2. At 26×4 the buttons' row was below the window but still took n, d and Right+Enter. A row below the window has no button that answers.
  3. At 44–46 columns `a` named Always allow once Allow once was left out of the row. A letter now names the same button at every width and does nothing when that button isn't drawn.
  4. `n` meant the second button, so on "Discard changes?" it deleted an untracked file. `n` now means the Don't button (Don't Save, Don't allow), else the safe one. With claude-2's agreement no letter answers with what loses work for good (`Choice::loses_work`), but `n`'s Don't Save, the Save question's own.
- Tests: `a_press_or_enter_after_a_resize_waits_for_the_dialog_drawn_at_the_new_size`, `buttons_below_the_window_take_no_keys`, `a_letter_never_grants_more_than_it_names` (all widths 44–70, with and without the project button, through `ask_for_site_access`, which puts the real question with a job that takes the answer) and `n_never_discards_where_the_question_has_no_dont` (22, 23, 40, 100 columns).
- Tests changed, since the shortcuts they used are gone on purpose: six answered a question that loses work with its letter (d for Discard, Drop and Delete, y for Delete, o for Overwrite, r for Remove Anyway). They now press the button as drawn (`App::press_button`), and check the letter alone does nothing. Two pressed Right then Enter with no draw between; they now draw before Enter, as a window does.
- Next: show the letters that work on the buttons, as claude-2 asked, then the same rules in claude-surfaces' shared `cellix_components::dialog`.

## 2026-12-19 · A dialog answers only once its window shows it, and no letter does what can't be undone (Codex's recheck of b57541d0)

- Codex's recheck found three more ways, each red first:
  1. A dialog never drawn in a window took Right then Enter: each key synthesised a layout from the state as it stood, so Don't Save or Always allow could be picked and accepted unseen. `confirm_seen` now gives only a layout the window shows; before that, no key but Escape answers, arrows included.
  2. On the server, a resized dialog's new layout counted from the moment it was drawn, while the client still showed the old one. The app now keeps each layout drawn by number (`DialogDrawn::drawn`, a few deep so frames in flight don't starve it), the server keeps which frame carried which (`Client::dialogs`), and an Ack makes that layout the one shown (`App::dialog_shown`). A Redraw forgets frames in flight. A window this process draws shows what it draws (`App::shown_on_ack` false).
  3. Letters still ended a review with its drafts, replaced files on export, paste and receive, overwrote a review, posted, and stopped what runs. `Choice::loses_work` is now a match over every choice: no letter for anything that can't be taken back, but n's Don't Save. Merge keeps its letter: it puts commits on main that git takes back.
- Tests: `a_dialog_not_drawn_yet_answers_no_key`, `no_letter_answers_with_what_cant_be_taken_back` (each choice first and second, its first letter and y), and the server's `a_press_counts_against_the_dialog_the_window_has_shown` (resized from 20 to 26 columns, the frame withheld, a press where Cancel's C was answers nothing, then Cancel as shown cancels).
- Tests changed: fourteen answered a dialog they never drew, or by a letter now gone (s for Stop and Quit, r for Remove). They now draw first, as a window does before anyone can answer, or press the button; the state test that sends a key straight to the server's app has the window show its dialog first (`App::show_dialog`, test only). `the_buttons_by_selected_output_stand_twelve_pixels_over_it` failed once under load and passed alone, unchanged.
- Next: the underlined letters, then all of it in claude-surfaces' shared dialog.

## 2026-12-19 · A frame is acknowledged once it's on the screen (Codex's batch 8 review, 3; 8.S3)

- Both clients acknowledged a frame as they took it in, so the server counted a question or a dialog's buttons as shown before they were painted, and a key could answer what the person had not seen. The terminal client now keeps the last frame taken in (`Remote::unacked`) and acknowledges it after the loop has written a whole screen (`Space::presented`); a frame at a size the window no longer has is acknowledged as the resize goes, since it will never be presented. Desktop keeps it the same way (`CellixView::unacked`) and acknowledges it in `show`, after the paint, asking egui for a repaint when one comes in.
- A Desktop view not painted since its last poll (`CellixView::painted`; every tab is polled each update) is behind or minimised: it takes no keys, so it still acknowledges frames as they come and is current the moment it's shown. Holding them back instead stalled every Desktop test that drives a view without painting it, and would show a stale frame for a round trip on each tab switch.
- Tests: `a_question_taken_in_answers_only_once_presented` (an in-process server's Save question, taken in but not presented, answers no n; presented, n is Don't Save) and Desktop's `a_view_acknowledges_a_frame_once_painted_and_one_behind_as_it_comes` (a fake server: a painted view's next frame has no Ack until it's painted again; a view behind acknowledges at once).
- Test changed: `a_workspace_held_in_process_shows_what_its_app_draws` drew the in-process server's window without presenting it, so the server stopped at three frames in flight; it now presents what it draws, as the terminal does.
- Unverified: a real terminal under a scroll glide, which skips presenting some frames and acknowledges them at its next present.

## 2026-12-19 · No acknowledgement but of what's on the screen, under the input before it (Codex's final recheck of 73aec456 and c8b4c93c; wire 1.27)

- Codex's final recheck held both commits. claude-2 chose four, plus Codex's 2, 7 and 8; each red first:
  1. Layout numbers restarted for each question, so A's late acknowledgement named B's first layout. They now come from `DIALOG_LAYOUTS`, never restarted, and the server binds one only to a frame that carried it (`Client::dialogs`).
  2. A new question in the pixels already sent was bound to the last frame and shown at once. Now no frame carries it, so the sender restarts and a whole frame goes as an echo (`Client::dialog_question`).
  3. Desktop sent the Ack in `show`, ahead of that update's own input. It now parks it (`shown_ack`) and sends it as the next update's poll starts, with a repaint asked for. A view coming back from behind drops the input of the update it comes back in (`came_back`).
  4. The terminal acknowledged a screen with Notifications or the workspaces page over the workspace. `Workspaces::presented_frame` gives no frame while a layer covers it, and the loop holds the Ack until keys already waiting in the terminal have gone.
  5. A Resize in the same cells (a font or interface size) left the pending layout, which the Ack after it then showed; the server now forgets every layout on any Resize (`App::forget_dialog_layouts`). A workspace behind kept its held Ack through a resize and stalled; its resize now gives the credit back.
  6. Accept All in the PDF and Show Them overwrite the export's files: no letter (`Choice::loses_work`).
  7. Ctrl+N counted as n: a letter answers only without Ctrl or Alt.
  8. Older clients acknowledge on receipt. Wire 1.27 adds `Caps::acks_shown`; without it a window's keys answer no dialog but Escape, its buttons still do, and its dialog says "Use the buttons: this Cellix is older than the server." `wire-1.27.bin` blessed, and the 1.22 golden's Hello reads as not offering it.
- Tests: `an_old_acknowledgement_never_shows_a_new_question`, `a_new_question_in_the_same_pixels_waits_for_a_frame_of_its_own`, `a_resize_in_the_same_cells_leaves_no_layout_to_answer`, `an_older_window_answers_a_dialog_by_its_buttons`, `a_letter_with_a_modifier_answers_nothing`, `a_frame_taken_under_a_layer_isnt_acknowledged`, `a_workspace_behind_resized_gets_a_frame_at_its_new_size`, Desktop's `the_input_of_an_update_goes_before_its_frames_acknowledgement`, and the PDF pair in `no_letter_answers_with_what_cant_be_taken_back`.
- Tests changed: the test clients (server tests, the state harness, the codec test) say `acks_shown`, as they acknowledge what they take; `a_view_acknowledges_a_frame_once_painted…` reads the Ack after the next poll. Desktop's `desktop_rasterizes_code_with_its_own_font` sent Cmd+Shift+8 to the view while Settings still covered it, which no real input can do (Desktop forwards input only while painting the view's tab); it now shows the view again before the shortcut. The covered-layer test first drove Esc and n through an in-process server, which never drew the question under the layer (it learns of the layer at once), so it checks the held acknowledgement instead.
- Unproven: the terminal's hold of the Ack while keys wait. A PTY test can't make it fail deterministically: the loop reads the tty (`wait_for_input`) before it takes the server's frames (`spaces.poll`), so a key already waiting when a frame arrives, the tty stopped or written in one go with what raises the re-ask, is sent before that frame is even taken, with or without the hold. The case the hold covers is a key that lands in the tty between taking a frame and writing it to the screen, a window no write from outside can be placed in. The underlined letters wait, their patch kept.

## 2026-12-19 · A retired port stays out of reuse even when its rebind failed (#117, batch 7 review 8)

- A retired forward whose port couldn't be rebound is retried at each top-up, and the allocator turns away any port a retired route or an open tab is on, held or not. Test `a_retired_port_whose_rebind_failed_is_still_kept_out_of_reuse` (competing listener makes the rebind fail); red seen with the retry and the filter switched off. Lands with the marker.

## 2026-12-19 · A tab that is emulating says so, and Clear is one press (#117 item 2)

- Desktop: a 28 px strip under the toolbar reads "Emulating 390×844 · dark" with Clear, drawn while the tab's emulation isn't the default. Clear empties the tab's state, so the next action starts without it. Cells: the status bar says "Emulating … · Clear" after an action leaves a tab emulated; pressing it clears the kept emulation of the browser's tabs. It goes when the browser tab closes.
- Tests, both seen red: `an_emulated_tab_says_so_and_clear_is_one_press` (Clear forced off) and `a_tab_that_is_emulating_says_so_on_the_bar_and_one_press_clears_it` (the clear call removed).
- Unverified: tour and Desktop scene pictures and a ui-expert review of the strip and bar text (air rule), live Chromium. Next: the sweep verb.

### 2026-12-19 claude-browser: pictures of the emulated-tab strip (#117)
- Two Desktop scenes, `browser-emulating` and `browser-emulating-light` (a 390×844 dark tab), taken with `harness/x scenes`; air check 0 new.
- `ui-expert` found the strip's text and Clear off the driving bar's edges, Clear without a button look, and no layering. Fixed: the label starts where "Claude Code" does, Clear ends where "Take over" does and is in the accent with a hover fill, a phone outline and a hairline, "Emulating" dim and the values primary. Retaken pictures read right.
- Unverified: the cell tier's status-bar marker has no tour scene (it needs a terminal-browser tab that is emulating, and the tour has none); it is proved by `a_tab_that_is_emulating_says_so_on_the_bar_and_one_press_clears_it`. Narrow-pane wrapping of the strip and several settings at once are not pictured.

### 2026-12-19 claude-browser: CLI emulate, capture and sweep (#117)
- `cellix browser emulate size|scheme|motion|forced-colors|print|cpu|offline|network|geo|timezone|locale|reset` and `capture full|element` reach the wire verbs; picture paths stay off the wire. `cellix browser sweep URL --out DIR [--sizes ...] [--schemes ...]` opens a tab, emulates, navigates and captures each cell, writes `DIR/manifest.json`, reports a failed cell alone, then resets and closes its tab. Phone widths (≤ 480) ask for mobile, touch and 3x.
- Red seen: a failed cell made to abort the sweep failed `a_failed_cell_is_reported_alone_and_the_tab_is_left_clean`; restored, it passes.
- Unverified: a sweep against a real page (the live Chromium proof is still the gate); the sweep opens a visible tab until background tabs (item 6) land.
- Next: audits (console and network failures, axe, layout shift), the skill recipe, background tabs, live proof.

### 2026-12-19 claude-browser: claude-review on cbdceb14 (#117)
- High: Desktop's DevTools session lasts as long as the tab, so Clear that only emptied Rust state left the page emulated. A new shared `cdp::Kept` is the tab's state: Clear empties it and bumps an epoch at once (the strip goes), an action that began earlier cannot write its older state back, and the reset goes to the live session behind any action in flight; if the browser refuses it, the old state is restored so the tab still says it is emulating. A part-failed emulate now resets the session and applies the previous state again. Red seen for each: no epoch check, no restore, and the half-applied viewport before the rollback.
- Medium: the terminal marker had no place once the agent was driving; the bar now reads "<status> · Emulating … · Clear" and a press on the emulation's words clears while the rest takes over. Red seen with the old rule.
- Lows: Clear and the summary are scoped to one browser's port (red seen: clear-all took another browser's tabs); a browser that exits drops its kept entries (red seen); the phone icon shows only for a mobile viewport.
- Not done: a scene on a page that shows the emulation: that is the live Chromium proof (the gate). Desktop's FFI Channel path (`chromium::clear`) compiles but is exercised only by the fake-session tests until the live run.
## 2026-12-19 · claude-review of 99f7baec: a leftover can't hold the guard's caller, and a kill is given only for a process read the same twice

- 1 (high): once the guard stopped ending leftovers, one started with the job's own output (a test's host spawned with inherited stdio, hold.rs) held the pipe the guard was read through, and verify's `| tee` waited on it for good. When the guard's output isn't a terminal, the job now writes into files of the guard's own, which a small copier the guard starts passes on to the guard's output (one file when stdout and stderr are one, so their order holds) until the job has ended; then it copies what's left and stops. A leftover keeps a file no one reads, and nothing is signalled. hold.rs's host gets null stdio too.
- 2 (high): `kill <pid>` is printed only for processes the last look read the same twice; one whose number changed while read, or that couldn't be read, says "its number may be another's now, so check it's this one before ending it", with its pid and start where read.
- 3 (medium): a process a look proved the job's (pid and start) stays so while it runs: one proven only through its parent, in a group of its own, was nobody's once the parent ended during grace, and the job passed.
- Lows: reap.py exits 1 past grace and two minutes (faulthandler's watchdog, which ends it even inside a stuck read), which the guard takes as a look that couldn't be made; and the guard looks even while another job runs in the worktree, as whose a process is comes from the job's own group and folder, which a peer's aren't.
- Tests, red first against 6e3b2c80: the guard read through a pipe with a leftover holding its output (the read never ended; now it ends with the guard), a peer's lock in the worktree (the look was skipped, exit 0), the changed and unreadable cases with no command, and a child in group 77 whose parent ends in grace (was unowned). 32 of 32, and the queue tests.

## 2026-12-19 · The guard stops a job by its process group, never by numbers it read

- On a timeout, a budget or ^C the guard walked the job's descendants by pid from a `ps` listing and signalled each, which a number given to another process meanwhile would receive (Codex's c4ee578d review, 6). It now signals the job's process group, `kill -TERM -PGID`, then `-KILL -PGID` two seconds later, and nothing else. The group's leader is a few lines of perl the guard starts (`hold_group`): it runs the job as its child and exits as it does, but once asked to stop it waits, up to 30 s, for the KILL, so the group has a member, and its number can't be another's, between the two signals. What the job started apart from its group, in a session of its own, isn't stopped, and is said once the job has ended. 124 and 137 are as before.
- Test, red first: a job that times out with a sleep in its group and one in a session of its own (python's setsid); the old guard ended both, the new one the first only. The 'what runs under a leftover' test's sleep now carries this run's pid (claude-2: another agent's run of the same test matched `^sleep 121$` machine-wide while two heavy jobs overlapped).

## 2026-12-19 · claude-review's guard recheck: the relay copies only the job's output, and the budgets count only what a stop reaches

- N1 (medium): the relay's passes copied until a read found nothing more, so a leftover writing into the job's output faster than the guard was read kept a pass going for good: the job's end went unseen and the guard held its slot. Each pass now copies what a file held as it began; once the job has ended, the last pass copies what was there then, and the relay empties the files as it leaves, so a leftover writing on fills no disk.
- N2 (medium): the budgets counted the job's descendants by parent, PTY children in a session of their own among them, which the group stop can't reach, so a 137 could leave the memory in use. They now count the job's process group, what a stop ends. Before a stop the guard notes the descendants outside the group, and after it lists each still running, in guard.log and on stderr, with its start, the MB it holds and the command that ends it.
- Lows: a printed command now signals only while its number is the process that started then (`LC_ALL=C TZ=UTC ps -o lstart= -p N | grep -qx '<start> *' && kill N`, one per pid), and comes last on its line. A running peer guard writes its job's group beside its lock, and what's in that group, or under it, is logged as that job's with no command. Only the stream that isn't a terminal goes through the guard's files, so cargo keeps its colours with stderr on a terminal. The stop checks that the job's leader is there just before signalling its group.
- Also: a process of this user's caught starting or ending, whose arguments couldn't be read (errno 5), was logged "left running, or may be" and failed a job that passed; one whose program was read and isn't built here is no longer counted.
- Tests, red first: a writer at 640 KB/s against a reader at 64 KB/s (the guard's output never ended in 60 s; now in about 5), memory held apart from the group (137 before; now not counted), a memory stop listing what runs apart with a checked command that ends it, a checked command sparing a number another process has, a terminal kept on stdout and on stderr ("lost" before), peers read from live locks only, a peer's programs given no command, and an unreadable process of another program. 41 of 41, the new real tests three times over, and the queue tests.

## 2026-12-19 · claude-review of fb7c9285: the budgets count all the job started again, and the relay's pipes are let go

- N2, changed: counting only the job's group left out the cellix every PTY test drives, and what Cellix starts apart (ACP agents, hooks), so a leak there no longer tripped 137. The budgets count the whole tree again; a stop still ends only the group, and what of the tree survives it is listed, with its start, the MB it holds and its checked end command. The GPU meter gets the whole tree too.
- The stop checks the group is there (`kill -0 -- -PGID`) rather than its leader, which can end while the guard samples a timed-out job, leaving the rest of its group running.
- A process whose arguments couldn't be read is passed over as another's only when nothing ties it to the job (its group, its tree, the run's folder, or a folder that wasn't read): one caught as it exec'd into a program built here is still looked at.
- The job's output goes through pipes of the guard's own rather than files: each pass copies what a pipe held as it began, once the job ends the last of its output is copied, and the relay reads on without copying until the guard has looked for leftovers, then lets go. A leftover writing on after that is told its reader has gone, as by any pipe's; the files grew, unseen, for as long as it ran.
- Tests, red first: memory held in a session of its own now stops the job (137, was 0) and is listed with its MB and a command that ends it; a group whose leader ended while the guard sampled is still stopped (its sleep ran on); a mid-exec process in the job's group is looked for (was passed over); a leftover writing on gets a broken pipe once the guard has gone (wrote on). 44 of 44, the timing-sensitive real tests three times over, and the queue tests.

## 2026-12-20 · claude-review of 2f523193: the relay's handshake on pipes, and output where FIONREAD fails

- The guard and its relay said `done`, `copied` and `reaped` with files in the relay's folder; where they couldn't be made, as on a full disk, each waited on the other for good. They're lines on two pipes made with the output pipes before the job starts, held both ways by the guard so neither open waits, and the guard's wait for `copied` ends if the relay has gone.
- FIONREAD failing said a pipe held nothing, and the job's output was lost. Where it fails the relay reads what's there, non-blocking, up to 1 MiB a pass: more than a pipe holds, so still a bound.
- AGENTS.md says a program the job left that writes after the guard has left usually ends then, of a broken pipe, once it has been reported.
- Tests, red first: a relay folder made unwritable by the job held the guard (60 s, killed); with FIONREAD failing (a test knob asks with another request) the output was empty. 46 of 46, the timing-sensitive real tests three times over, and the queue tests.
## 2026-12-19 · What changed reads at 4.5 to 1 on a sheet's picked row too (claude-review on 0461d953)

- claude-review found the dark theme's #7DB4F5 at 4.15 to 1 on a sheet's picked row (`row_active`, Review's M on its picked row); the test checked only the sidebar's. Dark is now #8CBFF8, the same hue (212°), 4.66 there, 8.06 on the sheet; light's #2C5DB5 was already 4.69 on its picked row.
- Test: `what_changed_is_a_blue_apart_from_what_needs_you` checks a picked row on the sheet at 4.5 in both themes; it failed with the old blue ("dark: 4.15 to 1 on a picked row on the sheet").
- Scenes 320-changed-marks and 320-changed-marks-light now wait for the edit they show ("// use std::collections"). Left as they are, as the review said: the light warning matching needs-you's amber, and Gemini's mark sharing the blue.
- Pictured: in 13-source-diff the picked PLAN.md row's M is #8CBFF8 on #3E3850, 5.79 to 1 as painted. ui-expert on 13-source-control, 13-source-diff and 320-changed-marks: reads as modified, apart from the accent and the amber, not too pale. Left for the lead, not changed here: Source Control colours only the letter while the tree colours a changed folder's name (VS Code colours the name in both), and the `src` folder's own blue icon is close to the blue.

## 2026-12-19 · The note of other windows shortens a phrase at a time, and is pictured (#108)

- ui-expert on the two-clients scenes: at 100 columns the status bar cut the note inside a word, "Also open in Termin…", which dropped the machine, the word that matters. The note is the quietest thing the bar says, so the file's details keep their room and it takes the longest of its wordings that fits whole: "Also open in Terminal on dev-box", then the machines alone ("Also open on dev-box", only where every other window said its machine), then "Also open elsewhere", or nothing (`elsewhere_forms`), on cells and painted alike.
- Test: `the_note_of_other_windows_shortens_a_phrase_at_a_time` draws a window that sees another at 160 down to 40 columns, cells and painted: the note is always a whole wording, the long one at 160, a shorter one narrower. It failed before ("Also open in Terminal on…" at 90 columns on cells). `the_other_windows_are_said_by_kind_and_machine` checks the wordings.
- Scene 326-also-open: a 160x44 window beside a 100x34 one says "Also open in Terminal on dev-box"; 323 and 325, the small windows, now say "Also open on dev-box". 322 to 325 show the note too.
- Not changed, for the lead: ui-expert would close the 11 cells between "rust-analyzer: starting" and a message after it. That room is the wait's own, kept so the words after it don't jump while its words change, and every message after a wait has it.

## 2026-12-19 · #108 after Codex's review: labels only, a window counted once, wide names

Done (Codex's batch 9 review of #108, the four the lead asked for, each red first):
- Desktop called libc for the machine's name on every system, with libc a dependency on macOS
  only, so Linux and Windows Desktop didn't build. libc is now a unix dependency, the call is
  for unix, and Windows reads COMPUTERNAME. The cross check from the Mac stops at ring's C
  build, so the Linux check proves it.
- A machine reaches other windows only as a label (`cellix_wire::machine_label`: one line, up
  to 32 letters, digits, spaces and -_.'), checked where the CLI and Desktop say it and again
  by the server, so a path, user@host or a line of words given as CELLIX_MACHINE or in a hello
  is dropped. `a_machine_said_as_a_path_or_an_account_never_reaches_other_windows` was red
  ("/Users/alex/private/project" reached another window).
- Each window sends an id it keeps through reconnects (Display.window, wire 1.25, golden
  reblessed), and the server retires an earlier link of the same window as the new one
  attaches, so a silent old link isn't counted. `a_window_that_attaches_again_is_counted_once`
  covers both orders and a sibling window on one machine; it was red (2 for 1).
- The note's wording is chosen by display width, as the grid draws it.
  `a_wide_machine_name_in_the_note_is_never_cut` was red at 60 columns ("…on 東").

Left: Codex's other remarks: the note's 24-column reserve before the details give way, and
two-way old/new Hello, Resize and Summary fixtures. Neither was asked for this batch.
- Tour (2026-12-19): the Ports scenes use one stand-in port (5173) in every scene and end the server each starts, so pictures compare run to run; `175-ports-empty` and `-empty-light` picture the empty state; the three `-light` Ports scenes are at rest (they had the pointer left on the row). ui-expert's remaining notes, for the lead: Open stays live on a forward of a port nothing listens on; the status after the address is not in a column of its own; Open/Stop/Cancel differ in radius and fill between tour and Desktop; the upload banner (shared by every banner) sits 6 px inside the pane's edges; a menu on Desktop is wider than painted text needs, since it holds the character count for the cell-text fallback; the empty state has no button to act on.
- Merged batch 7 (`int-039` 2655add0): it added messages to the golden stream under 1.22, so `wire-1.24.bin` was re-blessed to carry them with ours (no version change of ours).
- The lead's picks on the leftovers (2026-12-19): (a) Open is dimmed on a port nothing listens on and pressing it does nothing (`PortRow::can`); the row's status is its reason, "nothing listens on 8080 yet"; Stop stays. (b) A notice over a client stands on the sheets' own lines (`BANNER_EDGE`, 3 points in from the grid's sides, not 6 from the sheet's); `notice_rows_keep_eight_pixels_and_line_up_with_the_grid` said the old geometry and now says the new, same checks otherwise. (c) Notice buttons (Cancel, Copy, Dismiss) are pills like Open and Stop in Desktop; the tour tier's buttons keep Cellix's one row-button shape (`ROW_BUTTON_RADIUS`, tighter on a non-roomy grid), not changed here. (d) A menu on a pixel tier is sized to its painted words again, so the cell-text fallback in Desktop can still cut "Open with Default App" to "…Ap" in `grid.text()` (the painted text is whole); the test now says there is no character-count slack (it replaces the one added earlier today). Air baseline re-accepted for `native-menu` and `native-menu-light`. Kept as asked: the status shares the row; the empty state has words only. ui-expert was not run on this round (small changes, pictures read by me).
- claude-review's findings on 45e01ab0, done (2026-12-19), red test first for each: (1) HIGH, an upload followed a linked Explorer folder out of the workspace: the server now opens the folder component by component with `O_NOFOLLOW | O_DIRECTORY` from the workspace's own folder (`open_folder`), holds the handle, checks the name and publishes through it; any link in the path is refused, even one that stays inside (`an_upload_into_a_linked_folder_is_refused`, red before). (2) The upload's bytes wait in `$TMPDIR/cellix-uploads-<uid>` (0700, checked each time, files a day old swept the first time a server takes an upload), not in the workspace; Commit is a hard link with no-clobber, else a copy into a file created new. The old drop test asserts the workspace shows nothing while it goes up. (5) Copies get the quarantine mark on a Mac (`xattr -rw com.apple.quarantine`), and `.fileloc .inetloc .webloc .url .mobileconfig .mpkg .shortcut` and some more join the risky list; the executable-bit branch of `risky` stays, but a pulled file never has one (the wire carries no mode). (6) What's opened is read-only (a download isn't), and the notice says "Opened a read-only copy of X: changes made to it don't go back to the server". (3) A copy has a banner with progress and Cancel (`Pulls::progress`, `cancel_download`), a limit of 2 GiB said when passed; Reveal in Finder is dimmed on a folder on another machine (Download… is how a folder comes). Not done: asking before a big folder with a size (the limit and Cancel stand for it). (4) A link, socket, pipe, odd name or too-deep folder inside a folder is left out and counted (`Done.left_out`), the person is told; the folder still comes. (7) Not the paste of the path into the terminal the file was dropped on: the banner now says the folder it lands in ("Uploading x to docs", from the first reply's `to`); a drop's position and a paste are left. (8) Wire 1.24, still unreleased: `Upload` carries an `id`, and `Written`, `Uploaded`, `UploadFailed` echo it (the window ignores another's), `Written.to` names the folder, `Done.left_out`; the golden `wire-1.24.bin` re-blessed; `CellixView::upload` no longer zeroes the bytes of one already going up. (9) `mod headless` is `cfg(unix)` again. (10) `port_act` checks the row offers the action and `can` it. New features in the ledger for the reds. Unverified: the live SSH test (`over_ssh_...`) wasn't rerun after these changes (it needs the Docker fixture and a Linux build).
- Known limit for 0.39 (#106): a drop over 20 MB onto a remote terminal goes up into the Explorer's chosen folder (the workspace's, if none), not the terminal's folder, and its path is not pasted into the program the drop was over, as a small drop's is. The banner names the folder before it starts ("Uploading x to docs"), and the done notice says where it is. The drop's position and the paste are for a later release.
- Live SSH proof rerun (2026-12-19) on 1bfaf4ea plus this test change, Linux build in Docker: `over_ssh_desktop_opens_downloads_and_uploads_files` passes (45 s), now also checking that what is opened is a read-only copy with the notice, and (step 7) that an upload with a folder chosen through a link out of the workspace is refused with "Choose a folder inside this workspace" and nothing lands where the link leads or anywhere else.
- claude-review's recheck of 93b52bc6 (2026-12-19), red first: N1 (medium) the upload no longer waits in `$TMPDIR`, which on a tmpfs `/tmp` made Commit a 512 MiB copy on the server's one loop, into the real name. It waits in the folder it lands in: on Linux with no name (`O_TMPFILE`, published with `linkat` through `/proc/self/fd`), elsewhere under a hidden `.cellix-upload-<pid>-<id>-<nanos>` that Cancel, Commit and a dropped upload remove; hidden ones a day old are swept when the next upload starts. Publishing is a hard link, which can't overwrite (EEXIST says "already exists there"); only where the filesystem has no links is the hidden file renamed after a look at the name. Nothing is ever copied into the real name. The file has an ordinary file's mode (0666 less the umask), not 0600; test `an_upload_waits_in_its_own_folder_and_is_published_whole_and_never_over_a_name` failed on that first. The old drop test now allows a hidden `.cellix-upload-` name beside the workspace's files while it goes up. N2: the banner takes `Written` bytes only from the upload going up (`Uploads::is_going`). N3: only a link, socket, pipe, non-file or too-deep entry is left out; EACCES or a disk fault stops the copy with its reason. Reveal says "Showing a read-only copy", not "Opened". Download Cancel is tested through the view. Not done: `xattr -r` and the read-only walk still run on Desktop's thread when a copy finishes (a folder of tens of thousands of files stalls it), and `keep` across volumes still copies with `io::copy`, which drops the quarantine mark (both in 0.40's list). The `.fileloc` list and the rest are as before.

## 2026-12-19 · A terminal's match stays clear of the Find bar zoomed and on a short terminal (Codex, batch 7's review, 9)

- `App::find_lift` compared the match's program row with the window's rows. Zoomed, a program's rows aren't the window's: at 50% program row 4 is drawn in window row 2, under the bar, and was taken to be clear of it. It now compares where the row is drawn, its top and foot scaled by the zoom, with the bar's rows.
- On a terminal four rows high the lift, the bar's rows and a row of air, left one row and cut off a match on the second. The lift is now the whole screen under the bar where the match still fits below, else just enough to give the match its row of air, else just enough to clear the bar, else none. Presses go through the same lifted screen, so they land on what's drawn.
- Tests: `a_zoomed_terminal_match_under_the_find_bar_is_drawn_below_it` (50%, a FontMeasure: the match's painted fill starts at or below the bar's foot and is in sight, and `program_pointer` at its middle gives its line) and `a_match_under_the_find_bar_on_a_short_terminal_is_lifted_only_as_far_as_it_fits` (four rows: drawn at or below the bar, a press lands on line 1). Both failed before the change: painted from row 2 under a bar ending at row 3, and not drawn at all.
- Unchanged at normal size on a tall terminal: the first choice is the old lift, so scenes 108-terminal-find and 108-terminal-find-first look as they did. New scene `108-terminal-find-first-short`, the same in a window 6 rows high: the match stays in sight on the terminal's last row, where it was lifted out of sight before.
- On the pane's last row, where the short scene puts the match, the current match's ring ends a sixteenth of a row short: the pane's border is drawn over the row's last pixel and took the ring's foot (ui-expert). The four-row test checks the ring ends inside the pane; it failed before, ending on the pane's foot. ui-expert's other notes, not taken here: the bar floats a row under the tab line (a design call), and a match not on but under the panel's shadow in 108-terminal-find, as before.
- 108-terminal-find-first waited for "1 of 3", but the echoed command line holds "queue" twice more, so it says "1 of 4" and the scene never got there: it now waits for "1 of ".

## 2026-12-19 · A pasted picture's test reads a password ending in "pw==" whole (batch 7's Desktop flake)

- `a_pasted_picture_is_offered_then_sent_only_to_its_password` failed once in a full verify, the read with the second password refused with EPERM (claude-ports' run, pictures.rs:617). Put down to two runs sharing the pasteboard, it was the test: it took an offer's password with `split("pw=").nth(1)`, and a password is base64 of 16 random bytes, ending in `==` after one of A, Q, g or w, so one in 256 ends in `pw==` and was cut at its own `pw=`. The read then named another password. Desktop's tests never touch the system pasteboard (`copied_picture` and `copied_files` are a thread-local stand-in under test; the AppKit test uses a pasteboard of its own).
- The tests take the `pw` pair as `read_of` takes a key, cut at its first `=` only; `read_of` itself was right. Test: `a_password_ending_in_pw_is_read_whole`, red with the old parsing ("AAAA…" for "AAAA…pw==").
## 2026-12-18 · Cellix ends no session by itself (#116, batch 5 and orphans reviews)

- Four rounds of review found each sign that a shell was idle wrong somewhere, and each fix of the listing and stopping that followed grew the change (Codex's orphans review held 4cee62ee with 13 findings). So, for 0.39 (claude-2), the smallest safe step: nothing ends a session automatically, and listing and stopping stay as they were. The design for what a gone folder leaves (Codex's orphans findings 3 to 6, 8, 9 and 12) is a later item. 804633bc and 4cee62ee don't land.
- Server: once its folder is gone it ends nothing (b9f61afd's `end_idle_sessions`, which ended idle agents and shells at their prompt, is gone). It exits only once it holds no session at all (`App::sessions_running`: any whose program runs, a browser's too), and only if the folder, looked at again then, is still gone; a folder back clears "gone", which no longer latches. It says what it stays for in its windows and `server.log`.
- Host (orphans findings 1, 2): it no longer exits when its socket's path looks gone (`Path::exists` is false on any error too). `finish` takes away the socket and the files beside it only while the path is still the socket it bound (its device and inode), so a host bound there since keeps its own. `left_running`, which every look at what runs goes through (the broker's, `cellix ls`, `server ls`), puts a host aside only when it's known dead: nothing listens (or the path isn't a socket) and the program it ran is gone. Any other connect error leaves the socket and its files.
- A host whose program has ended, waiting to tell someone how, goes once its socket is known gone (not found, or another file in its place); any other failed look leaves it. Without this it waited for good once its socket's folder was cleared, which Desktop's Finder test showed (`a_host_whose_program_ended_unseen_goes_once_its_socket_is_gone`, red without it).
- Desktop's pointer tests stop what their workspace started when they end (`StopWhatRuns`: `cellix server stop`, then the program each host left in their cache names, by its pid).
- Orphans findings 7, 10 and 11 go with the rule: no session is told apart by its name, and one whose program still runs keeps the server, a finished ACP tab and a shell running an agent included.
- Tests, each red on int-039's code: `held_programs_run_on_through_a_rename_a_failed_lookup_and_a_failed_connect` (Codex's fixtures as held shells: a marked idle prompt, an unmarked one, a `read` with no mark since its prompt, a startup file that prints a mark and reads, a stopped job, an `exec`, and a script; their folder renamed, where they're held unreadable for four looks, each socket refusing connections during a look; all answer after, and stop when stopped), `a_host_runs_on_when_its_socket_is_gone` (replacing `a_host_whose_socket_is_gone_ends_its_program`), `a_host_ending_leaves_a_socket_bound_again_at_its_path`, and `a_gone_folder_ends_nothing_and_its_server_stays_while_it_holds_sessions` (replacing b9f61afd's test: idle and working agents run on with no window, the server stays and says so, and `server stop` ends them once the folder is back).
- Tests that leaned on automatic ending now stop what they start, as the person would: `the_host_names_the_program_in_front_of_a_shell` stops its shell, `pty_an_acp_agent_is_started_asked_and_allowed_in_its_tab` runs `cellix server stop` (its server runs the ACP agent), and `a_host_that_dies_with_the_machine_leaves_what_resumes_it` ends its host and program by their exact processes rather than `pkill -f` on a path (orphans finding 13).
- PTY tests whose Cellix quit or was killed with sessions running (the ACP agent, three resumed agents, Copilot and Cursor stand-ins, a lead and reviewer in two harness tests, the font test's shell and agent) relied on their temp folders going to end them. A `StopServer` guard, made after the folders, stops each when the test ends or fails: `cellix server stop` with the test's own environment, then each host still answering in its cache by its own socket. The older `pkill -f <cache>` lines already on int-039 (three agent tests, three rejoin tests and a Desktop one) aren't touched here.
- The tests' `alive` counts a zombie as ended: a server restart ended stayed one until launchd reaped it, which made `server_restart_ends_a_stopped_server_whose_backlog_is_full` fail now and then (batch 5).
- `harness/test_guard_reap.py`'s `test_what_runs_under_a_leftover_is_named_and_ended_with_it` failed in two verifies at once (2026-12-19): it looked once, machine-wide, for its `sleep 121` just after the guard's reaper returned, and the reaper's last signal is a kill it doesn't wait on. Its child now has a duration of its own (`121.<pid>`), and the test waits up to 10 s for it to go. Twelve runs of the old test, four at a time, didn't fail, so which of the two it was isn't shown.
- Not done: listing and stopping what a gone folder left (a later item, designed first). A gone folder's server can't be named by its old path in `cellix server stop`, nor is it among `--all`'s: the person puts the folder back to stop it.


## 2026-12-18 · Restart Workspace Server from Desktop (#116)

- Desktop restarts a workspace's server from the workspace row's menu (right press) and from Connection details (Restart Server), by running `cellix server restart` on the workspace's machine over Desktop's own connection there: the CLI beside Desktop, or on another machine the Cellix Desktop installs there (`desktop/src/servers.rs`, which #107's server list builds on; the install now also checks that the CLI there has `cellix server restart`). It works while the server is hung and its own palette can't answer. The workspace follows the new server by itself, here and over SSH (`desktops_restart_replaces_a_workspaces_server_and_it_follows`, `over_ssh_desktops_restart_replaces_a_workspaces_server_and_it_follows`, through the same ssh stand-in as Desktop's SSH tests).
- A server that doesn't answer (the CLI's exit 5) isn't ended unasked: Desktop says that ending it loses the edits it hadn't saved, and what keeps running, as the machine's Cellix said it, and asks (Cancel, End and Restart). Ended by force, the server says no goodbye, so the workspace is refused when it asks for that server again, or finds its session ended; Desktop then joins the folder's new server, without the old identity (`Recovery::join_new_server`; `desktop_asks_before_ending_a_server_that_doesnt_answer`).
- The workspace's banner says what came of it: restarting, done (with what was lost and what kept running), or why it couldn't, with the command that does it on that machine and Copy Command (`a_restart_that_fails_says_why_and_the_command_that_does_it`). Where no server ran, the workspace starts one.
- Scenes: restart-menu, restart-hung, restart-done, restart-failed, and details; air passed. A real right press opens the menu at the pointer; the scene draws the same menu under the row, as a popup's first frame only sizes it.
- ui-expert reviewed the pictures. Fixed: both banners cut off what they existed to say (now short, without the folder, the next step kept beside Copy Command); End and Restart looked safe (now styled as Remove is); the question's wording ("Unsaved edits in Orchard will be lost"). Left as they are, being the existing patterns every banner and dialog shares: no severity icon on banners, the light Connection details in the light-theme scene, the banner's right edge.
- Verify failed once on `terminal::pictures::tests::a_pasted_picture_is_offered_then_sent_only_to_its_password`: the test took the password after the first `pw=` in an offer, and a base64 password can itself end in `pw==` (about one in 256), so it read with half a password and was refused. It now finds the field by its name, as the product does.
- Not done yet: the offer to restart servers when a newer Cellix is installed (#95's offer extended), next.

## 2026-12-18 · Restart asks only the server it means, and a step-down's wait has an end (#116, batch 3 review 3.5 and 3.12)

- 3.5: between restart's look at the socket and its step-down, the socket can be bound again by another server, which the step-down then asked to stop. The step-down now checks the peer of its own connection before writing anything (`a_step_down_asks_only_the_process_meant`, with an endpoint that records what it was sent), and restart looks at the listener again after the prompt and right before the first signal; a socket bound again gives "another process listens on its socket now; nothing was signalled" and nobody is asked or signalled (`a_socket_bound_again_while_asking_leaves_both_servers_alone`, a fake process table that records signals).
- 3.12: the drain after the server's answer waited read by read, so a server that kept talking held it for good, and a read that timed out counted as gone. It now has an overall deadline (10 s), and only end of file or a reset says the server went (`a_step_down_to_a_server_that_keeps_talking_gives_up_by_its_deadline`, `only_the_end_of_its_connection_says_a_server_went`).
- Red first: with the peer check and the old drain put back, all three serve tests failed (Went where Elsewhere and Not were wanted, and asking never gave up); with restart's second look taken out, the process-table test failed. All pass with the change, three runs in a row, and the real restart tests (`server_restart_*`) pass.
- The endpoint stand-in first answered after its first read and closed, which failed the asking's later writes now and then: it reads until the line falls quiet.
## 2026-12-18 · Every action on a server needs its process known for certain, and every wait has an end (#116, batch 5 review 5, 6 and 9)

- Finding 5: an unknown no longer counts as fine. Ending a hung server looks at its socket's listener before the step-down, the term and the kill (`ending::end` takes a `still` check). It stops there if another process listens, none does, or the look can't tell (`Look = Result<Option<u32>, String>`). A restart acts only on a listener known for certain that agrees with what the server says of itself (`ending::target_of`). The unrestricted `step_down(folder)`, used when no listener was found, is gone, since whatever answered could be another server.
- Finding 6: a step-down has one deadline over its first frame and its going (`Until`, a reader whose reads wait only what's left). Before, the first frame had none, so a server sending unknown frames or an answer a byte at a time held the asking for good.
- Finding 9: a host that's launched but doesn't answer in time, or ends as it starts, is a launch of unknown outcome (`hold::Launched`, `start_within`). The App no longer starts the job directly after one, which could run it twice; it says why instead.
- Tests: `a_look_that_cant_tell_who_listens_signals_nothing`, `a_socket_bound_again_during_the_terms_grace_gets_no_kill`, `a_restart_acts_only_on_a_listener_known_for_certain` (fake process table), `a_step_down_to_a_server_that_trickles_before_answering_gives_up_by_its_deadline` (a socket that trickles bytes), and `a_job_whose_host_launch_has_an_unknown_outcome_isnt_started_again` (a host that's launched and never answers).

## 2026-12-18 · Desktop ends only the server the person was asked about, asks about each in turn, and follows only a real forced end (#116, batch 5 review B)

- B1: `cellix server restart` names a server that doesn't answer when it exits 5: `{"hung":{"pid","started","socket","id"}}` on standard output, where `id` is `PID-STARTED-INODE` (the socket file's inode, made anew by each server that binds it). `--force --expect=ID` ends it only while it's still that one. It refuses another before asking it anything, and looks again right before the end; the socket made again since also stops it. Desktop carries the id from the question to the end it asks for. A Cellix there that names none gets no End button, only the command.
- B2: the questions queue (`Desktop.hung` is a list), one per restart, each with its own id, dialog and answer. Answering one leaves the rest waiting, and a later question for the same workspace takes the place of its earlier one.
- B3: the banner's copied command is the plain `cellix server restart FOLDER`, which asks there before ending (`ssh -t` over SSH, so it can), never `--force`. The banner names the machine as Desktop's list does (`machine_label`), not its host string.
- B4: a follow starts only when the CLI says its server was ended by force, holds the runtime the workspace had when asked, joins the new server only once refused on that runtime, and is retired once the workspace is on another.
- Tests: `a_forced_restart_ends_only_the_server_it_was_asked_about` (CLI, a real hung server; refusing only after a step-down's wait took 258 s, which is why the identity is now checked first), `hung_questions_wait_in_turn_and_each_end_names_its_server` (Desktop with a stand-in CLI), `a_hung_server_is_asked_about_by_the_identity_its_machine_gave`, `only_a_real_forced_end_is_followed`, `a_follow_acts_only_on_the_runtime_that_was_ended` and `a_failed_restart_names_the_command_that_does_it_there`.
- Unverified: the dialog and banner look the same, so no scenes were retaken. `desktop_asks_before_ending_a_server_that_doesnt_answer` (now answering by id) runs in verify, with a pty.
- `hung_questions_wait_in_turn_and_each_end_names_its_server` failed once under load: its two restarts run at once and are asked about in the order their machines answer, which the test had taken as the order they were asked. It now finds each question by its workspace (8 runs in a row pass).
- Built on "Cellix ends no session by itself" (80ef762d), so none of the shell ending that (B) was first written beside (fe310e06, 38621f14, 63c33431) is here: `restart` keeps int-039's folders as given, and the tests and PROGRESS sections of that ending were left out.

## 2026-12-18 · A newer Cellix installed is offered on the bar: Cellix <new> installed · Restart Server (#116)

- The server watches the Cellix a restart starts (`hold::own_program`: its own file, or `cellix` on PATH once an upgrade took that file away). It notes the file at its first tick and every 2 s after. It asks `--version`, off the loop, only when the file has changed (another inode, size or time). When that version is higher, number by number, than the one it runs, every window on it shows "Cellix <new> installed · Restart Server" as the first of the bar's right-hand items, or "<new> · Restart Server" in a compact window. A press runs the palette's Restart Server, which starts `cellix server restart <root>` from that same Cellix.
- Tests:
  - `a_newer_cellix_installed_is_offered_and_restarts_the_server` (App): a stand-in Cellix replaced by the same version and by an older one offers nothing. Replaced by a newer one, it is offered with the hand cursor, the details stop short of it, and a press starts the stand-in with `server restart <root>`.
  - `a_newer_cellix_installed_is_offered_in_every_window`: two windows on one server through the real codec.
  - `only_a_higher_version_is_newer`.
- Tour: 326-server-update, 327-server-update-hover-light and 328-server-update-narrow run a real server whose stand-in Cellix (`CELLIX_INSTALLED_FOR_TEST`) is replaced while the window runs. The hover chip first ran past "Restart" by the columns kept for it, and is now fitted to the words. The air findings are the scene's own: the code line at the window's edge, which 321 has too, and the long folder name in the Explorer header.
- ui-expert reviewed the pictures. Fixed:
  - A bare Restart didn't say what restarts, so it now uses the brief's "Restart Server".
  - The hover chip had 12 px of air on one side and 10 on the other, and is now even.
  - The columns kept for the item came from two rounded-up widths plus two, which left 80 px before the icons against 40 after the machine's name. The words are now measured in one piece.
  - Left as it is: the hover fill in the light theme is faint (1.05:1 against the bar). That is the bar's shared `row_hover`, the same for every item, and is raised separately.
- Verify caught `global_compass_reads_the_machine_tracking_file_and_escape_restores_the_editor` (Desktop) leaving its workspace's server and a session running, now that nothing ends by itself. Desktop's tests share a `StopWhatRuns` guard (`desktop/src/tests.rs`) that stops each folder's server through the test's own CLI and then the program each host left in its cache, by its pid with `kill`; that test makes one for both its workspaces.
- Taken again on adb02b7e (2026-12-19): the three scenes read as before. Their one air finding, the sample's long comment against the change marker at the window's right edge, is the one accepted across the scenes showing that file (02-code, 100-workspaces), and is accepted for these too.
- Not covered: a Homebrew that keeps the old version's folder leaves the running server's own file in place. That file is what a restart would start, so nothing is offered, and a restart would bring back the same version. #95's Desktop "Restart now" doesn't yet restart the servers too (the brief's last line).

## 2026-12-20 · #109: Desktop offers its own Cellix on an older server's bar

- A workspace whose server an older Cellix started gets "Cellix <Desktop's> is ready · Restart Server" on its bar, "is ready on <machine>" over SSH, drawn by Desktop on the cells the server left blank, just left of the bar's items as they're painted (`desktop/src/cellix_view/offer.rs`). A press goes to Desktop, not the server, and runs Restart Workspace Server (#116's flow, which asks first where the server doesn't answer). The offer pauses while the restart runs and is gone once the workspace follows Desktop's own server.
- The CLI takes `CELLIX_VERSION_FOR_TEST`, so a test's server can say it's older.
- Tests, red first: placement on blank cells, with a bar that has nothing at its right end (was placed before the left words), and with painted items over their cells (stood 25 columns too far left); Desktop end to end, here and over SSH: the offer drawn, a press restarts the server, the new one is Desktop's version and nothing more is offered. Live: `harness/live/old-server.sh` starts Linux in Docker with the 0.38.0 release's server on `~/work` (its own window left open, since a 0.38.0 server ends with its last window) and this build as `cellix`; `live_over_ssh_an_old_release_is_offered_desktops_cellix_and_keeps_an_edit` (ignored, needs that fixture) opened notes.txt, typed an unsaved edit, saw the offer naming the machine, pressed it, followed the new 0.38.3 server with the edit still shown, the file on disk unchanged, and no offer after. Passed twice.
- Scenes `offer-dark` and `offer-hover-light` (the scene's server says 0.1.0); ui-expert: baseline, size, wording and contrast fine; the gap to the items was about twice theirs, now about 31 px against their 22–24, with the hover chip 18 px clear of the next item; the chip's padding is #116's own (0.4 column out, 0.7 after), kept so the two offers match. Air: no new findings.
- Unverified: claude-life's final restart branch (Staying, wire 1.26) isn't merged yet, so the Staying question on a press is untested here; the press goes through `restart_workspace_server`, which that branch changes. Windows and Linux Desktop by hand.

## 2026-12-20 · The lead test ends what it started before its home goes

Done:
- `desktop_starts_the_approved_project_lead_in_local_and_ssh_workspaces` (claude-desk's) left its server, a session host and a lead stand-in running in two full Desktop runs in a row (guard exit 70). Each time, only `cache/` was left of its temporary home.
- What happened:
  - Cellix ends nothing by itself, so after the test wrote `done` and detached, the folder's server ran on until its leads ended.
  - The test then dropped its home at once. Removal took `done` with everything else, but couldn't remove `cache`, which the server was still writing to.
  - The lead stand-in found `$HOME` still there and no `done`, and waited for good, with its server.
- The fix: the test now ends its connection, stops the folder's server with `cellix server stop --yes` (which ends the leads in it), and waits until nothing runs from its home. Only then is the home dropped, and the test checks the home is really gone.
- Red first: the old ending with these end checks failed 3/3 run alone, either with the home still there or with the server, its host and the lead still running 5 s later. The new ending passes 4/4.

Next: claude-desk is told what changed in its test.

## 2026-12-20 · #109 review: the offer's restart starts Desktop's Cellix, and says when an older window won

Done:
- claude-review on 5502b0af raised one medium. With nothing kept running, `cellix server restart` started no server, so the first window to reconnect picked the version. An older window left open could start 0.38 again, and the offer came straight back with no reason given.
  - The offer's press now runs `cellix server restart --start`.
  - `--start` launches `cellix serve --after FOLDER` before asking the old server to step down. It waits up to 30 s on the folder's broker lock, a blocking flock where windows only try.
  - The restart asks the old server to step down only once the new one says it's in line, by writing `<socket>.after` just before it waits. The lock passes to it as the old one lets go.
  - An older window reconnecting finds the lock taken and joins it.
  - The CLI then waits for the new server to answer and says its version.
- If an older server still comes back after the offer's restart (for example, Desktop's server ended idle before anything joined it), the bar says "An older Cellix window started <v> again" in the offer's place. It names the machine over SSH and shortens to "Cellix <v> started again". It has nothing to press.
- Lows:
  - Servers began in 0.38.0, able to step down, so a server reporting an older version isn't offered a restart (`offer::STEPS_DOWN`). The tests and scenes now pose as 0.38.0 rather than 0.1.0.
  - Dev builds over SSH: the offer is drawn only on a wire connection, which runs Desktop's own CLI on the machine (the bootstrap installs it or finds it matching). The legacy fallback, when Desktop's version can't be installed, is a PTY with no Desktop bar. So nothing is offered that can't be installed.
  - The accent: `Theme::named` knows only light and dark, and Desktop gives the server the same one. The offer's accent is already the workspace's.
  - New scene `offer-narrow-dark` (a 720-point window) shows the short words.
  - New tests: paused and stale (`the_offer_waits_while_the_server_restarts_and_while_the_link_is_stale`, plus a Running check inside the offer test).
- Tests:
  - `server_restart_start_takes_the_folder_before_an_older_window_starts_its_own`: an older window starts its own server whenever nothing serves the folder. It was red with `--start` parsed but not acted on: the restart left the old window's 0.1.0.
  - `an_older_server_back_after_the_offers_restart_is_said_not_offered_again`: red before, because the offer came back.
  - `a_server_from_before_servers_stepped_down_isnt_offered_a_restart`.
  - `a_note_in_the_offers_place_has_nothing_to_press`.

- ui-expert on the four offer scenes (offer-dark, offer-hover-light, offer-narrow-dark, and the new offer-again-dark, the note):
  - The gap to the first item was 33 px, against 25 px between the bar's own items, and it changed with each picture. The offer was placed by whole columns.
  - It's now placed from the first item's painted left edge, minus the bar's own gap: the details are joined by three spaces. Red first in `the_offer_stands_by_the_items_as_painted_not_their_cells` (90.5, wanted 91.0).
  - Measured ink to ink, it's now 20 px in every picture (22 for the note), with the items at 24–25. The rest looks like the difference between Desktop's measure of the server's words and their ink, so it isn't tuned.
  - The hover brightening the words past Restart Server was left as it is: #116's own offer does the same (`fg: if hovered { theme.text.fg }`), and the offer matches the server's.
  - The short form "0.38.3 · Restart Server" is #116's own short form.

Unverified: the live Docker check against the 0.38.0 release wasn't rerun. Its windows are 0.38.0's own, which reconnect by trying the lock, so they should join the waiting server.

Next: redo the merge onto claude-life's final restart branch.

## 2026-12-20 · The state pane's current line and scrollbar (#115, int-040)

- From claude-dstate's review of Desktop's state scenes (items 4 and 5). While the editor pane has the keyboard, the caret's line is drawn on the theme's current-line ground across the pane and its number in `number_active`, as the frame route's editor draws them. A file longer than the pane shows a scrollbar thumb in its last column, drawn like the frame route's: a block on cells, a slim rounded bar on pixels. The code stops a column short of it, which is also the padding claude-surfaces asked for where the pane meets the side pane's line. A press on the track doesn't place the caret.
- The air check shaped it. The thumb was 2 px under the tab row's line, and then 5 px from the current line's edge, so the current line now runs under the scrollbar. Its right edge was 4 px from the divider column's ground, and a long line of code came to 7 px of it. Now the thumb stands a quarter row in at its ends and half a column clear on its right, and the code stops a column before it. All four state scenes are clean. The ui-expert asked for a wider thumb, which it now is.
- Tests: `the_carets_line_is_marked_and_its_number_emphasised` (dark and light, and not while the side pane has the keyboard) and `a_pane_shows_how_much_of_its_file_it_shows_with_a_scrollbar`, both red first. Three older tests looked at the caret's line or the last column. `a_panes_body_is_drawn_in_the_windows_theme` and `the_pane_is_drawn_in_the_window_s_theme` now expect the current line's ground there, or look at another line. The `shown` helper now reads up to the scrollbar's column.
- Tour: `108-terminal-state-editor` and `-light`, a shorter window with the keyboard back in the editor.
- Not yet: pressing or dragging the scrollbar (the wheel works over it). In dark the thumb is faint against the ground, which is the theme's scrollbar colour, shared with the frame route. The rounded panel around the editor, and with it a stronger line between the editor and the side pane, comes next and goes through claude-surfaces' layout.
## 2026-12-20 · The state route's status row leaves the workspace chips their room (0.40)

- claude-panels found the status row's words under the terminal's workspace chips on the state route: the state window drew them from column 0, where the frame route starts after the room the chips take (`StatusRoom`). The window's `Chrome` now has that room, which the terminal sets before each draw, and its words start a column after the chips and stop short of the right-hand ones.
- Test, red first: `the_status_row_leaves_the_workspace_chips_their_room`. Tour: 09-commands-state and its cells tier, air clean (2 known).
- Next on 0.40: the UI font on the state route's tab and status rows, status details on the right, and the editor's right padding at claude-state's side divider once it lands.

## 2026-12-20 · The state route's status row in the interface font, the caret at the right (0.40)

- The state window wrote its status row in cells, so in the code's font, as one run: the path, then Ln and Col, then what it had to say. It now draws it as the frame route does, after VS Code's status bar: what's said at the left and where the caret is at the right, a column short of the right-hand chips, both in the interface's font (`Grid::label`), and no path, which the tab names. An edit the server hasn't answered yet shows as a dot before the caret's place.
- Test, red first: `the_status_row_says_where_the_caret_is_on_the_right_in_the_interface_font`. Tests changed with the layout: `the_status_row_leaves_the_workspace_chips_their_room` now finds what's said and the caret between the chips; `a_restored_window_takes_only_unambiguous_paths_and_steps_on_from_a_gone_file` read the label of a tab with no path from the status row, which no longer names it, and the state harness's first screen read the path before Ln.
- Tour: 09-commands-state and its cells tier, air clean (2 known). ui-expert: font, centring and spacing right on both tiers. It noted the workspace bar's thin rule after the + chip stands with nothing after it when nothing is said; the terminal's bar draws it, on the frame route too, so it isn't this change's (left for the bar's owner).

## 2026-12-20 · A question asked again gets its own frame, and says so once (Codex's batch 8 review, 1)

- A question asked again because its file changed can look just as the last one did, and the frame sender skips a frame with no pixel changed. Its id then took the last frame's number, and that frame's earlier acknowledgement let a frame window's n answer a question it never saw, discarding the later edit. The server now sends the first frame drawn with a question new to that window whole (`Client::question_sent`, a sender restart), ties the id only to a frame really made, and keeps the earliest frame that showed that id, so a later redraw doesn't overwrite it and refuse a real answer.
- Reload Theirs asked again put "This changed since you were asked." in front of the detail each time; it's put there once.
- Tests, red first: `a_question_asked_again_in_the_same_pixels_waits_for_its_own_frame` (two n's with no acknowledgement close nothing and keep the later edit; the frame window answers once it has the re-ask's own frame), `a_question_asked_again_twice_says_it_changed_once`.

## 2026-12-20 · A state window's Enter and Esc answer as the frame's do (Codex's batch 8 review, 4)

- A question reached a state window with its labels and nothing else, and its pick started at the first button: Enter on Delete deleted where the frame window's dialog starts at Cancel, and Don't allow and Keep control turned into Allow once and Let agent drive. Esc looked for a button labelled Cancel, so it missed Keep control and OK.
- The server now fills 1.30's `Question::default` with the frame dialog's starting pick and `cancel` with the first button that loses and allows nothing (`Choice::is_safe`: Cancel, Keep control, OK, Don't allow). The state window starts its pick at `default` and answers Esc with `cancel`. From a server that names no default, Enter answers only once the keys have moved the pick, and Esc only a Cancel.
- Tests, red first: `enter_and_esc_answer_with_the_question_s_default_and_cancel` (window: Delete's Enter is Cancel, Keep control's Esc, OK's Esc; an older server's Enter waits for a pick), `a_question_carries_its_default_and_cancel` (server: Save changes? starts at Save, Esc is Cancel).

## 2026-12-20 · A state window answers only the question on its screen (Codex's batch 8 review, 6)

- Keys and presses looked at the latest replica before what was drawn: with Q1 drawn, Q2 put in its place and not yet drawn, an n carried Q2's id, which the server's check can't catch. The question now keeps what it drew and the screen it drew it on, and the client says when that is on the screen (`Window::presented`: the terminal after it flushes a frame, the workspace in front and uncovered; Desktop after it paints the state grid, not dimmed). Keys and presses answer only that question at that size; meanwhile they're taken and answer nothing.
- A paste reached the window as typed text, so pasting "n" under Save changes? answered Don't Save; the frame route takes no paste in a dialog. Pastes go through `Window::paste`, which a question ignores.
- The window tests' `batch` now only draws, as a client draws what came, and the state harness's client presents what it draws.
- Test, red first: `only_the_question_on_the_screen_is_answered` (an n for Q2 not drawn, then drawn and not presented, answers nothing; a pasted n types nothing and answers nothing; after a resize nothing until drawn again; then n answers Q2).
## 2026-12-20 · Compass's views move into cellix-components (#115 step 5, b2)

- `compass_view.rs` with its `brief` and `standing` parts is now `cellix_components::compass::view`; `give.rs` is `cellix_components::give`; `threads::wrap`/`wrap_in` with `row_breaks`, `cut_word` and `stretch` are `cellix_components::wrap`, as agreed with claude-panels. The old paths re-export them, so the frame route's code is unchanged. What the view said through cellix-review, all pure text over sent values, moved to `cellix-wire::compass`: `since`, `needs_said`, `sentence`, `plain`, `lower_first`, `clip`, `DAY`, `RunHistory`/`Series` (now deserialisable), `brief_actions::DEFER_DAYS`, `brief_synthesis::revision` and the harness file's name; cellix-review re-exports each. Components takes `unicode-segmentation`, as cellix does.
- Test: `compass_draws_here_from_what_a_server_sent` draws the sidebar and a project's page in cellix-components from a `Replica` of a `Shown`, a crate that can't read files or git. The 149 frame-route compass, brief, give and thread tests pass unchanged.
- Pixel-identical: the 56 Compass scenes, the to-do scenes and 50-review, toured before (0595baaa) and after, differ only in the clock, the spinner's frame and a brief's revision (it hashes the approval history, which carries the run's own time). The air check finds the same 6 under 8 px in both. ui-expert not run: nothing drawn changed.
- `elide_in` is a private copy in the view, marked TEMP, until claude-panels' `measures::elide_in` (e3dd5dfe, int-040 batch 4) is merged here.
- Fixed: the int-040 merge (0595baaa) had fused `compass-brief-presses-on-the-state-route` with `ports-list` in `harness/features.json`, so the ledger's JSON kept only the second and the first went uncounted. Split again; no other duplicate keys.
- Next: the state window's Compass (sidebar, page and tab through `state/window.rs`'s seams), then a parity test between the two routes.

## 2026-12-20 · A state window's presses on Compass (#115 step 5, c3 part 1)

- `cellix_components::compass::press::take(hit, (here, source), page, side)` is what a press on Compass does in a window that draws it from a replica. The window's own page, sidebar and Brief selection change there as `App::use_compass_hit` changes the frame route's. What acts on the workspace comes back as `Press`es: Track with the sidebar's research box, `Looked` on opening a tracked project, answers, a selection's action with the recommendations picked, then cleared. What isn't carried yet comes back as words to say.
- `Shown` gains `seen` (when the person last looked at each tracked project), so a page opened in a state window counts "Since you last looked" as the server's window does; `Source::seen` reads it, and the golden `wire-1.32.bin` (unreleased) is re-blessed with it.
- Test: `a_press_on_compass_changes_the_windows_page_or_is_sent_to_the_server`.
- Not carried yet, and said when pressed: charting a run (the histories are read on the server), opening a project's file from the page, Give's menu, Discuss, a recommendation's to-do, answering every note at once, Manage harness, Settings.
- b2's note that `elide_in` was a private copy no longer stands: the int-040 merge (bd7f142a) took claude-panels' `measures::elide_in`.
- Next: the window part itself, a ◈ Compass button on the status row and the page as a window-local tab, once claude-surfaces' status row (cc526f12) is in int-040.
## 2026-12-20 · A Desktop state window shows a program's pictures (#111, 1.30)

- claude-state's side pane (1afa3df3) places the workspace's programs in a state window, so their pictures reach Desktop as the frame route's bitmaps. Desktop now fills the drawn window with the bitmaps it holds (`Held::fill` after `state.draw`, as the terminal client does). It also draws again when a `Bitmap` or `ForgetBitmaps` comes, because it draws only when something changed.
- Test: `desktop_state_window_shows_a_programs_picture_once_its_bitmap_comes`, against a fake server. A shell's screen with a picture placed shows nothing there until its bitmap comes alone, then shows its pixels, and drops it once the server forgets it. Red first: the picture was drawn with no pixels before its bitmap. With only the redraw removed, the picture never showed.
- Merged claude-state at 998cdf66 for this (4d5a469a), which also brings 1.31 highlighting. It is queued for int-040.
- Unverified: a real program's picture in Desktop's state window. The test's server is a fake, and no scene shows a program with a picture yet.

## 2026-12-20 · A state window's palette opens agents and terminals (#115, claude-dstate's Desktop tests)

- On the state route, Desktop's `restart_saves_before_launch_and_rejoins_the_same_running_agent` and `dropped_ssh_views_restore_git_plain_and_alias_folders_and_their_agents` typed "Open Codex" into Ctrl+Shift+P and got "No matches". A state window's palette listed only what edits the file in front. And with no file open it sent commands to the shell, which ran none.
- `commands::on_workspace` names what works on the workspace: Open Claude Code, Open Codex, Open Gemini CLI, New Terminal and Toggle Terminal. A state window's palette lists these and always sends them to the shell, even with a file in front. The server's `state_command` runs them there with or without a file open, as the frame route does. A command on the shell that works on a file is still refused, with the same words.
- Tests:
  - `the_palette_sends_the_agents_and_the_terminal_to_the_shell` (components): red, since nothing was sent.
  - `the_palette_starts_a_terminal_in_a_window_with_no_file` (server, through the codec): an empty workspace's palette shows "Agent: Open Codex", and New Terminal starts a program the side pane shows. Red with the server's old refusal: no side pane came.
- No wire change: `Action::Command` on the shell was in 1.16's shape already, only refused. An older server says it works on a file.
- Unverified: claude-dstate's two Desktop tests on the state route; I'm handing them back to claude-dstate.

## 2026-12-20 · The Task page drawn from cellix-components (#115)

- `agent_task.rs`'s drawing is now `cellix_components::agent_task::View`. That covers the timeline, the step's side, the context bar, presses and scrolling, along with `clock`, `took`, `turn_key`, `wrap_name`, and `transcript::tokens`, which is re-exported where it was. The app's `TaskPage` derefs to the view and keeps what reads: the log, each turn's changes from git off the main thread, and the transcript's context. Its `show_task` and `show_latest` read the context after the view's.
- The values moved to the wire, and their old homes re-export them:
  - From cellix-review's `tasks` to `cellix_wire::review::tasks`: `Event`, the steps, `Task`, `plan_versions` and `now`. `Event::rank` and `Task::approved` are now pub.
  - From cellix-agent to `cellix_wire::agent`: `AgentState` and `AgentEvent`.
  - Components takes `libc` on unix for the local clock, as the app does.
- Test: `a_task_page_draws_from_what_it_was_given` draws a task made in memory, with no log, git or transcript. It shows the name, the prompt, a changed file and its +12. It went red when the view ignored the changes it was given. The app's 22 Task tests pass unchanged.
- Pixel-identical: I toured the 8 task scenes before (7908b582) and after. The pictures differ only in the clock times, since the stand-in tasks are stamped from when the tour ran, and in the words after a time on the same row, which shift with its width. The screens' text is the same with times masked. Air: 0 under 8 px in both. ui-expert not run, since nothing drawn changed.
- Unverified: the Task page on the state route, which needs its values sent over the wire first. Next: todos.rs, now that `give` and `wrap` are in.
## 2026-12-20 · Merge int-039 (b302b2b3) into claude-life-noend, and a server that ended lets a late window go

- Merged batches 8 and 9. One conflict, desktop/src/terminal/pointer_tests.rs: the Workspace's fields are pub(super) for batch 8's files_ssh_tests, and noend's `_stop` stays last. files_ssh_tests' Workspace gets `_stop: None`, since its workspace runs on the far machine, which the fixture clears.
- The merge's verify failed `a_terminal_waits_for_restart_workspace_before_replacing_an_older_server` once under load (four runs alone passed). The old server's accept loop took each queued connection with `?`, and when a window's connection came in the same look as the step down that ended it, the ended server refused it and `cellix serve` exited 1 with "the workspace's server has ended". `headless::take` now lets such a connection go once the server has ended. Test: `a_connection_that_comes_as_its_server_ends_is_let_go_and_fails_nothing`, red before.

## 2026-12-20 · Nothing ends what an earlier Cellix left but the person closing its tab, and every path keeps one rule (Codex's review of 972979ce)

- Rule (a), claude-2's call: what an earlier Cellix left running (no token) runs on whatever else would stop it, until the person agrees by closing its tab, which asks. There's one place for it: `Session::runs_on`, checked in `Session::stop` and `Dock::close`. Everything goes through those: `cellix server stop`, with or without `--yes`, and Quit's Stop (`stop_all`), an agent's Stop, its parent's end, a task run again, a move, and an agent branch discarded with it running there (which now keeps the branch rather than loop). Each says so on the status bar (`runs_on_said`). `server stop` prints the names after "Stopped …", and lists a host whose notes can't be read as "unknown, left by an earlier Cellix" rather than skip it. The question it asks and `--yes` now cover only what it really stops. (b), a snapshot of the server's stop set by ids, waits for #107 (claude-desk: a new letter in `App::stop_members`).
- 1: so the server never ends what the CLI's look missed: it ends no such session at all. `yes_never_covers_what_an_earlier_cellix_left` is replaced by `server_stop_says_what_an_earlier_cellix_left_runs_on`, since `--yes` no longer has anything of theirs to cover.
- 2: `run_task` finds its own tab by the id it started with, never by name (`tasks.tabs`). It closes that tab through `close_session_tab`, the person's close, which asks if it still runs, and then it runs again only once they've said. A tab of another's with the same name stays, and the task opens one of its own. `watch_tasks` follows the id too.
- 3: a start counts as having run nothing only once its notes are seen gone, while it holds the lock (`give_up` says so). Notes that can't be taken away make it `launched`.
- 4: Move reaches the host first, with `Held::connect_in` in the workspace's folder, and only then keeps anything aside. It goes on only once that connection is seen to close (10 s). A host it can't reach, or one that doesn't end, runs on with everything put back (`hold::bring_back`), and the move says why and doesn't start. The far side of Move to This Machine (`handoff::take_here`) had the same gap: if it couldn't connect it went on anyway. Now it sends the conversation only once its agent is seen to end there, and refuses what an earlier Cellix left.
- 5: one rule, `own_store`, for every look at a hold folder, join, start, mark (`mark_project`, which now writes no-follow) and stopped record (`stopped` reads and deletes nothing elsewhere, `keep_to_resume` and `bring_back` keep to it). It walks every folder from where the cache starts down to the folder, and each must be a folder itself and this user's. The cache root may be the person's own link. A broker's join uses the workspace's own folder. The joining side's writer and reader threads are spawned fallibly too.
- 6: the PTY tests' `StopServer` and Desktop's `StopWhatRuns` and recovery's `Own` record what the test began with: the cache by its device and inode, the project folder, and the tokens of hosts already there. They end only what came after, in that very cache. A cache replaced since, or reached through a redirected parent, is left alone. Desktop's teardown takes only 32-character tokens. The PTY teardown gives all its handshakes five seconds in all.
- Also: the server's accept-loop race that failed the int-039 merge's verify is fixed in that merge commit.
- Tests, each red against the merged 972979ce first: `what_an_earlier_cellix_left_runs_on_through_every_stop_but_the_persons`, `an_agent_an_earlier_cellix_left_runs_on_its_parents_end_and_an_agents_stop`, `a_move_goes_on_only_once_its_agent_is_seen_to_end_here`, `an_agent_taken_from_here_goes_only_once_it_has_ended_here`, `a_start_whose_notes_cant_be_taken_away_is_never_said_to_have_run_nothing`, `nothing_goes_through_a_link_anywhere_below_the_cache`, pty's `a_tests_teardown_ends_only_what_came_after_it_began_in_its_own_cache` and Desktop's `stopping_what_a_test_left_ends_only_what_came_after_it_began_in_its_own_cache`.
- Left: the test teardowns' `cellix server stop` still addresses the server by its folder, with no runtime to expect; #107's `stop --expect` gives one. A same-user process that swaps a folder between the check and the use, as before. The `.bind` race Codex noted (a sibling swapped between bind and the first look) is unchanged: its name is random.

## 2026-12-20 · What noend itself brought in Codex's review of 9502151b

Codex held 9502151b with seven findings, plus three on cleanup and hardening. claude-2 asked which ones noend brought in and which int-039 already had. This entry fixes the ones noend brought in, each red first. The person's call, through claude-2: noend ships in 0.39 with what it introduced fixed, and what int-039 already had goes to a 0.40 to-do and the release notes: (1)'s kill without asking, (3), (4), (5), the store gaps and the partial inventory. (6)'s core, a task named like a browser or a terminal stopped unasked, was fixed here too, and claude-2 kept it in.
- 1: `server stop` asks about a host whose notes can't be read, as one it may stop, and never says it runs on. It may be a current host that the server holds by its own connection and stops. Only notes that say they have no token count as an earlier Cellix's (`hold::said_earlier`, replacing `maybe_earlier`). `UNREAD` now reads "unknown: its notes can't be read".
- 2: Stop and Quit no longer moves aside the resume record of what an earlier Cellix left running. That record stays beside the live socket, so it's joined again next time and isn't offered as a second copy to resume. The quit question, and the one asked when another window shows the workspace, both say what keeps running either way and that only closing its tab stops it.
- 6: a task is busy while its command runs, whatever it's called, so a task called Browser or Terminal is asked about before it runs again. Saying Stop to that question now runs the task again; before, it only closed the tab. Cancel lets the rerun go.
- 7: a branch discard checks every tab in the worktree before it stops any. If something an earlier Cellix left runs there, it stops nothing, keeps the worktree, and says so. Its question names the tabs that will stop.
- Lock: a start reads "nothing started" only from a lock read whole whose lines are exactly the host's: the bound socket first, then the mark. A word written in part that runs into the mark, a short read, or anything else counts as possibly launched.
- Tests, each red against 9502151b: `stop_and_quit_keeps_aside_only_what_it_stops`, `a_discard_that_cant_go_ahead_stops_nothing`, `a_task_run_again_runs_once_the_person_agrees_to_stop_its_last_run`, `a_task_called_like_a_browser_is_asked_about_before_it_runs_again`, `server_stop_asks_about_a_host_it_cant_read_and_never_says_it_runs_on`, `a_lock_whose_words_ran_together_is_never_taken_to_say_nothing_started`.
- Left: Desktop's own quit dialog doesn't yet say what runs on. The teardown inventories still skip notes they can't read.

## 2026-12-20 · A task runs again only by its own question, and only once its last run has ended (Codex's recheck of 841266a5)

Codex's recheck closed the resume record, the discard preflight, the busy predicate and the lock marker. It found three more, plus two wording issues, each fixed here red first.
- 1: Running a task again now asks its own question, "Run watch again?", whose Stop and Run Again carries the task. Before, the rerun waited under the tab's id. If that question was replaced, for example by the tab's own Stop question or by quitting, a later ordinary Stop of that tab ran the task again unasked. Now only that button can run it.
- 2: Stop and Run Again stops the last run but keeps its tab. The task runs again only once that run is seen to end: the child is reaped, or, for a run under a host, the host says the program exited (`Held::program_ended`, from its `EXITED` frame; a dropped connection doesn't count). If the end can't be told, or it hasn't come within 10 s, the task doesn't run and the status bar says why. Before, the new run started as soon as the tab closed, beside an old run that ignored the hang-up.
- 3: `said_earlier` reads the notes once, and counts them as an earlier Cellix's only if they parse as a whole job with no token. `{}` has no token but is no job, and was promised to run on. `server stop` also asks about anything `left_running` lists as unknown, whatever a second read says.
- Wording: the question asked when another window shows the workspace no longer says Stop Everywhere stops what runs on; that is said apart. Discard where something an earlier Cellix left runs says so at once, instead of asking a question that claims everything there stops; the check is made again when it goes ahead.
- Tests, each red against 841266a5: `a_rerun_goes_only_with_the_question_that_asked_it`, `a_rerun_starts_only_once_its_last_run_is_seen_to_end` (two runs share a resource that only one may hold), `the_shared_quit_question_never_says_it_stops_what_runs_on`, `discard_where_something_runs_on_says_so_rather_than_ask`, and `{}` notes added to `server_stop_asks_about_a_host_it_cant_read_and_never_says_it_runs_on`. `a_task_run_again_runs_once_the_person_agrees_to_stop_its_last_run` now presses Stop and Run Again and waits for the new run, rather than expecting it at once.

## 2026-12-20 · A rerun waits for proof and for nothing else (Codex's look at 7c26929d)

Codex closed 1, 3 and the wording, but found the rerun only partly fixed. As claude-2 asked, it's now one rule instead of more cases. A rerun that waits goes ahead only on proof that its last run ended (the child reaped, or the host's `EXITED`), checked within the 10 s. Anything else drops it, and the bar says "Stopped <task>. Run it again when it has ended.": any other question, quitting, its tab closing, an end without proof, or no end in time.
- 1: Running a task again never starts beside a run whose end wasn't proven, as when its host's connection went without a word. It says so instead. A rerun agreed to after its tab has gone runs nothing. The deadline is checked before anything starts.
- 2: Quitting drops a waiting rerun (`quit_now`), and the poll starts nothing once the app is quitting.
- 3: A task's tab stays when it ends, whatever its name, so a task called Terminal keeps its rerun.
- 4: Builds off Unix now compile: `Held::program_ended` has a stub there that proves nothing, so nothing reruns without proof.
- Tests, each red against 7c26929d: `another_question_drops_a_waiting_rerun`, `stop_and_quit_drops_a_waiting_rerun`, `a_task_called_terminal_keeps_its_rerun`, `a_rerun_whose_tab_is_gone_runs_nothing`, `a_run_whose_end_is_unknown_is_never_run_beside` (a stand-in host that goes without saying its program ended).

## 2026-12-20 · Nothing says Stopped without proof, no rerun is dropped silently, and a closed tab proves nothing (claude-2, from Codex on d810645c)

Codex closed the waiting rerun (quitting, proof, the deadline) and points 2 to 4. These are the last of noend for 0.39. claude-review checks the diff, with no Codex round after it.
- (a) The bar never says "Stopped" without proof. Every rerun not run says "<task> may still be running. Run it again when it has ended."
- (b) No rerun is dropped silently. Quitting, including Desktop's Stop with nothing left to ask, says so. So does another task run while one waits; that line is said again once the new run has started, so it's what stays on the bar.
- (c) Closing a task's tab before its run's end is proven doesn't forget the run. The dock keeps it, out of sight, in `Dock::ending`, polling it until its end is proven. Until then, running that task again, Rerun Last Task included, refuses with the same line and never starts beside it. A run whose host went without a word is never proven to have ended, so it stays refused until Cellix restarts.
- Tests, each red against d810645c: `a_quit_without_a_question_says_the_rerun_was_dropped`, `another_task_run_says_the_rerun_was_dropped`, `a_closed_tab_whose_end_is_unknown_is_never_run_beside`, and the new line in `another_question_drops_a_waiting_rerun` and `a_run_whose_end_is_unknown_is_never_run_beside`.
- Pre-release tour and Desktop scenes, my surfaces (2026-12-20): ran 62 terminal-tour scenes and 16 Desktop scenes on int-039 b0d86c0c with ui-expert (Sonnet) reading them; findings by surface and owner are in `.handover/tour-039-pre.md` of the codex-open worktree. Mine, fixed here: the empty Ports list's first line ("No ports yet.") is in the text's colour above the quiet explanation (`the_empty_ports_list_says_its_state_above_the_quiet_explanation`; written after the fix, not run red); the empty part of the upload and copy banners' progress bar is 35% of the accent, not 22%, so it can be seen on white (a colour, no test; the Desktop scenes `upload-light` and `upload-dark` should be retaken to see it). Open, for the lead: a dimmed Open's reason ("nothing listens on 8080 yet") has no room beside both buttons in most pane widths, so it isn't seen in the terminal tour at all and reads as part of the address in Desktop; options are a quiet second line for a dead-port row, the reason while the pointer is on the dimmed Open, or leave it. Also open: the banner's Cancel is an outlined pill beside Ports' filled Open and Stop, and the banner's padding above and below was read as uneven by the reviewer (I haven't measured it).

## 2026-12-20 · The tour's findings on my surfaces, fixed (claude-ports, from the lead's picks)

- Want: a question, a Compass decision and a clash are Question (amber, ANSWER); only TestFailed is Failed (red). Test: `what_needs_the_person_is_amber_and_only_a_failure_is_red`; `kinds_on_the_wire_map_to_what_they_want` changed (Clash and Compass now Question), red first. Context stays Done (green): no fifth Want.
- Desktop inbox (claude-desk's `alerts.rs`): a needs-you card's border and unread dot are amber; its buttons and the header's two are pills of `CARD_BUTTON_H`. Test `a_needs_you_card_is_amber_and_its_buttons_are_pills`, written after the change, not run red. N6 (the last card cut at the foot) is the scroll viewport, left.
- A1 (claude-surfaces' `app.rs`): the asking bar's wash starts `program_inset()` under the tab line; `agent_tab_tests` asserts at least `LINE_AIR` px. Ascenders of the label are left 7 px from the line: accepted in air-baseline.json as the same kind as the known ones.
- Ports: a port nothing listens on shows its reason on a quiet second line under its row (`PortRow::reason`, `lines`); hover covers both lines; `ports_last` counts lines. Tests changed in `ports.rs` and `port_tests.rs`, red first.
- Banner buttons take the height of a Ports pill where a client is drawn (`notice_button_h`); Cancel stays outlined. The upload track is `gamma_multiply(0.35)`. Unverified: ui-expert measured Cancel still taller than the pills before the last edit; not retaken.
- Not done: helper in desktop-agents scenes, a job named in desktop-quit-window-jobs-dark, Q1/R1/restart (claude-life). ui-expert's nits left: Ports pane side insets, dimmed Open contrast.
## 2026-12-20 · An answer that loses work waits 300 ms; a covered dialog and a same-display resize (Codex's recheck of ad643bff)

- Codex closed the layout ids, PDF letters and modified keys, and found more timing paths: Linux's zero-time look misses waiting keys (1), the 4 ms input slice lets the Ack go with input still waiting (2), Desktop's first frame acknowledges and takes that update's input (4), and a resize and a press in one read use the old geometry (6). claude-2 chose one rule for all four: an answer that loses work (`Choice::loses_work`) is taken only once the dialog's buttons have stood, unmoved, for 300 ms (`DIALOG_ARM`). A key or press sooner dims its button until then; Escape and Cancel answer at once. The pick moving doesn't restart the time; the buttons moving does. The acknowledgement rules stay.
- 3: a frame drawn without the dialog (the foot alone, under Notifications) carried the last pending layout, and its acknowledgement showed a dialog the window never had. A draw now says whether it drew the dialog (`DialogDrawn::drawn_now`); a frame without it clears the pending layouts and what was shown.
- 5: a resize to the very same display cleared the layouts and no frame came, leaving Escape alone. Every Resize now restarts the sender, so a whole frame shows the dialog again.
- 1, in part: a failed look at waiting keys counts as keys waiting.
- Tests, red first: `an_answer_that_loses_work_waits_until_its_dialog_has_stood` (App, stopped clock), `an_answer_that_loses_work_waits_300_ms_in_the_binary` (PTY: n at once dims Don't Save, n after 400 ms answers; red with the binary's wait at zero), `a_frame_without_the_dialog_shows_none_of_it`, `a_resize_to_the_same_display_shows_the_dialog_again`.
- Tests changed: unit tests run `App` with no wait unless they call `arm_dialogs` (claude-2's call: 33 tests answer as soon as they look). The zero is `cfg!(test)` only. PTY tests that press Stop and Quit read the dialog 400 ms first, and the quit loop in `a_links_copy_reaches_the_terminals_clipboard` presses again until Cellix exits.
- Left: 7 (an older window's clicks count on receipt) is accepted as version skew. Codex's note on 2 that a held Ack names its workspace by index, which a list change could shift, is left: the 300 ms rule covers what it could expose.

## 2026-12-20 · A dialog's 300 ms go by the window's clock (Codex's recheck of 0163907a)

- Codex left three paths: Desktop could start a dialog's time while the view was behind or before its first paint (4), a resize and a press in one terminal read could answer an old layout that had already stood its time (6), and input held up on its way could reach the server after 300 ms by the server's clock, though it was typed sooner. claude-2's one change for all three: the window keeps the time. A frame names the dialog placement it draws (`Frame::dialog`; the same number while the buttons don't move). The terminal starts the time when it presents that placement on the workspace in front with no layer over it, and drops it for every other workspace, on a resize it sends and on one it reads (`Workspaces::resized`, before the rest of that read). Desktop starts it at the paint that shows it and drops it when the view isn't painted in an update, on a resize and on a reconnect. Before each input both send `ClientMsg::Seen { dialog, ms }`, measured as the input is taken from the system. The server takes an answer that loses work only if the placement is the one it shows and `ms` is 300 or more; a refusal dims the button for 300 ms by the server's clock. A window from before 1.27 keeps the server's clock. Wire stays 1.27, unreleased: one new client message and one optional frame field, the golden unchanged.
- Tests, each red with its part switched off: `an_answer_goes_by_how_long_the_window_had_shown_the_dialog_as_it_read_it` (server: n read 50 ms in, arriving after the server's 600 ms, answers nothing; nor n of another placement, nor n with nothing said; n read 400 ms in answers), `a_dialog_stands_seen_only_from_the_paint_that_shows_it` (Desktop: a dialog taken in behind for 350 ms is too soon at its first paint; 350 ms painted is enough; behind again, the time starts over), `a_resize_in_the_read_of_a_press_starts_the_dialogs_time_again` (terminal workspaces, in process: n after the resize in one read leaves Save changes? up, n after it stood again answers). The binary's PTY test of the 300 ms passes unchanged with the terminal's clock.
- Tests changed: `a_frame_without_the_dialog_shows_none_of_it` and `a_resize_to_the_same_display_shows_the_dialog_again` send `Seen` as a 1.27 window now does.
- Left: a key the system held for 300 ms before the terminal read it counts as read then (crossterm gives no time of its own); the state route's `Action::Answer` has no wait and no sender yet; Codex's other 4 (Save over an outside change after the last disk look) is not in this round.
- The golden stream now carries both additions (claude-2's ask): the dialog frame names its placement (`Frame::dialog`) and a `ClientMsg::Seen` follows; `wire-1.27.bin` re-blessed, 1.27 still unlanded.

## 2026-12-20 · Desktop keeps a letter typed as a view comes back, unless a dialog is up (the person's call for 0.39)

- After Codex's review of bde23a36 the person chose to ship the dialog work in 0.39 with one fix first. A Desktop view back from behind dropped all the input of the update it came back in, so a letter typed into the editor at that moment was lost. It now drops that input only where a dialog is up, which takes every key and press: the last frame names a dialog placement, or a server before 1.27 tagged a Dialog region.
- Test changed, red first: `the_input_of_an_update_goes_before_its_frames_acknowledgement` asserted the old drop (["y"]); it now expects the letter typed as the view came back (["x", "y"]), failed with the old code, and adds the dialog case, where the n typed in that update answers nothing (["z"]).
- The five gaps in Codex's review of bde23a36 (hidden terminal time, stamping at send, a press before Resize, local workspaces timing from draw, Save over an outside change) are a 0.40 to-do, filed by claude-2.


### 2026-12-20 claude-browser: claude-review's recheck of db1a068d (#117)
- (1) `Kept` now holds a pending reset: a Clear empties the tab's state at once and leaves the live session's reset to whichever worker runs next, which does it first, so an action that cut the reset's channel short no longer loses the Clear (a cancelled reset stays pending; a refused one puts the marker back). (2) Desktop says "Cleared; the agent's action was stopped" when a Clear ended an action; the terminal says the action in progress ends first. (3) The terminal store has a per-port epoch, so a page that ends after a Clear cannot write its older emulation back. (4) The marker's press zone starts where its words start, so a cut-short bar leaves Take over its cells. (5) Sweep: pictures and manifest are written by temp file and rename (a link is replaced, not followed), a rerun replaces its own files, a failed reset or close is in the manifest and fails the command, and Ctrl+C or a termination signal stops between steps and still resets and closes the sweep's tab.
- Red seen for each of the seven (cancelled reset restored the marker; zone measured from the end covered Take over; write-back ignoring the epoch; silent Clear; swallowed clean-up errors; Ctrl+C ignored; manifest written through a link).
- Live Chromium proof written (`harness/live/browser_emulation.py`, run by `harness/x browser` through `browser_flow.py`): a fixture page that reports its width, scheme, pixel ratio, touch and overflow, read back after separate emulate, scroll and read actions, a full capture's size and first pixel, reset, a refused setting, and a four-cell sweep. Not yet run when this was written.

### 2026-12-20 claude-browser: the live Chromium proof (#117 gate)
- `harness/x browser` now ends with `harness/live/browser_emulation.py` against real Chromium in Desktop (Mac): a fixture page reports its width, scheme, pixel ratio, touch and overflow. Passed: 390 px and dark kept across separate emulate, scroll and read actions; light asked for while the host is dark; a full-page capture (600 px wide, dark pixels); a phone (3x, touch, mobile) after a reload; reset; a refused size leaves the page alone; a four-cell sweep with a manifest, overflow flagged only on the 390 cells, and its tab closed.
- Found only by running it, and fixed: (a) touch emulation needs `configuration: mobile` and the screen size, or Chromium ignores the viewport meta tag; (b) a page reads touch and the phone layout as it loads, so changing them needs the page loaded again: `emulate` and `reset` now say so (red seen on the unit test); (c) in phone mode Chromium lays an overflowing page out at its content width, as a phone does, so the page cannot see its own overflow: the sweep manifest records `page_width` and `overflows` (red seen) from the full capture's width.
- Unverified: the same fixture through the terminal browser on Linux, and over SSH. Mac Desktop only so far.

### 2026-12-20 claude-browser: claude-review's final lows on da613102 (#117)
- A Desktop Clear whose page has no channel yet no longer leaves an emulated page with no strip: the strip reads "Clearing emulation", offers nothing to press, and the draw loop claims the reset again each frame until it goes through (`Kept::clearing`, `begin_settle`/`end_settle`). A second Ctrl+C or termination ends a sweep stuck in a wait at once (`_exit(130)` after a line on stderr); the first still tidies up. The cut-short-bar test finds Take over by cell column, not byte offset.
- Red seen for the strip offering Clear while clearing, the second Ctrl+C, and the clearing flag; the column fix is a test correction with no behaviour to fail.

### 2026-12-20 claude-browser: the terminal browser on Linux, and what Electron does to emulation (#117)
- `harness/x browser-linux` (Docker, `harness/linux/browser.sh`): the terminal browser's own Electron on Xvfb, the Linux CLI from `harness/linux/build.sh`, as a user who is not root, running `terminal_input.py` for the process server and again with Cellix inside an `ssh -tt` session. The emulation prover (`browser_emulation.prove`) runs in it after the input proof; on the Mac, `terminal_input.py … process` runs it against the real terminal-browser. Manual, like the Desktop live proof; not in CI.
- Found with a raw CDP probe (`harness/live/cdp_probe.py`, `PROBE=1`): in the terminal browser's Electron the end of a DevTools session leaves the page's colour scheme light whatever was set, even after an empty reset. Size, touch, dpr, CPU and network hold between actions; the scheme and the other media settings hold only inside an action, so a picture or a sweep shows them right and a read after does not. The marker on this route now says "dark in actions" (`Emulated::summary_for(false)`), and the prover proves the scheme there by an action's own picture (`scheme_holds=False`).
- Not supported on the terminal browser: background tabs. Its Electron answers `Target.createTarget` with "Not supported", so a sweep there opens a visible tab; to be named in the release notes.
- The one-off over SSH (phone step: after `emulate size 390 844 --dpr 3 --mobile --touch` and a navigate the page read dpr 1, touch false, width 390 still held from the earlier plain size; the same run passed in process mode, and the SSH case passed alone on rerun): not reproduced. A cause that fits it: `Browser::tabs()` told the kept store which tabs are open from the tabs that have a target, so a list with a tab the browser had not yet given a target (one loading) made `forget_closed` drop the tab's emulation; the next session then applied nothing, and Electron's sticky size from before showed through. `forget_closed` now ignores a list that is not whole, with a red-first test. Unproven as the cause of that one run; if it recurs, look at the tab list at that moment.

## 2026-12-20 · int-039 batch 10 merged into int-040: the frame route's dialog safety on the shared dialog (claude-surfaces)

- 0.39's dialog safety (each layout drawn and shown, `Frame::dialog` and `ClientMsg::Seen`, the 300 ms an answer that loses work waits, letters by `confirm_letter`) meets int-040's shared dialog (`cellix_components::dialog`). The frame route now draws through the shared one: its layout (`dialog::buttons`) is what `DialogDrawn` records, and a button pressed too soon is drawn by it as `Dialog::dimmed`. 0.39's own button layout went; its rule that a row below the window answers nothing moved into `dialog::buttons`, so the state route has it too. The two `Choice::is_safe` and `Confirm::safe` both sides added were the same code, kept once.
- The server keeps both what a frame showed of the state question (`showing`, `question_acked`) and its dialog layouts (`dialogs`, `dialog_acked`), both settled on each Ack. Desktop offers state and `acks_shown` together, handles a state window's input before sending `Seen`, and draws state before taking stock of what was painted.
- Wire stays at MINOR 32; 0.39's additions are gated by fields, not numbers. wire-1.32.bin re-blessed (its sample now carries `Seen` and a frame's `dialog`; it failed before the bless), and 0.39's wire-1.27.bin comes along as that version's file.
- Unverified: a state window doesn't yet wait the 300 ms or report how long it has shown a question (in DESIGN); the Codex gaps from bde23a36 are claude-2's 0.40 to-do.

## 2026-12-20 · int-040 (batch 5 and int-039 batch 10) merged into claude-surfaces; a test that raced the Timeline

- The merge keeps both ways a new question gets a frame of its own (0.40's `question_sent`, which restarts the sender before the frame is made, and 0.39's `dialog_question`), and a state window's question now counts as on the screen only where the frame was really presented, as 0.39's acknowledgement does (`presented`, not a frame held back under a glide).
- Test fixed, not weakened: `a_new_question_in_the_same_pixels_waits_for_a_frame_of_its_own` compared the whole screen before and after a question asked again, and under load the Timeline's git read, off the main thread, finished between the two looks ("Reading…", then "Not committed yet"). It now waits for the Timeline to read before the question is asked. It passed alone six times out of six; the failure was in a loaded verify. The test is in int-039 and int-040 too.

## 2026-12-20 · A state window's question starts where it was asked, never on a loss (claude-review on ad94bb84)

- `state_question` sent `default = confirm.selected`, which another window's arrow keys move: a state window that got the question later started where someone else had been pointing. The question now keeps the pick it was asked with (`Raised::start`), carried over when it's asked again.
- And it never starts on what can't be taken back (`Choice::loses_work`, from 0.39, now in this tree): there it starts on the safe answer, or, where there's no Cancel, the first that loses nothing (Stop beside Keep Running starts on Keep Running).
- Tests, red first: `a_question_s_default_is_where_it_started_not_another_window_s_pick` (was Some(1)), `a_question_starting_on_a_loss_defaults_to_its_safe_answer` (was (0, Some(1)); its no-Cancel case was (0, None) under the first rule, which took the start where there was no Cancel).
- Next: #149, a state window's 300 ms wait and `Seen`.


- Closes the last entry's unverified item. `live_desktop_state_window_draws_a_real_programs_picture` runs the CLI built here with `CELLIX_STATE=on` and `SHELL=/bin/sh`, and opens a terminal with `Run("Terminal: New Terminal")`, as Desktop's own controls send commands. The state window's palette lists only what edits a file, so it can't open one yet. The test clicks into the terminal in the side pane and types an echo, then a `printf` of a 2×2 kitty-graphics picture. It waits until the drawn window holds the picture's 16 RGBA bytes, still on the state route.
- It is ignored by `harness/x desktop` (a real server and shell). The new `harness/x desktop-live [filter]` builds the CLI and runs Desktop's ignored tests named `live_`. It passes 4 of 4 here, in under 4 s. It goes red with `Held::fill` removed ("the picture never came").
- Found on the way: a state window's keys reach a program only after a press in it. A terminal opened from elsewhere doesn't take them by itself, which may be intended. The state palette has no Terminal commands.
- `harness/x desktop-state` is new. It runs Desktop's own tests (`desktop/src`, which `test-state` doesn't run) with `CELLIX_STATE=on`, so each view and each CLI a test starts take the state route. `state_gaps.py desktop` writes the failures to `target/desktop-state/gaps.md`, apart from the App list. claude-gate keeps a copy in its `.handover/desktop-state-gaps.md`, beside the App suite's list. First run: 265 passed and 10 failed. The failures are Ctrl+click and the pointer in the shell panel (4), the grid against its snapshot (2), Compass and the lead's Next in the project view (2), a restart rejoining its agent (1), and SSH views restoring their agents (1).
- Next: those 10, on Desktop's side or with whoever owns the surface.

## 2026-12-20 · The pointer over a Desktop state window is the window's own (#111)

- On frames the server answers each mouse move with `ServerMsg::Pointer`. A state window takes its moves itself, so Desktop's pointer stayed the arrow. claude-state's `state::Client::pointer()` (4b5a6db0, merged as 521bcc04) says the shape for where the mouse last moved. Desktop now reads it after each input the window takes.
- Test: `desktop_state_window_takes_its_pointer_from_the_window_at_once`, against the built CLI over a link 300 ms slow each way. It expects Text over the file's words, a hand over `notes.txt` (the tree's row), and Text again, each with no poll between the move and the read. Red first: Default where Text was wanted.
- Unverified: the hand over a path in a program's output with Ctrl or Cmd held, which comes with claude-state's 1.33 (1b146136). Desktop's pointer_tests on the state route check it once that is merged.
## 2026-12-20 · A state window's editor and side pane are sheets on the frame

- From claude-dstate's Desktop review (item 5, the frame route's rounded panel), taken on claude-surfaces' status row (cc526f12). On pictures, the editor (tabs and panes) and the side pane are each a rounded sheet (radius 28, edge `theme.border`) on the window's frame (`theme.activity`), as the frame route's sheets; the tree and the status row stand on the frame. They are drawn round the layout's areas at draw time (`window::sheet_edges`), so no rect moved: the status row, `Chrome.room` and the ◈ Compass button claude-gate is putting there are untouched. The line between editor and side pane is the frame, the side sheet starting half way into it. On cells nothing changes: the line stays a hairline.
- The side pane's program now stands a column clear of the window's edge as well as of its line (the air check found its text 2–3 px from the sheet's edge), so it's sized a column narrower. The editor's scrollbar thumb keeps to the left of its column (it was 7 px from the sheet's edge in the light theme).
- Tests: `the_editor_and_the_side_pane_are_sheets_on_the_frame` (ledger `state-sheets-on-the-frame`; red first): on a picture measure the two sheets' edges are the editor's and the side pane's areas, their corners on the frame's colour, the line between them the frame; on cells there are none. `a_window_shows_its_side_panes_program_beside_the_editor` and `the_side_panes_line_is_dragged_and_a_question_comes_first` now want the column at the window's edge too (red first: 120 against 119, 38 against 37 columns).
- Tour: 108-terminal-state, -light, -editor and -editor-light, air clean. The ui-expert found the dark theme's sheet edge faint, the gap between the sheets under a column, the right and bottom margins tighter than the top, and no rule under the Explorer's header. Each is how the frame route draws it (108-terminal-running, side by side), so the two routes are left alike; a change there is the theme's or the frame route's, for both. Its point on the dark thumb's contrast is the shared `theme.scrollbar`, as before.
- Next: claude-surfaces' tab-row items (they held them for this), then `state::Client::pointer()` and Ctrl/Cmd+click on a program's paths for claude-dstate, then 1.33 (document Find and suggestions).

## 2026-12-20 · Compass in a state window (#115 step 5, c3 part 2)

- On claude-surfaces' status row (cc526f12, int-040 batch 6). Where the server sends Compass (1.32), a ◈ Compass button stands at the status row's right end after the caret's place, with its name from 100 columns and how many things need the person, lit while the page shows, as the frame route's status item. `Chrome::draw_status` takes the button's width out of the room at the right (`status_end`), so what's said and the caret stay clear of it.
- The button opens All projects as the window's own tab, alone on the tab row, over the panes' room (`window::compass`, `CompassPart`); a project's row opens its page there, and presses go through `compass::press::take` (c3 part 1). The page's keys are its own (Ask Compass's question; Escape closes it) and never edit the file under it; Ctrl and Cmd keys go on to the window. The wheel scrolls the page; what a press opens is revealed. A file opened from the tree comes in front and closes the page. Where the page shows the Plan, the drift from the moment picked is asked for once.
- Desktop's Show Compass: the button and the tab's × send `ShowCompass`, so the server's view and Desktop's menu agree with the window. A summary whose `compass` changed opens or closes the page (`Window::show_compass`), sending nothing back, as soon as Compass has come; a new state window opens it where the summary has it open.
- Tests: `compass_opens_from_the_status_row_as_the_windows_own_tab` (the window against a replica: no button before Compass is sent; the button after the caret with the count; the tab alone over the file; typing edits nothing; a project's row opens its page and sends `Looked`; × and Escape close it with `ShowCompass(false)`; the summary opens it sending nothing) and `a_state_windows_compass_page_is_what_the_servers_compass_draws` (parity, through the real server: the window's page, cell for cell over its area, is what `view::page` draws there from the server's own Compass).
- Tour: 340-compass-state-all (dark, light) and 341-compass-state-map are new; 108-terminal-state now shows the button on the status row. Air clean. The caret now stands two columns before the button (one read as crowded).
- ui-expert, left as they are, since the button is the frame route's status item drawn the same way (202 measures the same) and this step keeps the frame route's pixels: the lit fill (`theme.tint`) barely shows on the light status row; the button is sized for more than it holds (about 10 px of air before its mark, 54 px after its words), which leaves uneven gaps either side of it. These are for both routes at once, passed to claude-2. The caret's "Ln, Col" at full size beside the button's 90% and the stray divider after "+" are claude-surfaces' status row, passed to them. Its question whether a project with things waiting still offers its answers here, with no sidebar: they're the page's Decisions view's (`Hit::Confirm`/`Dismiss`, sent as `Press::Answer`).
- Desktop rows: `terminal::desktop_resizes_a_workspace_over_the_stdio_bridge` (Show Compass on and off, waiting for "All projects") is the one this answers, for claude-dstate to rerun. The lead test in the same list is the Project setup page, moved to claude-surfaces.
- Not here yet, and said when pressed (as in part 1): charting a run, opening a project's file from the page, Give's menu, Discuss, a recommendation's to-do, answering every note at once, Manage harness, Settings. A research project's figures aren't asked for on the state route yet. The sidebar's Compass view (THIS PROJECT) has no place in a state window, which has no activity bar.
## 2026-12-21 · The To-dos list drawn from cellix-components (#115)

- `todos.rs`'s drawing is now `cellix_components::todos::View`: its rows, children under their parent, the fold and Clear done, Give on the row under the pointer, the add control, where a press lands and scrolling, with `number_label`, `priority_colour` and `priority_mark`. The app's `Todos` derefs to the view and keeps what reads `.cellix/todos.jsonl`: `show`, `reload`, `poll` and writing back the numbers.
- The values moved to `cellix_wire::review::todos`: `Item`, `State`, `Priority`, `CommentLink`, `YOU`, the two lengths, and `effective_states`, `effective`, `top_level` and `children`. cellix-review keeps the log, its events and replay, and re-exports them.
- A program's mark (`icon_colour`, `initial`, `paint_program_mark`, `ProgramMark`) moved from the dock to `cellix_components::icons`, and the dock re-exports it, so the list's owner mark draws from components.
- Test: `a_todo_list_draws_from_what_it_was_given` draws a parent with two children (one under way, with its active form) and a second to-do, with no log. It went red when the view listed none of the items it was given. The app's 38 to-do tests and cellix-review's 15 pass unchanged.
- Pixel-identical: I toured 11 scenes before (d272a466) and after: 160-163, 165-167, 14-agents and 57-dock-agents. 57-dock-agents is byte-identical. The rest differ only at a spinner (the row under way, the status bar's rust-analyzer, the agents' marks), and their text is the same with spinners masked. Air: the same 7 findings before and after, all an editor comment 1–2 px from a line at x=2286, already in d272a466. ui-expert not run, since nothing drawn changed.
- Unverified: the To-dos list on the state route, which needs its items sent over the wire first. Next: merge int-040 bca7386c (batch 7), then the next surface.
## 2026-12-20 · A state window says its pointer

- For claude-dstate's Desktop tests on the state route (gap (a)): a frame window's server answers a move with `ServerMsg::Pointer`, but a state window takes moves itself, so Desktop's pointer stayed the arrow. `state::Client::pointer()` now says it, by the frame route's rules: a bar over the editor's text and a program's screen, a hand over the tab rows (the editor's and the side pane's) and the tree, the two-way arrow on the side pane's line and while it's dragged, the arrow elsewhere and under a question or the palette. It's a pull: clients ask after each input. A move now notes where the pointer is whatever takes it (the side pane, the palette, or input waiting for a line), not only when the editor takes it; a wheel or a press doesn't, as on frames (noting every input broke `the_tab_strip_is_the_same_on_frames_and_on_state`, a tab lit after the wheel).
- The terminal client reads it after each state input into the pointer it sets by OSC 22, as it does a frame's. Desktop's side is claude-dstate's (`cellix_view.rs`).
- Tests: `the_pointer_says_what_a_press_does_where_it_is` (ledger `state-window-pointer`; red first, as it didn't build without `pointer`), with a program and with the tree; `a_state_window_says_its_pointer_over_the_file_and_the_tree` (ledger `state-window-pointer-in-terminal`) against a real server: red with the client's line taken out ("default" against "text").
- Not the same as the frame route yet: the hand over a link or a path in a program's output with Ctrl held, and over the status row's chips (claude-surfaces' row, where claude-gate's Compass button goes). The link's hand comes with the Ctrl+click that opens it (gap (b), 1.33's `OpenFrom`).
- No tour: the pointer isn't in the pictures.

## 2026-12-20 · Ctrl or Cmd opens what a state window's program names (wire 1.33)

- For claude-dstate's Desktop tests on the state route (gap (b)), folded into 1.33 by claude-2. On frames a Ctrl+press on a terminal's `src/main.rs:12` or web address opens it; a state window's side pane did nothing. Now a Ctrl or Cmd press on the side pane's program reads what its output names there (`ProgramPart::named_at`): the cell's own link (OSC 8), a web address, or a file and its line, read as one line across rows the program printed past the edge. It sends `Action::OpenFrom { name, line }` on the program, even one that takes the mouse, as frames do.
- The server (`App::state_open_from`) opens a web address as a page, as frames do, and finds a file from the program's folder, then the one it started in, then the workspace's, as `session_file` does. It tells the window which document it opened with `Change::Opened { id, line }`, to that window alone: only the server knows which file the name meant. The window puts it in front once the shell lists it, the caret on the line (one out of view comes to the middle), and the keys go to it. A name that's no file is refused: "No file called … here".
- With Ctrl or Cmd held the pointer is a hand over a web address, or over a word that looks like a file: a folder, a line or an ending. Frames show the hand only for a file that's there; a state window can't ask, so the server's refusal says it instead.
- Wire 1.33: `Action::OpenFrom`, `Change::Opened`, and `Start.minor`, the server's minor (0 from an older one), since a window had no way to know it. A window under a server before 1.33 asks it to open the file from the workspace's folder (`Action::Open`), without the line, and says it can't open links. A window before 1.33 that sends `OpenFrom` anyway is refused. `wire-1.33.bin` blessed, and `wire-1.32.bin` added to the replays.
- `place_in`, `places_in`, `path_edge`, `place_of` (dock.rs) and `web_spans` (threads.rs) moved to `cellix_components::links`; the old paths re-export them.
- Tests: `a_ctrl_press_on_a_path_in_a_programs_output_opens_it_at_its_line` (ledger `state-window-open-from-program`; red with the window not following `Opened`: A stayed in front), `open_from_a_program_puts_the_file_it_names_in_front_at_its_line` against a real server (ledger `state-server-open-from-program`; red with the link's 1.33 flag off), `a_start_from_before_1_33_reads_as_minor_0` (ledger `wire-start-minor`).
- Not done: a press on a comment's mention (#12) or an agent's name in the output, which frames also open. On frames only Ctrl opens, not Cmd. No tour: nothing drawn changed but the status row's words.
- Desktop needs nothing new: it sends the press, and the window acts on it. `Start` gained a field, so Desktop's two `Start` literals in `state_route/tests.rs` gained `minor: 0`.
- Next: the rest of 1.33, document Find and suggestions on the state route.

## 2026-12-20 · Find in a file on the state route (wire 1.33)

- Ctrl+F (Cmd+F) in a state window opens the frame route's Find bar at the top right of the pane, with the keyboard and the selection's words where they're on one line. Find (`Find`, `Looked`) and its bar's drawing, layout and presses moved to `cellix_components::find`, with `draw_switches` and `draw_icon`; the frame route draws its bar through them (`App::draw_find` keeps only its clearing over the side pane), so the two bars are one. `crate::find`, `search::draw_switches` and `toolbar::draw_icon` re-export them. `draw_bar` takes its count from the caller, since a state window counts the server's matches.
- A state window holds only the lines it shows, so the server finds. Wire 1.33: `Action::Search { query, case, whole, regex }` on a document, answered to that window alone with `Change::Matches { id, revision, matches, invalid }`, each match a line and column in chars to another; again after each edit (`Watched.search`, found once a revision), and after a snapshot. An empty query stops it. A window from before 1.33 that sends it is refused. `wire-1.33.bin` blessed again.
- The window (`window/finding.rs`) waits for a batch that took its search, so matches of the search before don't land. The first match at or after the caret is selected and counted, the others marked in `theme.found`, the one it's on in `current_match()` and, on pixels, ringed in the focus colour, as the frame route's editor marks them. Enter and Shift+Enter, Down and Up, and the bar's arrows go round them (one out of view comes to the middle); Alt+C, Alt+W and Alt+R flip the switches and ask again; Ctrl+F again selects the words. Found again after an edit, it stays on its match. A press in the text gives the file the keyboard with the bar staying; Esc closes it and stops the server. The bar follows the file in front. Saving, closing, the tabs and the palette's keys still reach the window from the bar. A server before 1.33 says "This server can't find in files".
- Tests: `find_asks_the_server_and_marks_and_goes_round_its_matches` (ledger `state-window-find`; red with the window not taking the server's matches: "No results"), `find_in_a_file_is_answered_by_the_server_through_the_whole_file` against a real server, a match 350 lines past what the window holds (ledger `state-server-find`; red with the link's 1.33 flag off). Golden: a search, its matches, an invalid regex's, and the stop.
- Tour: 108-terminal-state-find and -light (new, at 11-find's size), and the frame route's 11-find, 11-find-select, 40-hover-find, 108-terminal-find, 12-search-switches and 02-code-zoom-find for the moved bar. The air check marks the state route's match edges (2–4 px from the next letter): pixel for pixel they're the frame route's (a mark covers exactly the matched letters, as VS Code's), whose zoomed scene has the same in the baseline; accepted for the two new scenes. 11-find-select and 12-search-switches report their known comment-line finding under a shorter words key ("outrun its" for "outrun its c"), at the same 2 px.
- The ui-expert (sonnet) found the bar's place, size, field, switches, count, buttons, panel and marks the frame route's. Its points: the current match stood on no line band, since the pane drew its caret line only with the keyboard; now the pane marks the caret's line while it's the one in use and draws the caret only with the keys, as the frame route does with Find open (in the test). The missing chevron is meant: the state bar finds and doesn't replace yet, as the frame route's over a terminal has none. Words cut by the bar's left edge (4 px) are the frame route's too (11-find's baseline). The faint found colour on dark is the shared theme's, both routes.
- Not yet: Replace (the bar has no chevron on the state route); Find in the side pane's program has its action (1.30) but no bar.
- Next: suggestions (the frame route's completion list at the caret) on the state route, 1.33.
## 2026-12-20 · A real program's picture in a Desktop state window, live (#111)

- Closes the last entry's unverified item. `live_desktop_state_window_draws_a_real_programs_picture` runs the CLI built here with `CELLIX_STATE=on` and `SHELL=/bin/sh`, and opens a terminal with `Run("Terminal: New Terminal")`, as Desktop's own controls send commands. The state window's palette lists only what edits a file, so it can't open one yet. The test clicks into the terminal in the side pane and types an echo, then a `printf` of a 2×2 kitty-graphics picture. It waits until the drawn window holds the picture's 16 RGBA bytes, still on the state route.
- It is ignored by `harness/x desktop` (a real server and shell). The new `harness/x desktop-live [filter]` builds the CLI and runs Desktop's ignored tests named `live_`. It passes 4 of 4 here, in under 4 s. It goes red with `Held::fill` removed ("the picture never came").
- Found on the way: a state window's keys reach a program only after a press in it. A terminal opened from elsewhere doesn't take them by itself, which may be intended. The state palette has no Terminal commands.
- `harness/x desktop-state` is new. It runs Desktop's own tests (`desktop/src`, which `test-state` doesn't run) with `CELLIX_STATE=on`, so each view and each CLI a test starts take the state route. `state_gaps.py desktop` writes the failures to `target/desktop-state/gaps.md`, apart from the App list. claude-gate keeps a copy in its `.handover/desktop-state-gaps.md`, beside the App suite's list. First run: 265 passed and 10 failed. The failures are Ctrl+click and the pointer in the shell panel (4), the grid against its snapshot (2), Compass and the lead's Next in the project view (2), a restart rejoining its agent (1), and SSH views restoring their agents (1).
- Next: those 10, on Desktop's side or with whoever owns the surface.

## 2026-12-20 · A state window's palette opens agents and terminals (#115, claude-dstate's Desktop tests)

- On the state route, Desktop's `restart_saves_before_launch_and_rejoins_the_same_running_agent` and `dropped_ssh_views_restore_git_plain_and_alias_folders_and_their_agents` typed "Open Codex" into Ctrl+Shift+P and got "No matches". A state window's palette listed only what edits the file in front. And with no file open it sent commands to the shell, which ran none.
- `commands::on_workspace` names what works on the workspace: Open Claude Code, Open Codex, Open Gemini CLI, New Terminal and Toggle Terminal. A state window's palette lists these and always sends them to the shell, even with a file in front. The server's `state_command` runs them there with or without a file open, as the frame route does. A command on the shell that works on a file is still refused, with the same words.
- Tests:
  - `the_palette_sends_the_agents_and_the_terminal_to_the_shell` (components): red, since nothing was sent.
  - `the_palette_starts_a_terminal_in_a_window_with_no_file` (server, through the codec): an empty workspace's palette shows "Agent: Open Codex", and New Terminal starts a program the side pane shows. Red with the server's old refusal: no side pane came.
- No wire change: `Action::Command` on the shell was in 1.16's shape already, only refused. An older server says it works on a file.
- Unverified: claude-dstate's two Desktop tests on the state route; I'm handing them back to claude-dstate.

## 2026-12-21 · Audits: failures, layout and axe (#117, 0.40, wire 1.36)

- `cellix browser [--tab ID] audit failures | layout | axe`, one wire verb `Input::Audit` (wire 1.36; `AUDITS_SINCE`, `browser_audits` on the view, an older Desktop is told "Update Desktop to audit pages" at once). Each runs through the shared `cdp.rs`, so Desktop and the terminal browser answer alike.
- **failures**: the console's errors and asserts, exceptions (`Runtime.exceptionThrown`), the browser's own error log (`Log.enable`: blocked and failed loads) and the page's resource timings that answered 400 or more or not at all. The console collector now keeps exceptions and log entries; the terminal browser lets `Log.enable` replay as it does `Runtime.enable`, and Desktop's `page.mm` keeps the two new events and turns the Log domain off again. A plain `console.log` is not a failure.
- **layout**: overflow against the width the tab is **emulating** (`viewport.width`), not `innerWidth`: in a phone layout Chromium makes the page as wide as its content, so the page cannot see its own overflow; the outermost elements past the edge are listed with their left and right. Then the layout shift (sum and the worst three with their element, shifts after input left out) and the timings (first byte, first and largest paint, DOM ready, load). A tab not emulating is measured against its own window.
- **axe**: axe-core 4.11.4 vendored unmodified (`cdp/axe.min.js`, 564 KB, MPL-2.0 beside it as `LICENSE-axe-core.txt`; source URL and the registry's integrity checked against a lockfile's sha512) and run in the isolated world by our wrapper `axe.js`; each violation with impact, count, and the first five elements' selector and box (left, top, width, height in viewport CSS px) and why. GUIDE.md's licence credits name it. The binary grows by the file as it stands (it is embedded as is, uncompressed): about 564 KB on a 112 MB release build.
- Tests, red seen: `overflow_is_measured_against_the_emulated_width_not_the_pages_own` and `content_that_fits_the_emulated_width_is_no_overflow` (limit taken from `innerWidth`: "No overflow … 520 px wide in 900 px"); `failures_are_the_console_errors…` (exceptions dropped) and `axe_findings_come_with_the_boxes…` (box column broken). Also `a_tab_that_isnt_emulating…`, `a_page_with_no_failures_says_so`, `a_page_axe_finds_nothing_wrong_with_says_so`, `the_vendored_axe_is_the_unmodified_release_with_its_licence`, `audit_commands_become_the_wire_verbs`, `a_desktop_before_the_audits_is_told_so_at_once`. `wire-1.36.bin` blessed and wire-1.33's replayed.
- Unverified: the JavaScript (`layout.js`, `axe.js`) has only run against a fake page here; it needs the live Chromium proof (the fixture with an overflow at ≤ 480 px, on the Linux container and on Desktop). Desktop's `page.mm` change is built by verify but not exercised. `Log.entryAdded` carries no frame, so a subframe's failed load can appear in `failures`.
- Next: live proof of the three audits on the fixture, the skill recipe, Desktop background tabs, results and gap rows.
## 2026-12-20 · A run whose end can't be seen any more is run again only when the person says (claude-review of c743ea6c)

claude-review found c743ea6c's (a), (b) and (c) closed wherever an end is seen. Two gaps remained, both fixed here. This is the last change to noend for 0.39.
- **A run whose end can never be seen.** A task whose host connection dropped without a word can never prove its end, and run_task used to refuse that task until Cellix restarted. Running it again now asks "Run <task> anyway?". The detail opens with "<task>'s last run may still be running." Cancel comes first and is what Enter does. In int-039's dialog rules Cancel is the safe answer and Run Anyway loses work, so Run Anyway has no letter and waits for the dialog to stand. Run Anyway closes the old tab or forgets its run in `Dock::ending`, then runs the task.
- **Where the end can still be seen**, as with a closed tab whose host still answers, the plain refusal stays.
- **A dropped rerun is no longer hidden by a refusal.** When asking to run a task drops a waiting rerun and the new task is itself refused, the bar says both, the drop first.
- **Tests, red against c743ea6c:**
  - `a_run_whose_end_is_unknown_is_run_again_only_when_the_person_says` and `a_closed_tab_whose_end_is_unknown_is_run_again_only_when_the_person_says` replace the two "never run beside" tests.
  - `a_closed_tab_whose_end_can_still_be_seen_is_refused_and_a_drop_still_said` is new.
## 2026-12-20 · The gone-server retry test waits for the server to be gone (Desktop flake)

`terminal::reconnect::retry_on_a_gone_ssh_server_offers_start_again_and_recovers_the_edit`
failed once under load in claude-dstate's verify: `Blocked(Startup)` where `Mismatch` was
expected. It passed 6 of 6 alone. The test stopped the server, then retried as soon as the old
bridge ended. The bridge ends when the server says goodbye, but the server's route lets the
socket go up to 250 ms later (`route::serve` checks every quarter second). A retry in that
window reached a server on its way out, not a gone one. The outage the test means outlasts
the server, so it now waits for the server's socket to go. It first asserts the socket was
there, so the wait can't pass on a wrong path. The state assert now prints the connection's
diagnostics.

Unverified: I couldn't reproduce the failure or tie the bridge's `startup` word to one error
in that window. A real Retry pressed within that quarter second might still read
"Couldn't open the workspace" instead of "stopped while disconnected". If it happens again,
the diagnostics will say what the bridge reported. Passed 3 of 3 alone after the change.
## 2026-12-20 · A cell size the terminal says late is taken, so a press lands by it (claude-2's flake under load)

- `pty_a_press_in_pixels_lands_on_its_line_after_a_resize` failed under load 18–23 in claude-panels' verify ('line 12Z' for 'line 14AZ'). The cause is in the code: after a resize settles the loop asks the cell's size and cellix-term waits 250 ms for the answer; past that it took the window's pixels over its rows, 23 px a row where the terminal's are 20, and the answer that came after was dropped by crossterm as a sequence it couldn't parse. A terminal over a slow SSH link would do the same, and presses low in the window landed lines above the pointer until the next resize.
- The crossterm fork now hands a whole `CSI 6 ; h ; w t` over as `Event::CellSize(width, height)`, and the loop takes it as an answer in time, before the input read with it, so a press in the same read lands by it.
- Tests, red first: `pty_a_press_in_pixels_lands_on_its_line_when_the_cell_size_comes_late` (the real binary; the fake terminal answers every question after the first 400 ms late; failed with 'line 12Z'), `test_parse_csi_cell_size` (crossterm's parser; in the fork, whose tests the gate doesn't run (`test = false`), so it isn't in the ledger: the PTY test is the proof). The old test is the same fixture with no delay. Branch `claude-surfaces-cellsize` on int-039 7c6456e7, for batch 11.
## 2026-12-20 · The guard's own tests run on a quiet machine, disk included

Done:
- On int-039 7c6456e7, `harness/test_guard_queue.py` failed 12 of 17 tests with "never started", and so did every 0.39 verify. The real disk had 19 GB free, under the guard's 20 GB floor, so each job waited ("waiting: disk free 19 GB"). The tests faked memory and load, but not the disk. claude-desk found it.
- The fakes are now one checked-in folder, `harness/guard-fakes`: `memory_pressure`, `sysctl` and a `df` that says 500 GB available. Its README says why. The queue tests put it first on the guard's PATH in place of the copies each test wrote.
- The reap tests now do the same. They had read the real machine for memory, load and disk, so a full disk failed them too: each job waited out `CELLIX_GUARD_WAIT` and exited 75. Their three copies of the guard environment now call `env()`.
- Red first, with a stand-in `df` saying 5 GB placed ahead of the real one on PATH:
  - The old queue tests failed (2 of 2 tried, "never started").
  - An old reap test failed after 120 s.
  - With the fakes, the queue tests (17) and the reap tests pass under that same 5 GB disk, and on the real one.

## 2026-12-20 · A Cellix that runs on after a stop says where it is (claude-2: pty flake in claude-dstate's verify)

`a_stop_as_the_terminal_closes_still_ends_cellix` failed once under load in claude-dstate's verify, with "attempt 2: still running". The test gives Cellix 6 s to end after a stop and the terminal closing.
- **Measured here:** it ends about 0.2 s after the stop alone, and 0.24 s at background priority (`taskpolicy -b`). Cellix's own watch thread ends it 2 s after any stop, and no lock was found that the watch could wait on.
- **So it was stuck, not slow.** Raising the clock would only hide that, and it would weaken a test of Cellix's promise to end.
- **What changed:** the test keeps its 6 s. Before it kills a Cellix that ran on, it prints what each thread was doing: `sample` on macOS, each thread's state and wait channel on Linux. The next failure will name the block.
- **Unverified:** the cause itself. It hasn't recurred here.
## 2026-12-20 · Desktop's tests stop the servers they start before they return (claude-desk)

Two Desktop tests left a server behind under load, and batch 10's guard failed verify on them:
`bare_prompt_starts_the_workspace_on_the_console_without_a_legacy_launch` returned while its
`cellix serve` was still in a git call, and `a_missing_local_runtime_can_be_reopened_from_the_banner`
left a session host. Every Desktop test that opens a workspace with the real CLI only
disconnected at its end, so each could. They now hold a `tests::Served`, made once the test's
folders are named and before its windows, so it's dropped after them and before the folders.
It stops each folder's server with `cellix server stop --yes`, run with the environment the
server ran in (a guest's home, a cleared environment, a TMPDIR of the test's own), then waits up
to 30 s until nothing runs from the folders or their sessions folders (`ps`), and fails the
test if something still does. `Served::under` does the same for each server running under a
guest's home, found from `ps`, for the console tests whose picker chooses the folder. 22 tests
hold one: in `tests.rs`, `closing.rs`, `terminal.rs` and `grid_paint.rs`.
With noend in int-039 a server no longer ends by itself, and `StopWhatRuns` stops some of the
same tests' servers first: a stop that says the server didn't stop (still stopping, or told
already) is recorded and asked again once after 10 s, and only what still runs at 30 s fails
the test. The compass test holds both.

All passed under the guard with no leftovers named. The first try missed the compass test's
second folder and the console tests' servers, which have no sessions folder; the guard named
both, which is how they were found. Not shown red: the leftovers depended on load.
`terminal/lead.rs`'s test is left to claude-harness's own fix (e7e54934), not yet in int-039.
## 2026-12-20 · A dialog test that raced the Timeline (claude-surfaces, for batch 11b)

- `a_new_question_in_the_same_pixels_waits_for_a_frame_of_its_own` compared the whole screen before and after a question asked again, and under load the Timeline's git read, off the main thread, finished between the two looks ("Reading…", then "Not committed yet"): it failed a loaded verify of the 0.40 merge and passed alone six times out of six. It now waits for the Timeline to read before the question is asked, so both looks see the same Timeline; what it checks is unchanged. Not reproduced red on demand: the race needs a read slower than the test's steps.

## 2026-12-20 · The Linux check proves Desktop was really checked

Done:
- claude-dstate found that in the Linux image, cargo took an unchanged desktop tree as fresh, even in a new target folder. So Desktop's test and Clippy steps could pass without checking anything.
- `harness/linux/check-inner.sh` now touches `desktop/src/main.rs` before each Desktop step. A step whose log has no "Checking cellix-desktop" or "Compiling cellix-desktop" line now fails, naming its log.
- Where the tree is and where logs go can now be set by the environment, with the container's paths as defaults (`CELLIX_CHECK_SRC`, `CELLIX_CHECK_OUT`), so `test-check.sh` can run it.
- Red first: `test-check.sh` runs the inner check with a stand-in cargo that prints nothing. It failed against the old script (passed when it should fail) and now fails naming both Desktop steps. A stand-in that says it checked and compiled Desktop passes, and `main.rs` is newer after.

## 2026-12-20 · The Linux check prunes its target volume and gives OrbStack's disk back to the Mac

Done:
- The check's target volume, `cellix-server-linux-target`, had grown to 68 GB, since nothing pruned it. OrbStack's disk image on the Mac grows with it, and the Mac ran under the guard's floor. claude-2 cleared it by hand.
- New `harness/linux/prune.sh` runs inside the check's container under its lock on the target, before any build. It acts only when the Mac is under the guard's floor (`CELLIX_GUARD_PRUNE_GB`, 30) or the target holds more than `CELLIX_CHECK_TARGET_GB` (40). Then, in each of cargo's own profiles, never through a link, it removes:
  - Unit folders (`build/<crate>/<hash>`) with nothing written in 12 hours, but only when a build has written another unit of the same crate in those 12 hours.
  - Incremental sessions left alone for an hour.
  - `check.sh` reads the Mac's free disk and passes it in.
- Pruning by age alone would have taken 918 of Desktop's 996 units. Cargo writes nothing into a unit that is still fresh, so they were old but in use, and every check after a prune would rebuild them. The rule above takes only units that a newer one of the same crate replaced: 31 of Desktop's, today.
- After a prune, `check.sh` trims OrbStack's filesystem from a privileged container, the way claude-2 did (`nsenter -t 1 -m -- fstrim -av`): deleted files free nothing on the Mac until then. The check's own result stands either way. Its line goes in the run's `prune.log`.
- Tests:
  - New `harness/linux/test-prune.sh`, run by `harness/x check`:
    - Red against a prune that does nothing.
    - Passes under the Mac's bash 3.2, current bash, and the check's image.
    - It covers when it prunes (floor, size, an unread disk, room to spare) and what stays: a unit still being written, a crate's only unit, names that aren't hashes, the older layout, a folder with no `.cargo-lock` (taking that check out fails the test), and a profile through a link.
  - `test-check.sh` checks that the Mac's free space is passed in. It checks that a trim follows a prune and none follows no prune, with the check's exit kept. It checks that the inner check prunes before it builds. It is red against the old scripts.
- On the real volume, read-only: the prune's look takes half a second (21 GB).

Unverified: a real check run that prunes and trims. Today's volume is under both limits.

## 2026-12-20 · The guard makes its job's process group itself, so bash has nothing to warn about

Done:
- The guard started its job under `set -m`, so bash made the job's process group. Now and then bash printed "child setpgid … Operation not permitted" into a job's log. claude-2 saw it in logs.
- The job's leader (the `hold_group` perl) now makes its own group with `POSIX::setpgid(0, 0)`, and `set -m` and `set +m` are gone.
  - Before naming the group, or ever signalling it, the guard waits until the group exists.
  - The leader resets INT, QUIT, TERM and HUP to their defaults before it runs the job. Without job control, bash would leave INT and QUIT ignored in a job it starts in the background; with job control it doesn't.
- No red test: 60 runs of both guards (plain, `--gpu`, SLOTS=3) never printed the warning. bash prints it only when it starts something under `set -m`, and the job's start was the guard's only such start, so with no `set -m` there is nothing left for it to warn about.
- Checks: the reap and queue suites pass. By hand, the job is in its leader's group, with INT and QUIT at their defaults.
### 2026-12-20 claude-browser: Ctrl+1..9 show the pane's Nth tab (#139, wire 1.28)
- Ctrl+1 to 8 show the focused pane's tab with that number and Ctrl+9 its last, as VS Code on a Mac: the file's tabs, or the side pane's (views then sessions, as the row shows them) while it has the keys, where the digit never reaches the shell or agent in front (`ShowTab` joins the commands that leave a session). A number past the last tab does nothing. Cmd+1..9 stay workspaces in Desktop; on Linux and Windows Desktop the same Ctrl+digits show tabs (workspaces are Ctrl+Shift there).
- Only a Ctrl+digit the terminal reports as itself counts: `Key::Number` is made from a CSI u key (a new `KeyEventState::CSI_U` the vendored crossterm parser sets) or Desktop's own Ctrl+digit; legacy bytes arrive as the keys they stand for (Ctrl+3 Esc, Ctrl+4 split, Ctrl+7 comment) and keep their meaning (claude-2 agreed this design). Wire 1.28: `Key::Number`, `NUMBER_KEYS_SINCE`; a client sends it to no server older than 1.28 (terminal client and Desktop both drop it), tested at 1.27 and 1.28; `wire-1.28.bin` blessed.
- Said where it's used: each file tab's hover and each side-pane tab's hover end with its key (Ctrl+9 on the last of nine or more); the palette lists View: Open Tab 1..8 and Open Last Tab with their keys; Keyboard Shortcuts lists them through `defaults()`. A person's own `Ctrl+5` binding still wins for the reported digit.
- Red seen: without the CSI u check a legacy Ctrl+4 showed tab 4 instead of splitting; without the version gate the 1.27 server got the key; without the hover key the tab said nothing; the side pane test failed before `ShowTab` was a leaving command (the digit went to the session).

## 2026-12-20 · A notice's Cancel is a Ports pill from the first frame (claude-ports)

- The pill's height was stored under `egui::Id::unique`, which is a new id each call, so Cancel never got it (a6b8c903 kept it in a thread-local); and it was read from the last paint, so the first frame lacked it. `CellixView::pill_height` now works it out from the cell's size (`lay_out` and `button_in_row`), before any paint. The upload banner's Cancel in `harness/x scenes upload-dark` is about 38 px (Ports pills 34 px; the outline adds the rest), was 46.
- Unverified: no unit test holds it (the picture does); the banner geometry tests were not changed. This commit is merged with int-039 7b2a9c1d (batch 11a).

## 2026-12-21 · Suggestions on the state route (wire 1.33)

- Typing a word in a state window asks the server what completes it, and the frame route's list shows at the caret. Wire 1.33: `Action::Suggest { at, forced }` on a document, the caret's byte placed past others' edits as an edit's is, answered to that window alone with `Change::Suggestions { id, typed, items }`, each item a `Suggestion { label, kind }` (`SuggestionKind`: Symbol, Keyword, Key, Word). `typed` is how many characters before the caret a pick replaces, which a key in `\ref{` makes more than the word's. None closes the list. A window from before 1.33 that sends it is refused. `wire-1.33.bin` blessed again.
- The server ranks as the frame route does: `App::rank_suggestions` now goes through `App::suggestions_at(index, head, (asked, page), symbols)`, which `App::state_suggest` calls for a window: the words of every open file, the file asked about first, the language's keywords, an env file's keys, and inside `\cite{` and `\ref{` the paper's keys. A state window shows no page, so prose suggests as its text does on frames, after three letters.
- The window (`window/suggesting.rs`) asks after a letter, digit or underscore, after Backspace while the list shows, after a mark in a `.tex` file (`\ref{sec:`), and on Ctrl+Space. It keeps only the answer to its last ask. Up and Down pick. Tab, Enter outside Markdown or a press on a row puts the word in as the window's own edit. Esc, a move, a press elsewhere or an empty answer closes it. The list's drawing moved to `cellix_components::suggest` (`area`, `row_at`, `draw`), which the frame route's `draw_suggest` uses too.
- Two limits keep a letter's cost on the wire to its edit's, which `the_trace_on_the_state_route` holds to 100 B remote. That trace types into the start of a word, so every letter had asked and got the word it was in back: 129 B. First, the window doesn't ask while typing into the start or middle of a word, where that word would complete itself; Complete still asks there. Second, once nothing completes the word as typed, nothing will as it grows, since ranking matches the typed letters in order, so typing on in that word doesn't ask until something else is typed. The frame route still suggests mid-word.
- Tests:
  - `typing_a_word_asks_the_server_what_completes_it_and_tab_puts_the_picked_one_in` (components; ledger `state-window-suggest`): red with the window not taking the answer.
  - `suggestions_are_ranked_by_the_server_from_every_open_file_and_a_papers_keys` (server; ledger `state-server-suggest`): words from this file and another open one, Tab's edit on the server, the refusal, and `\ref{sec:i` completed to `sec:intro`. Red with the link's 1.33 flag off.
  - Golden: an ask with four kinds of answer, and Complete's ask with none.
  - `find_asks_the_server_and_marks_and_goes_round_its_matches` asserted that typing sent one act. Typing now asks too, so the assertion counts the edits instead; it still checks that the key reached the file.
- Tour: 108-state-suggest and -light, and 108-frame-suggest, which the tour lacked, all new: "lim" typed on a new line of queue.rs, and the list with "limit · word". The ui-expert (sonnet) found the two routes' lists alike relative to the caret, with nothing clipped or covered. The air check's three findings on each dark list ('limit' and 'word' 6 px under the list's top edge, 'word' on its bottom) come from the list's one-row look, the same on both routes, so they are accepted for the two dark scenes. On light, the picked row's lavender stands only faintly off the white list, the frame route's too: noted, not changed.
- Not yet: the language server's words reach the frame route only, since its answers come later and to the frame app. Next is a per-window ask the LSP answer follows.

## 2026-12-21 · A file the client opens by name comes to a state window at its line (claude-dstate's Desktop tests)

- On the state route, Desktop's `ctrl_or_cmd_click_in_the_shell_panel_opens_a_file_at_its_line_or_a_page` and its SSH variant sent `WireCommand::OpenFile("…/docs/plan.txt:2")` and waited for "plant the rows" and "Ln 2". The server opened the file in the frame app at the line, but told the state window nothing, so it stayed on the file it showed.
- The server now tells the window that asked which document it opened, with `Change::Opened { id, line }`, as it does after a Ctrl+press on a program's output (1.33), and the window puts it in front with the caret on the line. `App::state_id_of(path)` finds the document, which `state_open_from` now uses too. No wire change: `Opened` was in 1.33 already; its doc now names `OpenFile` too. A window before 1.33 isn't told and stays where it was, as before.
- Test: `a_file_the_client_opens_by_name_comes_to_the_front_at_its_line` (server; ledger `state-server-open-file-at-line`): `docs/plan.txt:2` by absolute path comes to the front with the caret on line 2 and "Ln 2," shown, another window isn't moved, a name without a line comes at its top, and a window before 1.33 stays. Red before: the window never got there.
- Unverified: Desktop's two tests on the state route; claude-dstate runs them. Next: the menu on a program's link (Open Link, Copy Link).

## 2026-12-21 · A link's menu in a state window's program (claude-dstate's Desktop tests)

- On the state route, Desktop's `the_pointer_follows_cellix_and_ctrl_or_cmd_click_opens_an_agents_file` and its SSH variant made a plain secondary press on `https://example.com/term/a` in a program's output and waited for Open Link and Copy Link. None came.
- The frame route's menu moved to `cellix_components::menu`: `Menu`, `Item` and `Outcome` are generic over what a row does (`Choice`: the submenu's row, a command's keys, and the width a comment sort needs on cells). `crates/cellix/src/menu.rs` keeps `Action`, implements `Choice` for it, and names `Menu<Action>` and `Item<Action>` as `Menu` and `Item`, so the frame route's code didn't change. The readers its tests used (`labels`, `offers`, `selected_label`, `chosen_label`, `action`, `rows`) are public now, not test-only. Its geometry tests moved with it into components, with a stand-in action; `nested_menus_offer_only_commands_the_client_can_use` stays in cellix.
- A state window (`window/link_menu.rs`) opens it on a secondary press on what the output names (`Named`, as the hand shows): Open Link and Copy Link on a web address, Open File and Copy Path on a word that looks like a file. Open sends `OpenFrom` as a Ctrl+press does; Copy puts it on the clipboard and says so. While it's open it takes every key and press, the pointer is the arrow and nothing under it lights, as on frames; another secondary press is taken afresh. No wire change.
- Differs from frames: the window can't ask whether a file is there, so the menu shows on a word that looks like a file and the server refuses one that isn't, and Copy Path copies the name as printed.
- Tests:
  - `a_secondary_press_on_a_link_in_a_programs_output_opens_its_menu` (components; ledger `state-window-link-menu`): red before the press opened anything.
  - `a_secondary_press_on_a_programs_link_opens_its_menu` (server, a real program; ledger `state-server-link-menu`): red with the press's arm switched off.
- Tour: 108-state-link-menu and -light, and 108-frame-link-menu, which the tour lacked. Air: 0 new. The ui-expert (sonnet) found the two routes' menus alike in size, padding, border, shadow and place. On light, the white menu stands off the white terminal by its border and shadow only, as every frame menu on light does: noted, not changed.
- Unverified: Desktop's two tests on the state route; claude-dstate runs them.
## 2026-12-21 · A state window waits 300 ms before an answer that loses work (#149, wire 1.35)

- On frames, 0.39 takes an answer that loses work (Don't Save, Discard) only once the window has shown the dialog's buttons 300 ms, unmoved, by its own clock (`ClientMsg::Seen`), so a key typed for what was there before never answers it. A state window answered at once: an Enter or an n typed into the file as the question came could throw the edits away.
- The state window's question now keeps when it was first presented (`Asking::since`): kept while it stays presented where it is, started again once a resize moves it, and cleared when it's behind another workspace or covered (`Window::unseen`, from the terminal client's `Space::unseen` and from Desktop when a view went unpainted). Its answer to a server of 1.35 is `Action::AnswerSeen { index, ms }`, the time read as the key or press is taken. To an older server it's `Answer`, as before.
- The server (`App::state_answer`) refuses one that loses work under 300 ms, "That came before the question was shown: answer it again"; Save and Cancel go at once. A window before 1.35 sends `Answer` with no time: the server times it from when it told that window of the question (`TreeLink::sent`), by the workspace's clock, as it does an older frame window's.
- Wire 1.35 (claude-2: 1.34 is claude-desk's #107): `Action::AnswerSeen`. `wire-1.35.bin` blessed, red first (the bytes changed without a bump), and `wire-1.33.bin` added to the replays.
- Tests: `a_state_answer_that_loses_work_waits_until_the_window_has_shown_it_300_ms` and `an_older_state_window_s_answer_that_loses_work_waits_300_ms_from_when_it_was_told` (server, through the codec), `an_answer_says_how_long_the_question_had_stood_on_the_screen` (the window). Each red with its rule off.
- Merged with int-040 batch 8, whose Find (`Action::Search`) went into 1.33 and its file: `AnswerSeen` stands after it, and `wire-1.35.bin` was blessed again to hold Find's samples too.
- Not yet: the refused button isn't drawn dimmed until it can be pressed, as on frames; the window says the refusal on its status row instead. That's the next commit, with a redraw when the 300 ms are up.

## 2026-12-21 · A state window's button pressed too soon is dimmed until it can be pressed (#149, part 2)

- Part 1 had the server refuse an answer that loses work under 300 ms, and the window said "That came before the question was shown" on its status row. A frame window's dialog instead dims the button and lights it once the 300 ms are up, and never sends it.
- A question's buttons now say which can't be taken back (`Button::waits`, 1.35, from `Choice::loses_work`; Don't Save waits, Save and Cancel don't). A window under a 1.35 server doesn't send one pressed before the question had stood 300 ms: it draws it dimmed (`Dialog::dimmed`, as the frame route does) and says when it can be pressed (`Window::wake`). The terminal client redraws then (a deadline in its loop, from `Workspaces::state_wake`), and Desktop asks egui for a repaint then. The server's own check stays for a window that sends anyway.
- `wire-1.35.bin` blessed again (1.35 isn't released): its golden question has a button that waits.
- Tests: `a_button_that_waits_pressed_too_soon_is_dimmed_until_it_can_be_pressed` (the window; it waits the real 300 ms), and `a_state_answer_that_loses_work_waits_until_the_window_has_shown_it_300_ms` now checks that only Don't Save waits. Red with the window's check and the server's flag off.
- The server tests' state window (`state_harness::StateClient`) now presents what it draws as having stood 300 ms, as a person who read the question, the way a unit test's `App` doesn't wait unless armed: `the_question_is_the_same_on_frames_and_on_state` pressed Don't Save on a question presented that instant, which the window now holds back.
- The first verify caught the terminal loop asking the workspace in front for its wake after the last workspace had gone (an index out of bounds, in six PTY tests): `Workspaces::state_wake` now answers none then.
- Merged with int-040 batch 9, whose suggestions added to 1.35's file too: `wire-1.35.bin` blessed again from the merged stream.
- Unverified: the redraw at the 300 ms in a real terminal and in Desktop, by hand or tour. No tour scene shows a question pressed too soon.
## 2026-12-21 · Desktop's pixel check blends a native row's ink (#111)

- On the state route `desktop_draws_the_grid_the_server_sent` and `desktop_rasterizes_code_with_its_own_font` failed on the file's row from the sheet's edge rightwards. The test was wrong, not Desktop. A state window has no path row under its tabs, so the file's first line is row 1, touching the tab's rect. `native.rs` therefore draws that row as a tile and a transparent texture of server ink. The test's `render_screen` copied each texel's RGB over what was under it, so the ink's clear pixels came out black. It now blends egui's premultiplied colour as the GPU does. Ink kept with its own 8-bit alpha and blended back rounds once more than the rasterizer drawing it in place, so channels where a partly clear texel was blended may be 1 off (`assert_same_blended`). Everything else stays exact, and the other pixel tests still compare strictly. On frames the words are on row 2, clear of the tab, which is why it passed there.
- Red first: on the state route the first test differed from (253, 0): Desktop (0, 0, 0), the snapshot (52, 55, 65). Green on both routes now, with the 5 other grid_paint tests.
- Unverified: the Menlo test then stops on the state route at Cmd+Shift+8 (the imported VS Code binding) not opening Settings. That's the Settings and shortcuts part of claude-gate's list, so I've routed it, not taken it.

### 2026-12-21 claude-browser: `PERF_DUMP` shows what a binary wrote, by action (0.40)
- `harness/x perf` with `PERF_DUMP=dir` keeps each binary's output over the measured window, a marker before every sampled input; `python3 -I harness/live/perf_dump.py dir [action]` prints the bytes per action and per kind of sequence, and the image sizes sent. It found where 0.39's hidden-case bytes came from: `c9cdd2c5`'s code font makes each painted row a taller, larger image (1275×50 → 1235×57 px), with the same frames, tiles and placements. To-do #150 is a cheaper encoding.
- Test `harness/live/test_perf_dump.py` (in `harness/x check`'s Python tests); red seen with the cycle count doubled.

## 2026-12-21 · Settings in a state window (#115, wire 1.37)

- A state window opens Settings from its palette (Open Settings, sent to the shell: `commands::on_window`) or at the scope Desktop's gear names (`OpenSettings`), and draws it where the files stand, alone on its tab row, with the page's own component. The server sends the page open in that window as `Object`/`Change::Settings` (`cellix_wire::settings::Shown`), whole as it changes, and `Gone(SETTINGS)` once it's put away; each window has its own page, as each view has (`server/state_settings.rs`, `app/settings_state.rs`). Esc lets go of the filter, then a scope, then closes; Ctrl+W closes. Opened over Compass's page (batch 9's window tab), Settings is drawn over it and its input goes before Compass's (as written at the merge; no test opens both).
- Where the window stands on the page is its own: a section, a scope and the filter, through `SettingsPage::navigate`, which the frame route's presses now use too. A press that changes something goes back as `Action::Settings(Press)` on `SETTINGS`, and the server does what the same press does in its own window. `Press` names a setting's word by the lists the page offers, so a word it doesn't offer is refused.
- Moved to `cellix_wire::settings`, re-exported where they were: `Section`, `EditorView`, `Found`, `Plan`, `CustomAgent`. New: `Press`, `Values` (owned), `Shortcut`, `Preview`, `Shown`, `SETTINGS_MINOR`. `SETTINGS` is object 4. Golden `wire-1.37.bin` blessed with a Settings conversation.
- A state window's grid now says its rows are roomy where its measure's are, as the frame route's does (`grid.roomy`): without it Settings' filter field and segments were drawn for the terminal's short line, and the air check found the filter's words 4 px from its edge. The other state scenes are byte-identical with it.
- Settings' tab is the frame route's page tab in both routes: `tabs::draw_page`, moved from the app's `draw_page_tab` (which Setup's tab draws with too), its mark in the tab's own colour, with the row's line under it. The ui-expert's review of the first pictures found the window's tab had the side pane's accent mark, no line under the row, and its × a pixel off.
- Tests: `settings_opens_in_a_state_window_and_its_presses_change_the_setting` (ledger `state-settings`): the palette opens it, the minimap's switch pressed in the window turns it off on the server and the page comes back saying so, the gear opens it at "This window", Esc twice puts it away. Red with the server's link sending nothing. `a_window_before_settings_is_never_sent_the_page` (a 1.36 window). `a_window_grid_is_roomy_where_its_rows_are` (red first). `settings_tab_in_a_window_is_the_frame_route_page_tab` (red with the old tab: the accent mark).
- Pixel-identical frame route: I toured the Settings scenes before (1e545739) and after. The pictures differ only at the status row's rust-analyzer spinner, and the text is the same with spinners masked. New scenes: 108-terminal-state-settings and -light, beside 15-settings-appearance; air clean.
- Unverified: Settings opened over Compass's page in a state window; recording a command's keys from a state window (the press goes to the server, which records there); Desktop's `desktop_rasterizes_code_with_its_own_font` on the state route, which also needs the imported Cmd+Shift+8, next. `SETTINGS = 4` and minor 37 may meet 1.34–1.36's numbers at merge. Next: a state window reads key bindings, defaults and imported, through cellix-input's keymap.

## 2026-12-21 · A state window reads its view's key bindings (#115, wire 1.38)

- The server sends the view's bindings in the shell (`Shell::keybindings`, a BTreeMap so it encodes the same each time; none to a window before 1.38). Desktop's keyboard, its imported VS Code keys included, already replaced the view's on the server (`use_keyboard`), so it reaches the window by the same road whether Desktop or a terminal draws it.
- The window reads its shortcuts (Ctrl, Command, Alt, function keys) through `keys::Bindings::command(key_event(..))`, as the frame App does, in place of the Ctrl letters it had by hand: cellix-input's defaults (Ctrl+, opens Settings, Ctrl+1..8 and Ctrl+9 show a tab, #139) and the person's keys over them. What a key is bound to the window does itself or runs as its palette runs a picked command (`run_command`, extracted from `run_picked`, which Select All's wait for its head now has from both); a command the palette doesn't list leaves the key as it was. The palette labels commands with the person's keys.
- Tests: `a_state_window_reads_its_views_key_bindings` (ledger `state-key-bindings`): Ctrl+2 and Ctrl+1 change tabs, Ctrl+, opens Settings, Desktop's import (`WireCommand::Keyboard`, mac) makes Cmd+Shift+8 Open Settings, and Ctrl+, no longer does. Red before the change; with the server sending no bindings it fails at Cmd+Shift+8. `the_views_bindings_are_the_windows_keys` (red at the palette's label), `ctrl_and_a_digit_shows_that_tab`, `a_window_before_bindings_is_sent_none`. Golden `wire-1.38.bin`, and the 1.13 shell test now carries bindings an old window passes over.
- Desktop's `bare_prompt_starts_the_workspace_on_the_console_without_a_legacy_launch` left the workspace server its button starts running past the test (guard.log on 12-17, 12-20 and here, where it failed this verify with exit 70): it now stops it through its own host as it ends (`StopWhatRuns`), as the pointer tests do.
- Unverified: Desktop's own `desktop_rasterizes_code_with_its_own_font` on the state route (claude-dstate's), which this should satisfy; a keymap other than the simple one (vim, Neovim) on the state route, where the window still edits as the simple keymap does; key hints elsewhere in a state window, which show defaults.

## 2026-12-21 · Compass opens a project's file in a state window (wire 1.38, claude-gate)

- A press on a project's file in a state window's Compass page (a paper's section at its line, a run's file or figure, a configured architecture's source) was "isn't in this window yet". It's `Press::Open { root, file, line, evidence }` now (1.38, `compass::OPEN_SINCE`, claude-2's number: 1.34 to 1.37 are others'). The server opens it as its own window's Compass does and answers that window alone with `Change::Opened`, so the file comes to the front at its line where the page stood (the page closes, sending `ShowCompass(false)`).
- Refused, with a test for each: a root that isn't a tracked project's; `../secret.md`, `docs/../../secret.md`, `/etc/hosts`; a link inside the project that leads out, plain and as evidence; and a window before 1.38 that sends it anyway. The check is `brief::inside`, which `evidence_file` now uses too: plain names only, then the canonical path must be under the canonical root.
- Tests: `a_projects_file_pressed_in_compass_is_opened_by_the_server` (the window, at 1.33 and 1.38), `compass_opens_a_tracked_projects_file_for_a_state_window_and_nothing_outside_it` (the real server); the components press test now uses Manage harness for "not here". `wire-1.38.bin` blessed; 1.33 and 1.35 replayed.
- Merged int-040 6376d0b7 (batch 9) first, a fast-forward.
- Not here yet: Give's menu, then research figures (pictures by path), next.
## 2026-12-21 · The language server's words in a state window's suggestions (claude-state)

- A state window's list had the words of open files, keywords and keys, but not the language server's, which a frame's list ranks in when it answers.
- The language client asks with a tag now (`Client::completion_for`, answered as `LspEvent::CompletionFor(tag, words)`); `completion` and `LspEvent::Completion` are the frame route's as before, so a state window's answer never lands in a frame view's list. The app keeps the last 16 tagged answers (`App::state_symbols`). On `Action::Suggest` the server sends its own words at once, as before, and asks the language server at the window's caret, the file's text sent to it first (`App::state_ask_symbols`). The link keeps that ask (`SymbolsOwed`); when its answer is in and the document is still at the revision asked, the next delta sends the list again with the language server's words ranked in. No wire change: the window takes a later `Suggestions` for its ask.
- Test: `a_language_servers_words_join_a_state_windows_suggestions` (server, a stand-in language server that says where it was asked; ledger `state-server-suggest-language-server`), red before (the list never had a symbol).
- Known limit: once the server's own words are empty for the word typed so far, the window stops asking as it grows (`dry`); if the language server's answer comes after another letter, it's dropped, so such a word comes with Complete (Ctrl+Space). The list's look is the existing one, so no new tour scene.

## 2026-12-21 · Replace in a state window (wire 1.39, claude-state)

- A state window's Find bar found only. It now replaces too: Ctrl+R, Replace in File in the palette (with Find in File, which wasn't there either) or the chevron open the replace row; Tab, Enter, Alt+Enter and the row's two buttons do what they do on frames.
- The server replaces (`Action::Replace`, wire 1.39, claude-2's minor, shared with the coming `dry` flag for suggestions): a window holds only the lines it shows, and a regular expression's groups need the words matched. One match goes as bytes at the act's revision, moved past others' edits as an edit is (`rebase`) and replaced only where the query still matches exactly there; Replace All is one undo step, sent as one splice from the first match to the last. Tracked changes make each a suggestion, as the frame route's bar does. Its splices come to every window as others' edits, as a command's do: the window doesn't predict a replacement.
- `cellix_components::find::Find` gained `idle`, so a state window's bar without the keyboard shows no caret in either box now that it can have two. The pointer is the text bar over the replace box too.
- `wire-1.39.bin` blessed, red first (the bytes changed without a bump); `wire-1.35.bin` joins the replays.
- Tests:
  - `replace_sends_the_match_the_bar_is_on_and_goes_on_from_it` (the window; ledger `state-window-replace`): red with the go-on rule off, and with the minor out of reach.
  - `replace_in_a_state_window_replaces_on_the_server_one_match_or_all` (server, through the codec, with another client's edit before the match; ledger `state-server-replace`): red with the server's arm off.
  - `a_state_windows_replace_puts_groups_in_refuses_a_moved_match_and_marks_tracked_changes` (the app; ledger `state-app-replace`).
- Tour: 108-state-replace and -light, and 108-frame-replace to compare. Air: the same findings as the Find scenes already accepted (code in the match marks, code under the bar's edge).

## 2026-12-21 · A state window keeps asking while a language server may answer (wire 1.39, claude-state)

- Closes the limit left by 579abe2c: a window stopped asking as a word grew once an answer had none (`dry`), so a word only the language server knew, typed on faster than it answered, never came on the state route. A frame window has no such gap, and claude-2 asked for it in 0.40.
- `Change::Suggestions` gains `more` (1.39, with Replace: one minor, `wire-1.39.bin` blessed again, red first): the server sets it on the answer it sends at once while it has asked the language server. The window stops asking only on none with no more to come, and a list asked for with Complete before a word stays open, empty, for the language server. When the language server answers with nothing for a list that had none, the server sends none with no more, so the window stops asking as before. `Applied.suggested` carries it (`replica.rs`, the Suggestions arm only; claude-dstate told first).
- The server now asks the language server as the frame route does: with Complete, or once a word is long enough for a list. It asked at every letter before.
- Tests: `a_language_server_still_to_answer_keeps_the_window_asking` (the window; ledger `state-window-suggest-more`), red with the flag ignored; `a_word_only_the_language_server_knows_comes_though_typed_on_before_it_answers` (server, a stand-in language server that answers after 0.5 s; ledger `state-server-suggest-more`), red with the flag never sent.
- A language server that never answers keeps a window asking at each letter, as a frame window asks it at each letter.

## 2026-12-21 · A state window's scrollbar takes a press and a drag (claude-state)

- A state window drew its panes' scrollbars but a press on one placed the caret on the line beside it. Now a press on the track brings the line that row stands for to the middle of the pane, and a drag from it follows the pointer until the button comes up, as the frame route's editor does (`Editor::scroll_to_row`); the caret stays. The pointer is the arrow over it. `window/scrollbar.rs`, and `Pane::track` (claude-dstate's pane.rs, with their yes).
- A jump only moves the view: the window asks for the lines there as it does for the wheel's, and claude-dstate's pacing (#111) reads a jump past all asked as fresh.
- Tests: `a_press_and_drag_on_the_scrollbar_scroll_through_the_file` (the window; ledger `state-window-scrollbar-press`) and `a_press_on_a_state_windows_scrollbar_brings_that_part_of_the_file` (server, a 3000-line file; ledger `state-server-scrollbar-press`), both red with the press's arm off.
- No tour scene: nothing drawn changed, and a tour step names a place by its words, which a scrollbar has none of.
## 2026-12-19 · A restart never ends what can't move unasked (Codex's restart review, 3)

- `cellix server restart` keeping sessions ended an ACP agent's conversation and any program in a terminal no host holds, with no word: both run in the server itself. Now the server stays and answers `Staying{ending}` (wire 1.29, after #139's 1.28 in batch 11b; golden file added) naming them in the person's words; the CLI asks on a terminal or exits 6 with `{"ending":[…]}`, and `--anyway` (`Shutdown.end_unheld`) restarts, ending them. Desktop asks "Restart {name}'s server?" ("Claude Code’s conversation and the shell in Terminal 2 can’t move to the new server, so restarting ends them. Everything else moves.") with Restart Anyway in red and Cancel the default, Return answering Cancel; ui-expert reviewed it. A browser isn't named: it has nothing worth keeping.
- A peer from before 1.29 judges a restart by whether the server ends, and can't read `Staying`: it's let go with nothing ended, and the server notes why in its windows and `server.log`. That older CLI still reports the restart as hung; it can't be told more.
- Tests, red first (the server's refusal and Desktop's exit-6 handling turned off; the browser filter left out): `a_restart_never_ends_what_cant_move_unasked` (real server, a stand-in ACP agent and a held shell: exit 6 naming only the conversation, a 1.22 peer let go with no Bye and nothing ended, `--anyway` ends the old server and the agent), `what_ends_with_the_server_is_named_as_the_person_knows_it` (an unheld terminal named by its tab, a browser not), `a_restart_that_would_end_what_cant_move_asks_and_return_cancels` (Desktop, stand-in CLI), `what_ends_reads_as_desktops_own_words` (Desktop's apostrophes), `a_shutdown_from_before_1_26_never_asks_to_end_what_cant_move` (wire). Scenes `restart-ending`, `restart-hung`.
- Unverified: a real ACP agent (Claude Code over ACP) through a Desktop restart on SSH; the integration test proves an unheld terminal only at the app level, since every terminal in a server test has a host.

## 2026-12-21 · The close dialog says Close where nothing quits, and the restart scene names one product (review of the restart branch, Q1 and R1)

- **Q1.** The close dialog's red button said "Stop and Quit" for every scope, though only closing the window quits Desktop. A workspace or a machine now says "Stop and Close".
  - The sentence above the buttons names the same label, held on one line by no-break spaces.
  - It also names what closes: "this workspace closes", "these workspaces close", or "Cellix closes" for the window.
  - The idle window's button is "Quit", under "Quit Cellix Desktop?", as macOS has it.
- **R1.** The restart scene said "Cellix CLI" in light and "Cellix Desktop" in dark, at 0.38.1, older than the build. Both now name the Cellix CLI at one minor above the build.
- **ui-expert reviewed the six quit and restart scenes.**
  - The wording is right.
  - Its first air findings came from three pictures taken at 1x, while the baseline is 2x, so they were not accepted.
  - Three more, older than this change and left for later: the restart dialog's buttons are shorter than the close dialogs' and it has no hairline; "Restart now" isn't Title Case; the machine scope repeats the machine in each row.
- **Already in place, from the same review list:** the Restart Workspace Server scene (`restart-menu`); recovery's `Own` ending only what it recorded, through `Began` (noend); `StopWhatRuns` with `--features visual` alone.
- **Before this (d14f443d), restart item 3 was brought onto int-039 2c3f52d4:**
  - wire 1.29 over #139's 1.28, golden re-blessed;
  - the older-peer test at 1.28;
  - an int-039 core test's `Shutdown` given `end_unheld: false`;
  - the restart test now stops its restarted server and waits for it to end, after the guard named it as left running.

## 2026-12-21 · A server left in line for the folder ends when it's asked to (#109 review, claude-harness)

- With restart review 3 merged under #109, `restart --start` can leave this Cellix's server in line for the folder while the old one stays for what can't move; it waits on for a confirmed `--anyway` and ends itself after `AFTER` (30 s). It ignored SIGTERM meanwhile, since `start_headless`'s handler only sets a flag, so a logout or a Stop waited out those 30 s.
- `serve_after` takes a `given_up` check, and `Lock::wait` waits in 50 ms steps asking it; the server passes `headless::stopped`. The check sits in the wait itself, not around `run_after`'s, so the `.after` marker is taken away on the way out and a later `launch_after` doesn't take a stale one for a server in line. `serve` passes one that never gives up.
- Test, red first (still running 5 s after SIGTERM): `a_server_waiting_in_line_for_the_folder_ends_when_asked_to` (a real server holds the folder; one in line gets SIGTERM, ends with 0 within 5 s, leaves no marker, and the folder's own server is untouched).

## 2026-12-21 · The lead test stops what it started through tests::Served (#109, claude-harness)

- `desktop_starts_the_approved_project_lead_in_local_and_ssh_workspaces` had its own `Stop` guard, a second stop at its end and its own wait on `ps` (e7e54934). With claude-desk-serve's `tests::Served` merged, it makes one after its home is named and drops it after the window and before the home: the project's server is stopped as it ran (`XDG_CACHE_HOME` under the home), and what runs from the project, its sessions folder or the home, where the leads run, is waited for, asked again at 10 s and failed at 30 s, also when the test fails first.
- Unverified: nothing new; the test was run alone and in verify.
## 2026-12-21 · The restart dialog has the close dialogs' buttons, and a machine's close names the machine once (ui-expert's review of the quit and restart scenes)

- **The restart dialog** ("Restart Cellix Desktop?") had 28 px buttons and no hairline. It now has the close dialogs' measures: 32 px buttons, their item spacing, and a hairline over the buttons. Its button reads "Restart Now", in Title Case as theirs do.
- **Closing a machine's workspaces** says the machine once, under the title ("Local · 2 open"). Each workspace is listed by its name alone; before, each row ended "· Local" too.
- **Tests, red first:**
  - `the_update_dialog_has_the_close_dialogs_buttons_and_hairline` failed first on the case, then at 28 px.
  - `closing_a_machine_names_the_machine_once` failed on "Orchard · Local".
- **Unverified:** the 2x air check on these scenes. Tonight's captures are 1x, as the screen is locked, and the 2x baseline can't judge them. The recapture is noted in RESUME.
### 2026-12-20 claude-browser: the browser PTY tests wait by their state, not 4 to 6 seconds
- `pty_browser_button_owns_its_terminal_and_retries_*` and `pty_browser_startup_failures_keep_the_reason_and_retry_in_the_pane` waited 4 to 6 s for "Missing browser runtime", "Install terminal-browser?" and the steps after; at load 18 to 23 the pane took longer and they failed, then passed alone. Each `until` now allows 30 s and still returns the moment it sees its words, so a quiet machine loses nothing. Not reproduced under load here; the three pass alone.
- Test `a_notices_buttons_are_the_pill_height_on_the_first_frame` (red first: with the old height the buttons are 24 points, the pill 21.84 at the test's cell size); the banner geometry tests were not changed. This commit is merged with int-039 7b2a9c1d (batch 11a).
## 2026-12-21 · The reaper skips a process that ends while it's read

Done:
- claude-ports' verify on 2c3f52d4 failed a job that passed (exit 70): "reading pid 40987's program failed, errno 2". One of this user's processes, started during the job, was listed and read, then ended before its program was read. A process that is exiting fails `proc_pidpath` (and the folder read) with ENOENT, not ESRCH, and the reaper took any errno but ESRCH or EPERM as a read it couldn't trust.
- `MacOS._failed` now reads the process again on any other errno. Gone, or a zombie, it is gone, as ESRCH already was. Still running, it is unsure as before, so a live process whose program can't be read stays unproven. The details read itself isn't read again.
- Red first: new `Vanished` tests in `harness/test_guard_reap.py`. A stand-in libproc ends the process inside `proc_pidpath` (or the folder read) and fails with ENOENT. The program read, the folder read and a whole look (`snapshot`) failed on the old reaper, as in claude-ports' log; the fix passes them 5 runs of 5. A process still running that gives ENOENT stays Unsure. The whole reap suite passes, 50 tests.

## 2026-12-21 · The dark theme's scrollbar thumb reads (claude-state)

- The dark thumb was the strong wash it shared with the minimap's view and a page's edge, 1.57 to 1 on the sheet: under VS Code's dark thumb (1.68) on a bar 0.4 of a column wide, so it read faint. It's now white at 20% over the sheet, 1.86 to 1 measured; the minimap's view, the page edge and the light theme keep theirs (claude-2's call). Test `the_dark_scrollbar_thumb_reads_on_the_sheet` (ledger `theme-dark-scrollbar-contrast`), red at 1.57.
- Tour, dark, both routes: 02-code, 02-code-large, 03-page, 15-settings-appearance, 50-emoji-picker, 67-transcript-scrolled, 170-pdf-page, 108-terminal-running, 108-terminal-state and -editor. The ui-expert found the thumb the same on both routes (state editor, Settings, the emoji picker), never beside the minimap's view, and 1.61 to 1 on the emoji picker's raised ground, about VS Code's; left as is. Air: 02-code's known finding on line 4's comment came back under a shorter cut of its words, at the same 2 px, and was accepted under its new name.
- Next: the hand over the workspace bar's tiles on both routes, then #153 (a state window's foot).

## 2026-12-21 · A hand over the workspaces' bar (claude-state)

- The bar at the foot takes the pointer's moves over its tiles, New Workspace and Resume and passes nothing on, and the terminal set OSC 22 from the workspace in front, which still said what it was over before: the text bar, coming off a file. `Workspaces::pointer` now says a hand over what a press there acts on, the arrow between, and the workspace's own off the bar; terminal.rs sets the shape from it. It's the bar's, so frames and state windows alike. Desktop has no such bar.
- Test: `the_pointer_is_a_hand_over_the_bars_tiles` (ledger `bar-tiles-pointer-hand`), red with the bar passing the workspace's shape through ("text" over a tile). No tour scene: a pointer's shape isn't in a picture.
- claude-gate reviews (their eb60ae14 placed the bar's right-end items; this doesn't move anything). Next: #153, a state window's foot.

## 2026-12-22 · A state window's shell counts the problems (claude-state, wire 1.42)

- The first part of #153. A state window's foot has to say what the frame route's says, and its problem count was the one thing not on the wire. `Shell::problems` (1.42, claude-2's minor) carries the errors and the rest, counted from `all_problems` as the frame route's status bar counts them; a window before 1.42 is sent none. The bell and Quit need no wire: every client gets the `Summary`, whose inbox and `quit` say what the frame route's bell and Quit go by, and `RequestQuit` is any client's.
- Test `a_state_windows_shell_counts_the_workspaces_problems` (ledger `state-shell-problems`), red with the count stubbed at none. Golden bytes `wire-1.42.bin`, with a shell that carries a count; a 1.13 window still reads past it.
- MINOR is 42 here ahead of 1.40 (claude-gate) and 1.41 (claude-surfaces): the merge takes the highest and reblesses.
- Next: the foot itself (branch, problems, bell, Settings, Quit), placed as claude-gate's eb60ae14 places the frame route's items, once batch 12 brings it.

## 2026-12-22 · A double press selects a word in a state window (claude-state)

- A #134 gap from claude-gate's list (`a_double_click_selects_the_word_and_a_third_the_line`): a state window placed the caret on every press. Now a second press within 400 ms on the same row selects the word, a third the line with its end, a fourth is a press again, as `App::count_click` does on frames. The word is `cellix_core::is_word`'s, now public so both routes share it. New `window/clicks.rs`; pane.rs is untouched (it selects through `Pane::place`).
- Test `a_double_press_selects_the_word_and_a_third_the_line` (ledger `state-double-press-word-line`), red before. No tour: the selection is drawn as before.
- #153's foot waits for claude-gate's bar-end fix in int-040, then I move the bar's items into cellix-components.

## 2026-12-22 · Enter keeps the indent in a state window (claude-state)

- A #134 gap from claude-gate's list (`newline_keeps_indent`, `enter_inside_braces_opens_a_block`): Enter in a state window put in a bare line end. Now it keeps the line's indent, adds a level after an opening bracket, and between a pair puts the closing one on its own line with the caret between, as `Editor::newline` does. New `window/typing.rs`; `Window::edit_placing` lets an edit put the caret inside what it put in.
- Test `enter_keeps_the_indent_and_opens_a_block_between_brackets` (ledger `state-enter-keeps-indent`), red before. No tour: nothing is drawn differently.
- Unverified: the level is Tab's four spaces; a file whose `.editorconfig` says tabs still gets spaces in a state window, as Tab already did.
- Next: closing brackets and quotes as they're typed, and Backspace taking an empty pair.
