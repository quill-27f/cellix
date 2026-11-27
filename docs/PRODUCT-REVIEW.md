# Cellix product review and roadmap

27 November 2026 · Homebrew 0.17.0, committed changes through `6cd1b21`, and a moving To-do detail implementation.

**Make reviewing an agent’s document the shortest complete workflow in Cellix.** An author should be able to open the changed passage, understand who changed it and why, request evidence or a rewrite, inspect the response, keep or undo it, and return tomorrow to the exact decision that remains. Cellix already has most of the components. The next releases should make the connections dependable and easy to learn.

## What the product already does

| Job | Current capability | Where the experience needs work |
|---|---|---|
| Start and supervise work | Real agent CLIs in panes, persistent sessions, workspace status, Inbox, worktrees, checkpoints and resume. Integrations have different capabilities. | A waiting agent should lead directly to the question, plan or change that needs a decision. Measure this with multiple workspaces and agents active. |
| Read and write | Editable Markdown and LaTeX pages, source, outline, equations, diagrams, references, paper builds, PDF preview and source navigation. The sampled paper shows legible equations, headings and a table in a real terminal rendering. | Prove authoring fidelity through edit, save, reopen and export. Make a reference or figure navigable without losing the reading position. |
| Review | Quote-anchored comments, replies, reviewer suggestions, tracked edits, hunk and line review, turn checkpoints and Markdown review reports. The sampled Comments pane distinguishes the human review from the agent’s suggestions. | A single comment in that pane competes with Validate, Polish, Copy, Ask Agent, Reply, Resolve, Edit and Delete. Give the action that settles the current state prominence. Preserve access to the others. |
| Coordinate work | Agent Task reconstructs plans, turns, tests and changes. To-dos hold outstanding work in the workspace, with children, owners, a CLI and Claude list mirroring. Project tasks also run shell commands. | Distinguish these three jobs in labels. Give a to-do an optional link to the selected passage, comment or turn and a way back. Keep ordinary checklists lightweight. |
| Everyday development | Project search, language tooling, source control, conflict handling, terminals, CSV and notebooks give users reasons to stay in the editor. | Keep baseline regression coverage. Prioritize features that reduce the time to read, decide and resume. Windows remains a preview with paused CI. |

The feature ledger reported 1,130 of 1,130 marked passing at audit start and 1,131 after the To-do detail entry was added. That is a coverage inventory. The current gate can report ignored environment-dependent tests, and the working tree changed during the audit. See [design](DESIGN.md), [runner](../harness/x), [CI](../.github/workflows/ci.yml), and [documented workflows](../README.md).

## Performance

Release 0.17.0, guarded headless PTY, emulated Ghostty, 170 × 46, three-second warm-up and one ten-second sample per case. These rates are local measurements of the editor. A physical terminal compositor, network transport and live model inference add different costs.

| Workload | Main CPU | Terminal bytes/s | Frames/s | Finding |
|---|---:|---:|---:|---|
| Focused, idle | 0.1% | 322 | 2.0 | Consistent with a blinking caret. |
| Unfocused, idle | 0.1% | 0 | 0 | Terminal output stops. |
| One foreground writer at 30 updates/s | 2.8% | 165,988 | 28.6 | Low local CPU, material traffic for a single changing line. Session hosts added 0.1% CPU. |
| Four hidden writers at 60 updates/s each | — | — | — | First writer produced 205/600, then 208/600 on a separate run. The harness correctly rejected both samples. |

**The rebuilt candidate also misses throughput targets.** The first working-tree build caught an incomplete form integration. A later guarded release build succeeded. In the full two-round comparison, the candidate used 0.25% CPU idle versus 0.20% for Homebrew; both sent zero bytes when unfocused. Its foreground writer delivered 198 and 188 of 300 expected updates, below the 210 threshold both times. Homebrew passed once and reached 199 in the other round. The candidate’s first hidden writer delivered 203 and 258 of 600; Homebrew delivered 281 and 255. All four hidden samples failed. Shared-machine timing varies. These results establish a repeatable symptom across both binaries, and no reliable relative CPU or frame-rate conclusion for the rejected samples. [Paired measurements](../target/perf/perf-20261127-161450.json) · [Standalone release run](../target/perf/perf-20261127-160543.json)

**Investigate background progress first.** The four producers rewrite a short line in place, for roughly 6 KB/s of aggregate producer text. Determine where progress is lost with timestamps at producer write, PTY read, session-host delivery and UI drain. Compare with a bare PTY control on the same machine. Repeat with newline-heavy output. Preserve the existing per-writer admission threshold of 70%. A successful fix should repeatedly meet it with queues bounded and the foreground responsive. The measurements establish a throughput failure under the fixture; the bottleneck’s location is open. [Benchmark](../harness/live/perf.py) · [Producer](../harness/live/perf_producer.py)

