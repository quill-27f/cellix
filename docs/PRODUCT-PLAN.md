# Cellix product plan

Approved sequencing · 27 November 2026

**Proposed goal.** Authors can revise drafts with agents. Reviewers can evaluate someone else’s document, request evidence and return anchored feedback. Both can resume at the exact passage needing a decision. Both roles carry equal weight.

**Delivery order.** One implementation session owns the whole plan: the Claude Code (DeepSeek) session that built the To-do work, now the sole implementer for sections 1–5 after the parallel implementers stopped. The performance instrumentation, program badges, Agent Task header, project-command naming and their tests and scenes they left are integrated on `implementation/document-release`, reviewed and gated here. Sections 1–3 are finished and verified first — with their screenshots read, in both themes where the surfaces reach, and the measured evidence for section 2 taken on this machine — then section 4, then section 5, each in subtasks with a verified commit apiece. The local PDF reading and durable document notes of section 6, approved on 28 November 2026, come next as one vertical slice before section 5's outstanding items. A partial release is not published: the entire scope ships together. The measurements, screenshots and competitor comparisons are in the [product review](PRODUCT-REVIEW.md).

## 1. Make shared Tasks and To-dos dependable

- Bind Open, Remove and Copy ID to the selected to-do’s stable ID. A menu can stay open while another agent changes the list.
- Save only fields the author edited. Keep a concurrent agent rename when the author changes the description. Surface same-field conflicts and make a failed save safe to retry.
- Make the parent checkbox, CLI and sidebar agree after the children are completed individually. Accept the displayed ID when pasted into a command, and copy an unambiguous ID.

**Acceptance.** Open B’s menu, have an agent remove A above it, then remove B. C must survive. In a second test, edit B’s Markdown description while an agent renames B. Reopen the workspace and verify both edits. Repeat a failed create and verify that exactly one item exists.

## 2. Keep the foreground responsive while agents work

The first hidden writer delivered 203 and 258 of 600 expected updates in two working-tree runs. Both missed the existing 70% threshold. Measure producer writes, PTY reads, session-host delivery and UI consumption against a bare PTY control before choosing a fix.

Add input-to-visible-response measurements for typing in a paper, selecting a passage, opening a to-do and scrolling while four agents print. Include a 5,000-item list and a small list backed by a long event history.

**Acceptance.** Every writer clears the existing threshold on repeated runs, queued output stays bounded, and local p95 input-to-visible-response is at most 50 ms on the agreed reference machine. Record p99 and worst stalls. Report SSH results separately with the measured round-trip time.

## 3. Fix the small visual defects people encounter every day

- Center the visible letter inside the program badge. In the reported screenshot the C has about 3 px of left padding and 6 px of right padding. Test C, I, J and W at several cell sizes and row heights.
- Give the To-do formatting toolbar its own space below the description border. Expose the full title and owner from a narrow sidebar using either mouse or keyboard.
- Wrap the narrow Agent Task header so the task name and approval state remain readable. Rename **Run Task…** to **Run Project Command…** and retain the old search term in the palette.

**Acceptance.** Review actual screenshots at narrow and normal widths, in light and dark themes. Centered badge initials have opposing padding within one device pixel. Click the center and edges of raised controls. Repeat the workflow using keyboard input on the cell tier.

## 4. Connect the document review from start to finish

Use a sample methods section in which an agent changes the reported sample size. From the Inbox, open the changed sentence, follow its cited table, return to the sentence and ask for a correction. Let the author turn that comment into a linked to-do. When the agent replies, show the proposed wording beside the passage and record the author’s decision in the turn history.

Offer this as a local **Try a document review** exercise with a prepared agent response. Keep one unresolved comment so the reviewer can quit, reopen the project and resume at its passage.

**Acceptance.** At least four of five first-time users complete the exercise without assistance in three minutes. Each can identify the accepted change, the evidence they checked and the remaining decision. Test an author accepting a correction and an independent reviewer returning feedback. Record outcomes separately for each role and include both mouse-first and keyboard-first users.

## 5. Prove professional writing and handoff

Use one Markdown report and one multi-file LaTeX paper to exercise reading, editing, references, tracked changes and export. Compare the intended edit against the saved source. Follow a citation and return to the same paragraph. Search an older agent transcript for evidence before the current 16 MB tail.

