# Acceptance checks people run

Automated tests prove the behaviour; these checks prove it in the applications people use.
They are separate evidence and are recorded separately: a passing check here says nothing
about a live provider, a real terminal or an SSH host, and the reverse.

## The synthetic Word revision sample

`docs/acceptance/word-revisions.docx` is written by Cellix's own exporter from a short
methods report. It is a real OOXML package whose edits are Word's own tracked changes:
insertions are `<w:ins>` and deletions `<w:del>` with `<w:delText>`, authored "Cellix".
The report's intended result is:

> Methods review
>
> The study sampled 36 plots after the recount. Each plot's basal area was measured twice
> and averaged, with the difference recorded in the field sheet.
>
> What changed
> - Plot count: 36
> - Measurement: basal area, by species
> - Recount date: 14 March 2026
>
> The remaining decision is whether the two re-measured plots stay in the main analysis.

Regenerate it with:

```sh
harness/guard.sh -- cargo run -q -p cellix-doc --example word_sample -- docs/acceptance/word-revisions.docx
```

**Check in Microsoft Word (or another app that edits OOXML revisions), on a real
installation, not a viewer:**

1. Open `docs/acceptance/word-revisions.docx`.
2. Turn Track Changes' display on. There must be four insertions and three deletions, all
   attributed to "Cellix", and no unmarked change to the paragraph's meaning.
3. Accept one insertion and reject one deletion. The text must read as the accepted view
   above, with the rejected deletion coming back.
4. Save, close and reopen; the remaining revisions must still be there.
5. Record the application, its version, the operating system and the outcome in the table
   below. A failure must name the revision and the step.

The current tree has only been checked away from Word: the package's parts and revision
elements, and `textutil -convert txt`, which reads the accepted view. Word itself is not
installed on the build machine, so this check is open.

## The five-person review exercise

This is the plan's section 4 exercise, "Try a document review". Five first-time users run
it unaided; at least four of five must finish in three minutes and name the accepted
change, the evidence they checked and the remaining decision.

**Setup.** Open Cellix's exercise from the palette's `Try a document review`, which makes
a fresh methods section with a comment on the changed sample size, a prepared agent reply,
and the cited table. Give each person the window at 150x44 (or their usual size) and no
instructions beyond "review this change and decide whether to accept it".

**What each person does:**

1. From the Inbox, open the changed sentence.
2. Follow its cited table, then return to the sentence.
3. Ask for a correction, and read the agent's proposed wording beside the passage.
4. Accept or reject it, and leave one comment unresolved.
5. Quit, reopen the project and resume at the unresolved comment.

**Success criteria, recorded per person:**