**Implementation follow-up.** A bare PTY reproduced the original slowdown under the guard’s utility scheduling. The old producer discarded elapsed periods after a late wake, so a low update count did not by itself locate the fault in Cellix. With the corrected absolute-deadline producer and the same guard, the Homebrew build delivered 601–604 updates per hidden writer in a ten-second sample, versus 596–600 on the bare PTYs. Session logs accounted for the writes. Scheduling lateness remained visible. Keep producer lateness, actual PTY throughput and foreground edit latency as separate release measures. [Raw run](../target/perf/perf-20261127-164459.json)

**To-do scale shows up before very large projects.** Three-run process wall-clock medians for the release in disposable repositories follow. Each fixture had one unique top-level add per item and one verified warm-up. Output was captured through a pipe.

| Flat items | Text list | JSON list |
|---:|---:|---:|
| 100 | 22.72 ms | 24.50 ms |
| 1,000 | 26.86 ms | 25.52 ms |
| 5,000 | 121.79 ms | 66.47 ms |

These timings include startup and output. The sidebar deserves its own input-latency test. On log changes it rereads and replays the file. Rendering and hit-testing derive rows over the full list, including repeated child scans per parent. Measure both many active items and a small current list backed by a long event history. Index by ID and parent, apply appended events incrementally, and cache visible rows if the profiles confirm those costs. Preserve replay after truncation, replacement and partial final records. [Store](../crates/cellix-review/src/todos.rs) · [Sidebar](../crates/cellix/src/todos.rs)

**Transcript speed currently trades away coverage.** The latest committed changes cap reads at the last 16 MB, disable live following over 8 MB, and use text for generated pages over 2 MB. The project recorded a 27 MB debug fixture improving from 4.6 seconds to 4 ms on the first Find keystroke, while opening still took 0.8 seconds. Those are earlier project measurements. Give Find an explicit, cancellable full-history path that can return early matches and navigate to the right turn. Include a match before the tail boundary and another as the file grows. [Recorded reproduction](PROGRESS.md) · [Transcript reader](../crates/cellix/src/transcript.rs)

## Usability and visual defects

| Evidence | Recommended change | Regression check |
|---|---|---|
| In the supplied tab crop the badge covers approximately x30–47, y42–58. The C covers x33–41, y44–54. Ink midpoint is 1.5 px left and 1 px high. The same bias appears in the To-do owner badges. Nearby “1” and “23” toolbar counts and the Rust file icon were within 1 px of center in the release tour. | Have the generic program monogram place the letter’s visible ink in the same raster-space rectangle used for its square. Preserve ordinary text baselines and check the optical result with asymmetric initials. | Render C/I/J/W at three cell sizes, standard and taller rows, on light and dark backgrounds. For centered initials, opposing padding differs by at most one device pixel. Inspect actual pixel crops and verify cell fallback. |
| The 72-column Agent Task scene clips both the task name and plan metadata while the lower half of the pane is empty. Step 4 of 4 still presents two similar arrows. | Wrap the task title and status before truncating them. Make step bounds clear. Keep Review Turn in sight. | At 72 and 80 columns, a reviewer can identify the task, approval state and last step without resizing. |
| All six long titles in the 30-column To-dos snapshot truncate; one still truncates at 44 columns. A generic owner initial cannot distinguish agents with the same initial. | Make full title, owner and stable ID readable on keyboard focus or through detail. Use the resizable sidebar as an additional convenience. | Mouse and keyboard both reach full details at minimum sidebar width. Returning preserves focused row and scroll position. |
| The welcome screen offers ten similarly weighted actions. “Run Task…” launches a project command, while “Agent Task” and To-dos mean different things elsewhere. The existing guide refers to an icon by ordinal position. | Give the welcome screen a worked review of a sample document. Rename “Run Task…” to “Run Project Command…” with search aliases. Refer to controls by action names in the guide. | A first-time user can review one change and find its history without a manual or agent credentials. |
| In the new To-do dialog the formatting chips cut into the bottom rule of the description field. Short marks for code and quotation are especially hard to identify at a glance. This is visible in both the early working build and the later seeded dialog capture. | Reserve a distinct toolbar row below the field, with a continuous field boundary and legible glyphs. Verify hover labels and keyboard focus on each command. | Inspect the description with and without focus on both row heights. Check that the toolbar never paints over the field border and each control answers at its painted center. |
| The project recently fixed Add Agent’s raised button missing presses in the middle, a wrapped path failing Ctrl-click, and surplus space in graph lanes. | Test painted positions against hit areas. Include dialog buttons, tabs, row-end actions, wrapped links, splitter edges and graph labels. | Sample center and edges of controls at fractional mouse coordinates on pixels and integer cells on fallback. Test raised rows, 23/30/44-column sidebars and narrow drawer. |