Deliver all three handoffs together: a paper with citations, a shared document with anchored comments and an editable Word file with tracked changes. Open each result in its recipient application and verify the citation, anchor or tracked change. Exercise the shared-document path with one real provider. Select the second of two identical sentences, post a comment, then move the passage in the remote document. Verify where the comment landed and recover cleanly if the passage is ambiguous.

**Acceptance.** Unrelated source survives save and reopen. Equations, footnotes and references survive the supported exports. Full-history Find locates an early match and can be cancelled. Retrying a remote post after a lost response leaves exactly one comment on the intended passage or an explicit conflict for the reviewer.

## 6. Read and review PDFs locally, with notes that outlast the session

Approved 28 November 2026. A PDF opened on its own, with no TeX sources, is read and reviewed
locally: the document is never modified, uploaded or sent anywhere, and reading, notes and
comments work offline with no document provider. The person's chosen agent is used only when
they press Ask, and what it receives is shown to them. Everything works on the cell tier and by
keyboard, not only by mouse.

- **Whole-document notes.** One editable Notes entry per document, for PDF, Markdown and TeX
  alike, opened from the reading surface by a mouse press or a key. It is kept outside the
  original document, saved locally so it survives a restart, saved reliably with recovery of the
  last good copy, and a save that fails says so clearly.
- **Anchors in a PDF.** A passage is selected from a text-layer PDF's words; a figure, table,
  region or a place on a scanned page is marked as a rectangle. An annotation persists its page,
  zoom-independent bounds, the quoted words where there are any, and which document it belongs
  to (two PDFs with the same basename are told apart). A list opens each annotation at its exact
  place. Notes made on a PDF survive the document changing, with anchors it can no longer place
  flagged as uncertain rather than dropped.
- **Ask, distinct from Comment.** Ask asks about the selected passage or figure, or the page in
  front; the answer cites clickable page evidence and uses only material available locally. A
  question and its answer can be kept as a local note. On a scanned page whose text the agent
  cannot read, the answer says what input is missing, and a region note is preserved either way.