- Completes all five steps in under three minutes without help (pass/fail, with the time).
- Names the accepted change and the evidence they checked (for example, the table's count).
- Names the remaining decision (the unresolved comment) and can find it after reopening.
- Uses the mouse or the keyboard as their habit; both count, and the input is recorded.

Run two roles: an author accepting a correction, and an independent reviewer returning
feedback. Record mouse-first and keyboard-first people separately; at least one of each
must pass if five are run.

## Recording

| Person | Role | Input | Time | Finished unaided | Change named | Evidence named | Decision named | Notes |
|---|---|---|---|---|---|---|---|---|
| 1 | author | mouse | | | | | | |
| 2 | author | keyboard | | | | | | |
| 3 | reviewer | mouse | | | | | | |
| 4 | reviewer | keyboard | | | | | | |
| 5 | either | either | | | | | | |

Word check, separately:

| Application | Version | OS | Revisions shown | Accept/reject | Survives save | Notes |
|---|---|---|---|---|---|---|
| Microsoft Word | | | | | | |

## Performance rounds

The plan's target is a 50 ms p95 input-to-frame, measured on an agreed reference machine.
No reference machine has been designated; this machine is shared with other work. Rounds
are recorded with the load they ran under, quiet and loaded separately, and none is
promoted to a pass until the reference machine runs them.

| Round | Load (1-minute average, frames/s) | paper typing p95 | selection p95 | scroll p95 | 5,000-item open | history open | Result |
|---|---|---|---|---|---|---|---|
| quiet | | | | | | | |
| loaded | | | | | | | |
| loaded, 29 Nov round 1 | load ~1.4; 33.6 frames/s | 24.96 | 45.80 | 51.31 | 52.61 | 54.77 | p95 over target on scroll and open; p99/worst within 2–6 ms of p95 |
| loaded, 29 Nov round 2 | load ~1.4; 33.0 frames/s | 30.85 | 47.53 | 41.58 | 56.77 | 60.65 | p95 over target on open; typing under |
| loaded, 29 Nov round 3 | load ~1.4; 33.4 frames/s | 31.48 | 51.21 | 51.78 | 58.64 | 53.86 | selection and scroll p95 just over; worst 52.54 |

The rounds recorded on this machine on 27 November 2026, with the plan's fixtures, are in
`docs/PROGRESS.md` ("The harness measures what a person waits for"): p95 26–38 ms typing,
43–59 ms selection and 45–63 ms scroll, 41–70 ms for the 5,000-item list and 45–63 ms for
the history, in rounds at load 1.4–3.5; the 50 ms target was met in the quieter rounds
and missed in the busier ones. They stand as a measured qualification, not a pass.

## The release candidate's open items and who can close them

This maps every open item to the evidence on `implementation/document-release` and to the owner or access it needs. It is not a claim that any external check has passed.

| Item | Evidence on the branch | What or who can close it |
|---|---|---|
| Full-history Find | `a_big_chats_page_is_its_last_turns_as_text` (17 MB chat), `a_search_in_a_giant_line_is_bounded_and_finds_the_middle`, `a_found_page_in_a_giant_line_opens_on_its_words`; commits `68d68037` and `13c89c59` | closed by these tests; no live provider involved |
| PDF selection and regions by keyboard | `a_passage_selected_by_keyboard_is_commented_on_and_returns`, `the_cell_tier_selects_a_passage_by_keyboard`, `a_region_is_marked_by_keyboard_on_a_scan_and_its_comment_returns`, `the_cell_tier_marks_a_region_by_keyboard`; `de8ab3ad` | closed by these tests |
| Ask preview and region pictures | `ask_previews_exactly_what_it_will_send_before_anything_is_sent`, `a_regions_picture_is_previewed_and_sent_with_its_page_evidence`, `a_scans_region_goes_to_an_agent_that_reads_pictures`, `a_region_sent_to_a_words_only_agent_takes_the_text_path`; `de8ab3ad` | closed internally; a live agent's picture reading is not exercised |
| A live shared document | the deterministic shared-doc fixture and its copy, version, lost-answer and other-author tests | a real doc tool behind the person's MCP server, run by the person |
| Word revisions | `docs/acceptance/word-revisions.docx`; `textutil` reads its accepted view; the exporter's tests | Microsoft Word on a real installation: open, show revisions, accept one, reject one, save, reopen, record |
| Five first-time sessions | the exercise and recording table above | five first-time authors and reviewers, at least four of five within three minutes |
| kitty and SSH transfers | the simulated kitty on a PTY (`crates/cellix/tests/transfer.rs`), and the new space/size/change tests of `4e8db9b3` | a live kitty terminal and an authorized SSH host; Ghostty, tmux and Zellij are known unavailable by the `TERM` gate |
| Native file-object paste | none | a transport verified to supply transferable OS file bytes; not pursued until one exists |
| Performance and RTT | the rounds in "Performance rounds" below | an agreed reference machine for the 50 ms p95, and an authorized SSH host for the round-trip time |
| Embedded browser's PDF toolbar | Cellix's SGR-Pixels tests (`a_pixel_mouse_ask_is_known_whole_and_answered`, `a_pixel_mouse_is_reported_in_pixels_and_a_cell_mouse_in_cells`) | a working terminal-browser install (the installed 0.16.3 is missing `pixel.node`) and a live terminal for the toolbar clicks |
| Publication | v0.18.0 is public; `implementation/document-release` is local | the person, after reconciling every result above |

## File transfer: what can carry files

| Transport | Standing | Evidence |
|---|---|---|
| kitty (`TERM=xterm-kitty`) | supported; the protocol's both directions are proven with a simulated kitty on a PTY | `crates/cellix/tests/transfer.rs`; no live kitty |
| Ghostty | not taken: its `TERM` doesn't offer OSC 5113, and it is untested live | the `TERM` gate; no live run |
| tmux, Zellij | known unavailable: the protocol isn't passed through whole; the refusal says so | `support()`'s `Multiplexer` arm; no live run |
| SSH | the explicit protocol can cross a tty; no authorized host has been used | none live |
| Native file objects, paste | unsupported: no verified transport supplies transferable bytes | none; not pursued |

A receive checks the terminal's listed size before asking for data and the destination's free space with `statvfs`, refuses more bytes than listed as they arrive, and leaves no temporary or target on a failure or cancel. A send stops if its file grows or ends at a size other than the one declared. Tests: `a_receive_checks_its_size_and_leaves_nothing_on_a_failure`, `a_file_that_changes_while_it_is_sent_is_stopped`, `only_a_kitty_takes_files_and_a_full_folder_is_said`.

## What these checks do not cover

- A live document provider (a real shared document; duplicate quotes, version changes and
  retry after a lost response are proven against a deterministic fixture).
- A live kitty terminal and an authorized SSH host (the OSC 5113 transfers are proven on
  a simulated kitty on a PTY; no SSH host is used or assumed).
- Ghostty, tmux and Zellij file transfer (unavailable by the `TERM` gate and untested).
- TeX Live (CI's tex job runs the ignored build and export tests; Tectonic was exercised
  locally on the multi-file citation fixture).
