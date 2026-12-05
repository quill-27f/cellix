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

Microsoft Word isn't installed on the build machine. The check was run on 29 November 2026 in
**WordCraft 0.19.1**, an open-source word processor that edits OOXML revisions, through its
headless `wordcraft-cli` (the same engine as WordCraft.app 0.19.1, installed from Homebrew on the
user's word), on macOS 27.2.1:

| Step | How | Outcome |
|---|---|---|
| 1–2. Open; count the revisions | `wordcraft-cli inspect word-revisions.docx`; the package's `w:ins`/`w:del` authors | 4 insertions and 3 deletions, every one by "Cellix"; no unmarked change |
| 3. Accept one insertion, reject one deletion | `wordcraft-cli run` with `review.nextChange`, `review.reject` (paragraph one's deletion of "24"), `review.nextChange`, `review.accept` (its insertion of "36"), saved as a new `.docx` | paragraph one reads "sampled 2436 plots": the rejected deletion's "24" is back and the accepted "36" stands, both now plain text |
| 4. Save, close, reopen | `wordcraft-cli text` and `inspect` on the saved file | the other five revisions are still there (3 insertions, 2 deletions), still by "Cellix" |
| Accept All | `review.acceptAll`, saved and reopened | the text is exactly the intended result above |

Pass in WordCraft. Microsoft Word itself remains unchecked; the procedure above is the same there.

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
The reference machine was designated on 29 November 2026, on the user's word to close the open
items: the user's own Mac (Mac17,3, Apple M5, 32 GB, macOS 27.2.1), the machine Cellix is built
and used on. It is shared with other work, so each round says the load it ran under.
**The quiet round below is the reference pass:** every p95 is under 50 ms in both rounds, from a
release build, with four writers printing beside it (`PERF_CASES=paper,todos-many,todos-history
harness/x perf`; report `target/perf/perf-20261129-140057.json`). The SSH round-trip time is
still unmeasured: no authorized host.

| Round | Load (1-minute average, frames/s) | paper typing p95 | selection p95 | scroll p95 | 5,000-item open | history open | Result |
|---|---|---|---|---|---|---|---|
| **quiet, 29 Nov, reference pass** (round 1 / round 2) | load 4.4 falling to 2.3; 43.3 frames/s | 22.51 / 21.86 | 33.35 / 33.09 | 44.09 / 48.86 | 41.90 / 38.37 | 42.37 / 42.94 | **pass**: every p95 under 50; worst 29.1 typing, 48.8 selection, 51.8 scroll, 44.4 and 49.0 opens |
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
| Word revisions | `docs/acceptance/word-revisions.docx`; passed in WordCraft 0.19.1 on 29 Nov (the table above): counted, one accepted and one rejected, saved and reopened, Accept All exact | Microsoft Word itself, if Word is the bar rather than any OOXML editor |
| Five first-time sessions | the exercise and recording table above | five first-time authors and reviewers, at least four of five within three minutes |
| kitty and SSH transfers | the simulated kitty on a PTY (`crates/cellix/tests/transfer.rs`), and the new space/size/change tests of `4e8db9b3` | a live kitty terminal and an authorized SSH host; Ghostty, tmux and Zellij are known unavailable by the `TERM` gate |
| Native file-object paste | none | a transport verified to supply transferable OS file bytes; not pursued until one exists |
| Performance and RTT | the reference pass of 29 Nov in "Performance rounds" below: every p95 under 50 ms | an authorized SSH host for the round-trip time |
| Embedded browser's PDF toolbar | Cellix's SGR-Pixels tests (`a_pixel_mouse_ask_is_known_whole_and_answered`, `a_pixel_mouse_is_reported_in_pixels_and_a_cell_mouse_in_cells`) | a person in a live Ghostty: open a page that links a PDF in Cellix's Browser tab and click the viewer's toolbar (zoom, page). The install's missing `pixel.node` was the blocker; `brew reinstall --cask terminal-browser` restored it on 29 Nov (17 MB, 0.16.3), so the run can be made |
| Publication | 0.19.0, released on the user's word of 29 Nov after the lines above were reconciled: closed, decided, or the person's own live check | none |

## File transfer: what can carry files

| Transport | Standing | Evidence |
|---|---|---|
| kitty (`TERM=xterm-kitty`) | supported; the protocol's both directions are proven with a simulated kitty on a PTY | `crates/cellix/tests/transfer.rs`; kitty 0.51.1 installed for the person's live run (below), which needs their consent at kitty's prompt |
| Ghostty | not taken: its `TERM` doesn't offer OSC 5113, and it is untested live | the `TERM` gate; no live run |
| tmux, Zellij | known unavailable: the protocol isn't passed through whole; the refusal says so | `support()`'s `Multiplexer` arm; no live run |
| SSH | the explicit protocol can cross a tty; no authorized host has been used | none live |
| Native file objects, paste | unsupported: no verified transport supplies transferable bytes | none; not pursued |

**Live kitty, by the person.** kitty 0.51.1 is installed on the reference machine (29 Nov, on the
user's word). A live transfer isn't driven by an agent: kitty asks the person to accept every file
transfer in its own window, and accepting that for them would bypass a consent step. To run it:
open kitty, run `cellix` in a project, right-click a small file in the Explorer and pick **Save to
Local**, accept kitty's prompt, and check the file arrived (relative to the home folder) with the
same bytes (`shasum`); then right-click a folder, pick **Receive Files…**, name a file under `~/`,
accept, and check it in the folder. Record kitty's version, the outcome and, over SSH, the host's
kind here.

A receive checks the terminal's listed size before asking for data and the destination's free space with `statvfs`, refuses more bytes than listed as they arrive, and leaves no temporary or target on a failure or cancel. A send stops if its file grows or ends at a size other than the one declared. Tests: `a_receive_checks_its_size_and_leaves_nothing_on_a_failure`, `a_file_that_changes_while_it_is_sent_is_stopped`, `only_a_kitty_takes_files_and_a_full_folder_is_said`.

## On another machine

The user can't offer an SSH host or a document tool's MCP server from the build machine (29 Nov
2026): these checks are run on another machine that has them, with Cellix 0.19.0 or later
(`cellix --version`), and recorded in the table at the end of this section. Each says what passes.

**1. A live shared document** (the plan's section 5). On a machine where Claude Code has the doc
tool's MCP server:
1. In Cellix, Settings › Integrations › Remote docs › Pick Server, choose the doc tool's server.
2. Run **Review Remote Doc…** with a test document's link. Pass: it opens as a page under a cloud
   tab, others' comments under their names.
3. In the remote document, make two identical sentences. Sync. Select the **second** one in
   Cellix, write a comment, **Post to Doc**. Pass: in the doc tool, the comment is on the second
   sentence, not the first.
4. In the doc tool, move that paragraph elsewhere; Sync in Cellix. Pass: the comment's card still
   points at its sentence, or says plainly that its passage can't be placed, never on the wrong one.
5. Make a post whose answer is lost (cut the network as **Post to Doc** is pressed), then Retry.
   Pass: exactly one comment in the doc tool, or a conflict the card explains.
6. Reply to someone else's comment and press **Post Reply**. Pass: the reply reaches the doc tool
   once, as written, under that comment. (Polish and Validate run on your machine and post nothing.)

**2. Over SSH.** From a laptop with Ghostty or kitty, to a server with Cellix:
1. Measure the round trip: `for i in 1 2 3 4 5; do /usr/bin/time -p ssh HOST true; done`, and
   record the median `real`.
2. Run `cellix` in a project there; type, select and scroll in a Markdown file and in the side
   pane. Pass: it keeps up with typing at that round trip, with no stall over a second.
3. Close the laptop, reconnect, run `cellix` again. Pass: the workspace and its agents are back.

**3. kitty transfers, over SSH** (the steps in "File transfer" above, through the SSH session).
Pass: a sent file arrives with the same `shasum`; a received one lands in the folder whole; a
cancel at kitty's prompt leaves nothing behind.

**4. The embedded browser's PDF toolbar.** In a live Ghostty, open a page linking a PDF in
Cellix's Browser tab and use the viewer's zoom and page controls with the mouse. Pass: each press
lands on the control under the pointer.

**5. Microsoft Word**, if Word is the bar: the Word revision procedure above, in Word.

| Check | Machine and versions | Date | Outcome |
|---|---|---|---|
| 1. Live shared document | | | |
| 2. Over SSH (and RTT) | | | |
| 3. kitty transfers over SSH | | | |
| 4. Browser PDF toolbar | | | |
| 5. Microsoft Word | | | |

## What these checks do not cover

- A live document provider (a real shared document; duplicate quotes, version changes and
  retry after a lost response are proven against a deterministic fixture).
- A live kitty terminal and an authorized SSH host (the OSC 5113 transfers are proven on
  a simulated kitty on a PTY; no SSH host is used or assumed).
- Ghostty, tmux and Zellij file transfer (unavailable by the `TERM` gate and untested).
- TeX Live (CI's tex job runs the ignored build and export tests; Tectonic was exercised
  locally on the multi-file citation fixture).

## Local project harness and MCP checks

On December 5, 2026, the real Claude Code 2.1.332 CLI registered the Cellix debug
binary as a local stdio server in an isolated temporary project and client
configuration. `claude mcp get cellix-test` reported Connected. The separate
Cellix stdio integration test exchanges initialization, list and read requests,
checks the selected workspace and rejects an unlisted URI and a tool invocation.
These cover CLI connection and resource scope. Desktop chat, the Desktop Code tab,
SSH attachment, external writes and paid execution require separate evidence.

A separate real Claude Desktop 18.35363.2 process launched the local server from a
disposable Electron profile on December 5. The stdio trace recorded an initialize request,
a successful initialize response and the client's initialized notification. It did not issue
a resource read during that session. Desktop chat retrieval, Code-tab participation and
agent delegation require separate evidence.

For a Desktop smoke test, add a uniquely named entry to the client's existing
`mcpServers` object using the absolute Cellix binary as the command and
`["mcp","serve","--workspace","/absolute/workspace","--share-preview"]` as
arguments. Use a disposable workspace with a reviewed proposal. Confirm its
objective in the returned resource, read again after a change, and remove only
the test entry. Test chat and Code separately. Anthropic documents how the
local Code tab loads Desktop and CLI configuration. [Desktop MCP configuration](https://code.claude.com/docs/en/desktop#shared-configuration)

On this machine Codex CLI 0.174.0's `debug models --bundled` listed
`gpt-6.2-astra` and `gpt-6.2-sol` with high and xhigh among their efforts,
and `gpt-6-luna` with low through max. Claude Code help listed opus, sonnet
and fable aliases and low, medium, high, xhigh and max efforts. These are local
CLI declarations. Per-account access, scientific performance and available
quota were unmeasured. Codex documents subscription access through ChatGPT
sign-in and separately billed API-key access. The proposal and stdio tests
require neither. [Codex authentication](https://developers.openai.com/codex/auth/)

### Installed provider metadata, 2026-12-05

The guarded CLI diagnostic `installed_native_provider_metadata_smoke` ran on macOS
through the actual installed clients. Codex 0.174.0 answered initialization,
`account/read` with token refresh disabled, `model/list`, and the explicitly
requested `account/rateLimits/read`. It reported ChatGPT account mode, eight
visible catalog entries, and capacity windows. Its catalog declared low, medium,
high, xhigh, max and ultra efforts for six IDs: gpt-6.2-sol, gpt-6.2-astra, gpt-6.1-terra, gpt-6.1-sol, gpt-6-astra
and gpt-6-sol. Two additional entries, gpt-6-luna and gpt-5.6-luna, declared
low, medium, high, xhigh and max. Account identity, limits consumed, and reset times are excluded
from this acceptance record. [Codex app-server](https://developers.openai.com/codex/app-server/)

Claude Code 2.1.332 answered `auth status` with `loggedIn: true` and
`authMethod: claude.ai` on this host.
The command supplies neither a model catalog nor capacity windows. Neither
provider received a prompt or started a model turn. Actual per-model access,
billing guarantees, agent sandbox permissions, and Desktop interoperability
were outside this diagnostic. The separate deterministic protocol fixture also
passed. [Claude Code CLI reference](https://code.claude.com/docs/en/cli-reference)