- **Document tabs (the user's decision, 28 November 2026; built the same day).** A PDF opened as
  a file opens and focuses a normal main-editor document tab, read-only, as Markdown and TeX do;
  reopening it focuses that tab. Each tab has its own reader, page, zoom, scroll and annotations;
  two papers keep independent places and come back after switching, and a workspace restore brings
  their tabs back with the one in front in front. The side pane's PDF is only a build's or an
  explicit Preview's, with SyncTeX. Ask, Document Notes and Comments/Inbox jumps name the PDF of
  the tab in front, or the last PDF looked at when the document's Notes or another tab is in front,
  never another preview. Comments stay beside the main PDF. The cell tier reads a PDF tab as words,
  its arrows turning pages. Evidence: `a_pdf_opens_as_a_document_tab_and_comments_stand_beside_it`,
  `two_pdf_tabs_keep_their_places_and_redraw_for_a_look`, `pdf_tabs_come_back_in_the_next_run`,
  `two_pdfs_with_one_basename_keep_their_own_places`,
  `the_cell_tier_reads_a_pdf_and_steps_through_its_commented_places`, and the tour's 170–174
  scenes (main PDF beside Comments, two PDFs switched and returned, TeX source beside its build
  preview). A live kitty/SSH or human check is not involved here; the human five-person exercise
  remains a separate gate.
- **Loading.** Reading, rasterising and text extraction stay off the input thread, and a long
  paper processes only the pages needed.

**Acceptance.** A small synthetic two-column paper carries the same sentence on two pages and a
labelled results table. Select the occurrence on page 3, ask what baseline its metric uses, keep
the answer, comment on a table cell and on a region; switch zoom and window size; quit and
reopen; return to each anchor and to the whole-document note. A scan-only fixture shows the
honest "no text layer" answer with the region note intact. Two same-basename PDFs keep separate
notes; a changed PDF keeps its notes and flags what it can't place; the PDF's bytes are unchanged
by any of it. Notes round-trip for Markdown and TeX too. Ask is tested with deterministic
stand-ins, with live-agent use recorded separately as unverified until exercised.

## Approved release decisions

1. **Primary users.** Authors and reviewers have equal priority. Both workflows are release requirements.
2. **Sequence.** Sections 1–3 may proceed in parallel. Complete them before implementing section 4, then implement section 5.
3. **Release scope.** Release all five sections and the three document handoffs together.

## 7. General file copy/paste across SSH, in both directions

The person copies files where they are and pastes them where the work is, without a separate scp, and the same the other way. It applies to every regular file, not only pictures or text: a PDF, a zip, a binary with NUL bytes, a script, a text file (text files are files too).

**The two directions.**

- **Local to the remote Cellix.** The person copies files in the local file manager, then pastes into the Explorer folder chosen in the remote Cellix, by mouse (the folder's own menu) or by the keyboard (the palette's Paste Files). Names and bytes are kept exactly: Unicode, spaces, no renaming.
- **Remote Cellix to local.** The person chooses a remote Explorer file and asks for it to come to them. Where the terminal can publish transferable OS file objects the file lands as an object in the local file manager; where it can only take an explicit transfer, a clearly named **Save to Local** sends it over a supported transport and says where it went. The app never claims a file object the terminal didn't make.

**What the terminals actually offer, checked independently.**

- `OSC 5522` (kitty's clipboard, and Ghostty since 1.4) is MIME-labelled clipboard data with consent and read/write packets. It has **no file or URI-list semantics**: kitty's documentation defines no file-object handling, and a `text/uri-list` a terminal might expose names paths on the machine that wrote it. A remote `file://` URI is not a local file object, and a local clipboard path is not a source the remote Cellix can read.
- `OSC 5113` (kitty's file transfer, `kitten transfer`) is the explicit transport: a program on one side sends file metadata and chunks of at most 4,096 bytes, the terminal **asks the user for consent**, and the terminal writes the files on its own machine; `receive` asks the terminal for files from its machine with the same consent. Its framing, actions, statuses and errors are defined in kitty's `file-transfer-protocol.rst`.
- Ghostty 1.4 implements OSC 5522 but no evidence of OSC 5113. tmux and Zellij passthrough for either is unverified here. No terminal is assumed to support any of this until it answers.

**The design.**

1. **Cellix's own file clipboard** (this slice, done for same-machine files): the Explorer's Copy File, Cut File and Paste Files, with exact bytes and names, a conflict question (Replace / Keep Both / Cancel), no silent overwrite, no path traversal, staging and atomic commit per file so a failure or cancel leaves no half file, and clear outcomes. This is the engine both transports feed.
2. **The transport layer**, in order: the same machine's paths (works with no terminal involvement); kitty's OSC 5113 `send` for **Save to Local** and `receive` for files the local user copied, with the terminal's consent; the native clipboard's file types where a terminal publishes bytes rather than paths. Each is offered only when it is available, and says plainly when it isn't.
3. **Bounded streaming** for the terminal transport: 4,096-byte chunks, a size and free-space check before consent, cancel at any point, and no terminal file written by Cellix itself.

**Evidence and gates.** In-app copy, cut, conflict, failure and collision tests with disposable PDF and binary fixtures (NUL bytes, hashes) prove the engine; a simulated terminal on a PTY can prove the OSC 5113 frames and bytes; a real kitty with a real SSH host (**one the person authorizes; none is assumed**) is the live gate; Ghostty, tmux and Zellij each need their own recorded outcome. Native clipboard vs explicit transfer vs unavailable, and simulated PTY vs live terminal/SSH, are reported separately, never merged into one claim.

**What is built (2026-11-28).**

- **Both directions are explicit transfers, through kitty's OSC 5113.** Save to Local is the file's Explorer menu item and the palette's; Receive Files is a folder's menu item and the palette's, and asks for an absolute path on the local machine (or one under `~`). The terminal asks its person to consent both ways. Save sends the exact UTF-8 name, size, mode and time in a `file` packet and the bytes in 4,096-byte `data` packets, then `end_data` and `finish`; a refusal (`EPERM`) or Esc sends nothing or cancels. Receive queries one path, takes the terminal's consent and listing, requests the data, writes it to a hidden temporary in the selected folder, flushes, checks the listed size and renames it into place; a name already there is asked about (Replace / Keep Both / Cancel) before the transfer. A failed, denied or cancelled receive removes the temporary, so no half destination stays.
- **Only kitty is assumed, and only when `TERM` says `xterm-kitty`.** Ghostty 1.4 has the clipboard protocol but no evidence of OSC 5113; tmux and Zellij passthrough is unverified; the commands say the terminal can't take or send files rather than fail silently. The terminal's own prompt is the consent; Cellix never writes a local path itself.
- **Native file-manager copy/paste is not supported, and is not claimed.** The clipboard protocol (OSC 5522) has no file semantics on the terminals checked, a pasted `file://` URI names the machine that wrote it, and Cellix doesn't request or read a `text/uri-list`. The two explicit transfers are the interactions that move files; ordinary text and picture paste are unchanged (the terminal's own tests still pass).
- **Proven on a simulated terminal, not yet live.** The real binary on a PTY, with a simulated kitty on the other end, reconstructs the saved file from the packets alone into a separate folder and checks its exact name and digest for a 12,000-plus-byte binary with NULs; a denial and an Esc cancel write nothing. The other way, the simulated terminal reads its own local file, lists it, streams it in chunks, and the remote folder's received file is checked by exact name and digest; a collision with Keep Both leaves the old file and writes the numbered copy, and an EIO leaves no file and no temporary. A live kitty, an authorized SSH host, Ghostty, tmux and Zellij are still gates: no host was used or assumed, and no live-terminal claim is made.

## Integration and release (authorized 2026-11-28, supersedes "no publication" only when the whole plan is done)

The user's release authorization: **when all of the approved plan is complete**, integrate it into
`main`, push to `origin/main`, and release the new version through the repository's normal release
workflow. This supersedes the earlier no-publication instruction only under that condition; until
then nothing is published. Before publishing:

1. Reconcile all seven sections, the standalone-PDF document-tab decision, and the required
   acceptance evidence; separate what was proven live or by people from what was simulated or
   stands as a measured qualification. Surface any missing external input (a reference machine, the
   five first-time users, a live provider document, Microsoft Word, TeX Live/CI, a live kitty and an
   authorized SSH host, the right GitHub account) to the user through the main-workspace handoff as
   soon as it is known.
2. Preserve unrelated edits in the main worktree. Fetch and reconcile the current `origin/main`
   without force-pushing. Choose the next version appropriate to the changes, update `CHANGELOG.md`
   and the README with the release's features, and run `harness/x bump` and `harness/x verify` on the
   exact final release tree.
3. Push `main`, monitor CI and the release workflow through completion, confirm the published
   version, tag and expected artifacts, and send the user the release URL, commit and verification
   result. No second confirmation is needed once all conditions are met.

## Release checklist, candidate 2026-11-29

No publication is made from this branch until every line below is reconciled. The previous release, v0.18.0, is public and is left exactly as it is; the main worktree's earlier edits stay in its stash. This table is the running view; `docs/ACCEPTANCE.md` maps each line to its exact evidence and its owner or required access.

| Item | Evidence on this branch | Owner or required access | State |
|---|---|---|---|
| Full-history Find before the 16 MB tail, cancellable | `68d68037`, `13c89c59`; the App test on the 17 MB chat, the giant-line unit tests | none | closed by tests; no live provider involved |
| PDF passages and figure/region rectangles by keyboard, both tiers | `de8ab3ad`; four App tests, cell tier included | none | closed by tests |
| Ask's before-send preview, the real region crop and the text-only path | `de8ab3ad`; four Ask tests, a recorded stand-in; the PDF untouched, comments and notes offline | none | closed internally; live agent not used |
| Hovered diagnostic's full message with Ask present | the problem-tip card and its test; `cf679261` | none | closed by test and picture |
| Light PDF page separation and light raised surfaces | the page-edge token and its contrast test; the light popup edge and button wash; `cf679261` | none | closed by test and picture |
| Ask card's field and button spacing/hierarchy; comment card spacing; To-do toolbar spacing | card layout changes and tests; retaken scenes; `cf679261` | none | closed; the comment card's two button rows keep 12 px between them (decided 29 Nov: above the 8 px air rule and as VS Code's comment widget wraps its actions; 24 px would need a sub-row button pitch for no gain) |
| Review Turn page's commit instruction and control | turn reviews end "That's every change here."; the working tree's names the palette's commit command; test | none | closed |
| SSH transfer: space, size, cancellation, capability | `4e8db9b3`; unit tests and the simulated-kitty PTY tests; kitty 0.51.1 installed, with the live procedure in `docs/ACCEPTANCE.md` | the person at kitty's transfer prompt (each transfer needs their consent), and an authorized SSH host | supported combinations recorded; live run is the person's |
| Native file-object paste | none: no verified transport supplies transferable bytes | a terminal and transport that verifiably supply OS file objects | unsupported, recorded |
| Input latency against section 2 | the reference pass on the designated machine (the user's Mac), 29 Nov, two rounds: typing p95 22.5/21.9 ms, selection 33.4/33.1, scroll 44.1/48.9, 5,000-item open 41.9/38.4, history open 42.4/42.9; loaded rounds recorded beside it | an authorized SSH host for RTT | local p95 closed; SSH RTT open |
| A live shared document provider | the deterministic shared-doc fixture and its tests | a real doc tool behind the person's MCP server | open |
| Word accept/reject/save/reopen | `docs/acceptance/word-revisions.docx`; passed in WordCraft 0.19.1 (an OOXML revisions editor), see `docs/ACCEPTANCE.md` | Microsoft Word itself, if required | closed in WordCraft; Word itself unchecked |
| Five first-time author and reviewer sessions | the exercise and recording table in `docs/ACCEPTANCE.md` | five people | open |
| Embedded browser PDF toolbar end to end | Cellix's pixel-mouse protocol tests; terminal-browser's missing `pixel.node` restored by a reinstall on 29 Nov | a person's clicks in a live Ghostty (typing into a terminal isn't open to an agent here) | blocker removed; live clicks are the person's |
| Targeted tour and independent ui-expert review | scenes q1-ask-*, 171–173, 164, 153, 132 retaken in three rounds, all passing at the third; `cf679261` | none | closed for these scenes |
| Publication | released as 0.19.0 on the user's word of 29 Nov ("Go ahead with open items autonomously … and release a new version"), with every line above reconciled to closed, decided, or the person's own live check | none | released |

## Adaptive project harnesses

This work starts from 0.26.0. The Runs tab and OS-locked settings updates from
the Compass work are already on main. Extend the existing readers and broker.
The design recorded under Compass in DESIGN.md and the board 6 review in
PROGRESS.md are the checked-in references for Compass fidelity.

| Owner today | Reuse | Extension needed |
|---|---|---|
| Workspace broker and held native sessions | Dispatch, messages, reconnect, role and worktree identities | Persist an intent and a fenced ownership generation before dispatch; reconcile uncertain delivery before retry |
| To-dos and Agent Task | Stable work item IDs, human plans, agent turns and test observations | Attach attempts, dependency edges and independent evidence to the same work item |
| Compass | Project map, decisions, Catch-up, research results, history series, manuscript sections, reviewable notes | Project contract and acceptance projections, linked evidence, revision and provider events; invalidate both worker and read caches |
| Settings and repository files | OS-locked settings transactions and portable project sources | Pin approved contract and resource grants outside the agent-editable proposal; use immutable revision IDs for active attempts |
| Native agent integrations | Native launches, hooks, installed runners, native sandbox and permissions | Match evidenced capabilities to roles and explain substitutions; treat absent telemetry as unknown |
| MCP | Dedicated local stdio process bound to one directory | Add scoped broker operations after broker authorization, idempotency and recovery are proven |

### Dependency order and acceptance matrix

The scenario numbers refer to the platform brief. Each row describes the evidence needed to close it. A preview or successful connection covers only the behavior it exercises.

| Sequence | Depends on | Outcome and required evidence | Scenarios |
|---|---|---|---|
| 1. Portable proposal | Existing native workspace | CLI survey, deterministic module composition, strict import and no-clobber save; standard workspace works with no file | 1–9, 41–44 in part |
| 2. Approval and adoption | 1 | Wizard and Catch-up preview preserve existing instruction files, worktrees, sessions and To-do IDs; cancel or kill and repeat each write boundary | 1–9, 31–32, 43 |
| 3. Durable execution | 2 | Headless broker owns attempts against stable To-do IDs; fenced leases and deduplicated dispatch; inject crash before send and after receipt. Independent evidence satisfies the pinned contract | 10–16, 20–22, 48, 55–56 |
| 4. Leadership and routing | 3 | Both real native lead directions plus deterministic outage simulations. Takeover preserves dirty trees and approved budget. Returned availability alone leaves leadership intact | 17–23, 40, 49 |
| 5. External participants | 2 for discovery, 3 for mutations | Isolated stdio handshake, URI denial, scoped task pull, review, handoff and audit; exercise Desktop chat and its coding environment independently | 24–30, 54 |
| 6. Compass projections | 2 for requirements, 3 for lifecycle | Show authoritative objectives, evidence and freshness after transitions. Validate against run files, manuscripts, screenshots and review records; production and publication have distinct gates | 31–39, 46, 56 |
| 7. Evolution | 3, 4, 6 | Evaluate comparable tasks by accepted outcome, tie observations to revisions and pins, inspect a diff and roll back at a safe boundary | 40–49 |
| 8. Compatibility | Each change above | App and PTY tests, narrow and cell layouts, targeted tours, independent image review, real supported client checks | 50–56 |

The first external read can ship before scheduling as it requires no execution grant.
The broker's current lifetime follows attached windows and live jobs. Recovery must also
account for a pending queue with neither. A hook reporting a completed turn supplies an
observation. Acceptance needs a verdict tied to the criterion, artifact, attempt and
reviewer. An unreadable, missing or failed run can remain visible with its recorded
measurements. It supplies no successful-execution evidence.

### Compass design follow-through

Board 6’s manuscript opens from its heading. Research keeps metric and source labels
visible while the results table scrolls. Result and manuscript section rows show where
a press opens detail or source. Its architecture figure is still open. The research
reader currently exposes recorded run metrics and manuscript figure references. A
generated diagram requires a project source that declares the model’s actual topology.
The Runs charts now complement the comparison table. Comparisons across datasets,
protocols or budgets need explicit comparability before they can support scientific
claims. Retain the original observations when a comparison is unavailable.

### Compass Brief acceptance

| Requested outcome | Evidence and remaining work |
|---|---|
| 1–2. Default Brief for new, adopted and ordinary projects | Tracked projects open on Brief. Untracked workspaces can open a read-only Brief from the sidebar or CLI, inspect local evidence and refresh. Project setup has a separate save-only path. |
| 3–7. Engineering, design, research and production emphasis | Domain fixtures exercise decisions and rationale, observed test results, unconfirmed notes, publication and scale requirements, compatible baseline comparisons and uncertainty. UI projects can report required visual gates. Approved To-dos now have operator acceptance receipts with exact criteria, file and work identities, and scoped independent review. Projection of those receipts into the Brief is the next integration. |
| 8–11. Individual and bulk actions | App and journal tests cover evidence, discussion, defer, ignore, bulk requests and direct navigation to the same shared To-do. Approval-bound worker scheduling and dependency resolution follow the broker revision and lease milestones. |
| 12–14. Durable decisions, deduplication and permissions | Stable recommendation and To-do IDs, exact evidence revalidation and bounded writes survive retries. Requests confer no authorization to run experiments, deploy or spend. |
| 15–19. Cost, sourcing, freshness and continuity | Deterministic reports require no model. An existing native lead can submit selected findings from a material evidence revision. Cached prose must match current evidence before publication. Provider substitution and automatic synthesis on leadership transfer require broker integration. |
| 20. Rendered experience | Real headless terminal scenes 235–237 cover a default engineering project, matched scientific comparisons and expanded recommendation evidence at 100 columns. Scene 240 opens and inspects a read-only workspace preview. |

### Integrated execution evidence

| Platform scenarios | Exercised behavior | Verification boundary |
|---|---|---|
| 15, 26–28, 48, 54–56 | A named external reviewer claims pinned work, reads a permitted artifact and submits a finding. Human acceptance requires every criterion and the applicable independent findings. Reopening a task, changing evidence or leaving an adverse finding unresolved invalidates current acceptance. | Real local CLI, terminal and stdio processes. Scientific results in the tests are fixtures. |
| 17–18, 21, 23 | A manual leadership handoff preserves revision, active To-do identity and availability across restart. Both provider directions are covered. | Local broker and deterministic participant records. Authenticated remote model execution requires a separate smoke test. |
| 40–41, 44–45, 49 | A portable catalog carries selected versioned modules and their gates. Project pins reference the exact approved configuration. | Real CLI import and transfer between workspaces after removing the source catalog. Pinning records model selection, with provider-side model reproducibility dependent on the provider. |
| 46–47 | Evaluation groups recorded acceptance and review findings by the revision that governed each work item. Rollback retains current requirements and existing work pins. | Historical decision counts refer to operator-approved evidence. Per-outcome costs require attributable billing records. |