Visual evidence includes six fresh release tour scenes and the November 27 sidebar and form snapshots. The tour runner stamps its checkout revision in the manifest even when handed the Homebrew binary. The six audit captures are from 0.17.0. [Release review](../target/audit-tour-release/50-review.png) · [Release paper](../target/audit-tour-release/52-paper.png) · [Narrow task](../target/audit-tour-release/154-task-narrow.png) · [30-column To-dos](../target/todos-left.png) · [44-column To-dos](../target/todos-wide.png) · [Badge composition](../crates/cellix/src/dock.rs) · [Raster placement](../crates/cellix-render/src/raster.rs)

## Tasks and To-dos under concurrent use

**Exercised through the terminal.** On 0.17.0 the headless editor inserted text in a rendered Markdown heading, saved it as `# Audited Methods` with the rest of the document intact, and reopened the file. On the rebuilt candidate, a click on “Review claims” opened the detail form, Tab moved to the description, and Ctrl+Enter saved `**Check sources**`. A separate CLI invocation read back the same Markdown from the workspace. The later tour shows the updated wider title field and seeded multiline description. [Observed form](../target/audit-wip-todo.png) · [Latest form](../target/tour/164-todo-dialog.png)

The released list, hooks and CLI are a good basis. Keep the distinction between a reviewer checking an obligation and an agent recording what it ran. The Markdown detail form, CLI descriptions, short IDs and row menu were under development during this review.

| Priority | Finding and evidence | Acceptance test |
|---|---|---|
| P0 | The new menu stores a row index. Removing an earlier item while the menu is open can change the target of Open or Remove. Observed in code. | Open the second item’s menu, remove the first via CLI, poll, then act. Only the originally selected ID can be opened or removed. If it disappeared, say so. |
| P0 | Save compares the open draft with the latest list. An agent rename while the user edits only the description can be overwritten. Creating an item and describing it uses two appends. A failure on the second lets retry create another item. Observed in code. | Save only fields changed since the form opened, detect same-field conflicts, and make creation with description a single recoverable mutation. Test concurrent rename, deletion, missing parent, restart and failed second write. |
| P1 | In released CLI smoke testing, completing both children produced a checked “2/2” parent in text and state “todo” in JSON. The checkbox handler branches on stored state while the row displays derived state. | Finish the children individually, reopen the done group, press its checked parent once and assert both children reopen. Expose effective state to machine consumers with compatibility for existing callers. |
| P1 | An in-progress local binary successfully persisted a Markdown description. Its list printed a short ID with a leading hash, then rejected the quoted displayed ID when passed back. Four-character prefixes can also collide. | Make the displayed identifier usable as printed, distinguish ambiguity from absence, copy a full ID, and exercise colliding prefixes via CLI and menu. |
| P1 | Removing a parent cascades to its children. A row action can remove substantial work with one press. | Offer Undo for the group and restore IDs, descriptions and parentage. Keep the group distinct from any new items a concurrent agent added. |

[Row actions](../crates/cellix/src/app.rs) · [Detail save](../crates/cellix/src/app/todos_form.rs) · [Store and ID lookup](../crates/cellix-review/src/todos.rs) · [Existing outside-in tests](../crates/cellix/src/app/todos_tests.rs)

### A document-review workflow to build toward

An agent revises a methods section and claims the sample size doubled. The author opens the completion notification, sees the old and new sentence together and follows the cited table. They select the unsupported number, leave a comment and create a to-do from that selection. The agent proposes a correction. The author accepts the corrected sentence, keeps the table unchanged and resolves the comment. On reopening the project, the Task timeline explains which turn made the edit, and the To-do shows the passage and how the obligation was settled. Use this as the end-to-end test. A renamed file, two identical sentences and an agent editing another file during review are worthwhile variants.

Keep the existing local comment machinery for quotes that moved or disappeared. Extend its tests to ambiguous duplicates, file moves and jumping back after checking a reference. The local model already records a changed anchor and an absent quote. Remote posting has a different contract and needs its own verification. [Local anchor handling](../crates/cellix-review/src/threads.rs) · [Remote posting](../crates/cellix/src/app/remote.rs)

## Competitor lessons

Comparison uses official product documentation. Runtime measurements above apply only to Cellix.

| Reference | Relevant comparison | Cellix decision |
|---|---|---|
| Herdr | Real agent terminals, workspace state rollups, direct jump to an agent that needs attention and explicit restoration behavior. | Benchmark the time to locate a blocked agent, identify its question, and return to the exact passage under review. Build on Cellix’s existing Inbox and persistent panes. [Herdr agent guide](https://herdr.dev/tui/docs/agents/) |
| Zed | Review Changes exposes affected files and opens a multi-buffer view. Hunk controls also work inline. | From an agent’s completion state, offer one action to inspect the changed passage or file in context. Include turn, test evidence and undo scope in that view. [Zed agent panel](https://zed.dev/docs/ai/agent-panel) |
| Helix | Its interactive tutor teaches selection and action by doing actual editing. | Extend the editable Getting Started page with a local exercise whose completion is visible in the document. [Helix usage](https://docs.helix-editor.com/usage.html) |
| Quarto | Technical authors can work with citations, cross-references and equations in the visual editor. | Make a real paper a release fixture. Follow a claim to its citation, edit it and compare output across preview, HTML and PDF. This tests a deliverable an author cares about. [Quarto technical writing](https://quarto.org/docs/visual-editor/technical.html) |

## Delivery plan

One feature per commit. The order below expresses dependencies. Estimates assume a small team and should be reset after the first profiling and usability sessions.

| Sequence | Deliverable | Exit criterion |
|---|---|---|
| 1 · Reliability, first week | Stabilize To-do identity and Save, checkbox semantics and copied IDs. Instrument hidden PTY progress. Make current checkout, release binary and fixture versions explicit in every perf or tour report. | Passing regression for each race above, old logs reopen, guarded verify passes, and repeated four-writer tests show all writers’ throughput and bounded backlog. |
| 2 · Interaction quality, weeks 2–3 | Fix the monogram, narrow task headers and owner details. Simplify comment actions by state. Record input-to-visible-frame latency, startup-to-editable, peak RSS and wire bytes with foreground input during background updates. | Proposed local p95 ≤50 ms for keystroke, selection, scroll response and row activation on agreed hardware. Test cells and pixels with 1k/5k to-dos, a long paper and four active tabs. Record p99 and worst pauses. Test reconnect and input at an emulated 100 ms RTT separately. |
| 3 · First review and return, weeks 3–4 | Ship a credential-free sample review and connect Inbox, a changed passage, its comment, optional follow-up to-do and agent turn. Restore the exact passage and pending decision after restart. | In a five-person test including terminal authors and agent users, at least four finish unassisted within three minutes. Each can explain what changed, what they accepted and what remains. Repeat with keyboard only and with a mouse. |
| 4 · Professional authoring, weeks 5–6 | Make a representative Markdown report and multi-file LaTeX paper fixtures for navigation, editing, references and export. Test duplicate and deleted passages when comments move. Extend full-transcript Find for earlier evidence. | Save/reopen preserves unrelated source. References, equations and footnotes survive export. Returning from a reference restores reading position. A comment either follows the intended passage or explicitly requires reattachment. |
| 5 · External review, following release | Harden one real remote provider. The current post request supplies link, quote and comment, and accepts a comment ID. A duplicated quote or concurrent remote edit needs a stable location and a way to verify the result. | Post on the second occurrence of identical text, then move it remotely. Reconcile at the expected place or show a recoverable conflict. Retry after a lost reply without duplicate posting. Test with a dedicated provider document. [Posting contract](../crates/cellix/src/remote.rs) |
| Later · Choose from user evidence | For scholarly authors, extend Markdown bibliography and citation parity across outputs. For teams whose coauthors work in Word, trial one-way DOCX export retaining comments and tracked changes. | Choose using actual handoff failures in the pilot. Test the exported document in the recipient’s application. Cost full round-trip editing separately. |

**Release scorecard.** Record first-review success and time, time to resume an unresolved decision, wrong-target edits, lost or duplicated work, input p95/p99 under load, hidden writer progress, and verified terminal/provider combinations. Retain the feature ledger alongside these measures. Defer a broader project-management board, another agent adapter and general IDE feature expansion until the review workflow meets its gates.

**Evidence limits.** This was a product and engineering audit with selected headless journeys, source inspection, released CLI exercises and synthetic benchmarks. Real SSH over a slow link, screen-reader use, physical input across terminal/font combinations, live provider posting and moderated first-use sessions remain to be validated. The proposed latency and usability thresholds are proposed release gates.
