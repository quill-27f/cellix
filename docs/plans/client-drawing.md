# Clients draw the workspace (#115)

Approved for 0.39.0, measured against 0.38.3, wire 1.6. This is the migration
plan. The measurements below describe the existing frame path. The targets
are acceptance tests for the new path.

A workspace owns durable data, revisions and work that runs on its machine.
A window owns its view and every decision about where to put something on
screen. The same Rust components lay out, draw, hit-test and handle local input
in Desktop, a pixel terminal and a cell terminal. They consume bounded,
versioned copies of workspace data. The server still works with no windows.

## 1. Where time and bytes go today

In `server.rs::draw_for` each stale view calls `App::draw_view`, then the
server compares two grids and sends changed cells, paint, regions and bitmap
references. The editor's visual rows and menu hit targets already depend on
one window's measurements by then. `client.rs::Remote` and Desktop's
`CellixView` apply the change to a mirror. A cache hit for every glyph still
leaves a round trip before the caret can move. Conversely, history compression
makes repeated remote frames very small. A naive snapshot of all the files,
or even all the visible lines after each edit, would lose that advantage.

I drove a Desktop-capable MessagePack client against the real 0.38.3
`attach --stdio` bridge. The local process ran on macOS and the SSH server
ran on an isolated arm64 Linux guest. Both used development builds. Each
connection had a fresh project and home, 113 × 29 cells of 17 × 36 pixels,
scale 2, regions and bitmaps enabled. SSH used the existing compressed grid
history. Ordered queues at the client delayed each direction by 50 or 150 ms,
including acknowledgements. The two delays below are added RTT. SSH and
guest overhead are extra.

Each entry gives **bytes both ways / milliseconds**, medians across three
sessions per link. Individual keys and wheel notches have 30 samples per link.
Count application framing, acks, bitmap bytes and incidental updates through
settling, excluding SSH envelopes. Start the clock immediately before sending.
Stop it on the first decoded grid that shows the change. These measurements
exclude presentation to the display. They ran alongside build work on the
shared machine. Before step 3 rerun on a quiet machine with no other guard
job, pairing optimized 0.38.3 and candidate builds. Add those measurements
here and use that table for release decisions. The development numbers below
only establish where to look.

| Case | Local | SSH +100 ms | SSH +300 ms |
|---|---:|---:|---:|
| One typed letter | 1,008 / 19.9 | 140 / 341.3 | 140 / 528.2 |
| One wheel notch | 2,009 / 12.6 | 172 / 337.0 | 172 / 547.3 |
| Open 10.4 MB | 24,661 / 26.4 | 3,361 / 323.4 | 3,857 / 542.5 |
| Review | 19,810 / 171.1 | 2,849 / 392.0 | 2,849 / 611.6 |
| Page with pictures | 279,340 / 96.2 | 33,631 / 391.7 | 33,631 / 607.1 |
| Printing pane, 60 lines | 57,146 / 5,663.7 | 3,503 / 2,757.2 | 3,378 / 3,158.9 |

The p95s for a letter were 198.9, 461.7 and 595.7 ms in that order. For
a notch they were 193.3, 404.6 and 596.6 ms. The large local spread is a
reason to rerun rather than make a release decision from these numbers.

Reproduce the sequence after Welcome and the initial frame settle.

1. Open a 10,400,000-byte file containing 160,000 numbered ASCII lines of
   65 bytes each. Wait for line zero. Send `QWERTYUIOP` as ten independent
   character keys. Require the new prefix before sending each next key.
2. Send ten separate three-line wheel notches at column 67, row 13. Require
   the top visible line number to change each time. Allow 120 ms of settling
   after each key or wheel event.
3. Open Review with Ctrl+G against a tracked three-line Rust file with two
   lines changed. Wait for Discard and close it. Open Markdown referring to
   the same 256 × 256 PNG twice (`desktop/assets/cellix.png`). Require its
   tab and a received bitmap. Exactly one bitmap crossed each connection.
   Allow 550 ms for each file and Review, 600 ms for the picture page.
4. Run New Terminal from the palette, then start a Python writer in that
   pane. Print 60 numbered lines at 30 Hz. Time through the last visible
   number, with a further 220 ms for byte accounting. This includes process
   launch and the writer's two seconds. First-output medians were 3,390.8 ms
   locally, 381.4 ms at +100 and 533.6 ms at +300.
   A slow connection can coalesce output. Verify the last line and the
   program's progress independently so dropping work never counts as a win.

A separate encoding experiment used numeric MessagePack tuples and five-byte
framing. A one-letter insert with epoch, serial, document, revision and byte
range plus confirmation and ack occupied 60 bytes. The first 58 lines and
range header took 3,801 bytes plain or 445 with history compression. Another
29 lines took 1,916 or 303. Sixty terminal scroll and changed-row tuples
took 2,460 or 1,475. These are isolated payloads, excluding chrome, resource
delivery, retries and unrelated changes. They test feasibility. Only a
running implementation can establish the end-to-end result.

### Release baseline, 2026-12-17 (gates compare against this)

Release builds, paired: 0.38.3 (the released Mac binary and the released Linux musl
binary) against the candidate at bcf2d57c (int-039 before step 3, built the same ways). The
same driver, fixture and window as above, local and over SSH to an arm64 Linux guest with
100 or 300 ms added. Three sessions per build per link, the builds alternating run by run,
11:08:54–11:13:57Z, with no guard job running. The one-minute load beside each run was
1.3–6.6 and syspolicyd 122–248% CPU, so the machine was quiet but not idle. Logs:
`target/115-baseline/trace.log`.

Each entry is **bytes both ways / median ms**, 0.38.3 then candidate. Letters and notches
have 30 samples per link, the rest 3.

| Case | Local | SSH +100 ms | SSH +300 ms |
|---|---:|---:|---:|
| One typed letter | 1,008 / 12.3 · 1,008 / 11.1 | 140 / 126.3 · 140 / 126.5 | 140 / 324.0 · 140 / 327.3 |
| One wheel notch | 2,357 / 6.2 · 2,357 / 6.9 | 173 / 121.3 · 172 / 120.6 | 172 / 319.2 · 172 / 319.4 |
| Open 10.4 MB | 24,671 / 12.9 · 24,709 / 17.4 | 3,336 / 136.7 · 3,374 / 131.3 | 3,336 / 325.0 · 3,375 / 337.4 |
| Review | 19,810 / 129.3 · 19,848 / 133.6 | 2,838 / 166.2 · 2,887 / 165.1 | 2,849 / 396.5 · 2,887 / 372.7 |
| Page with pictures | 279,350 / 34.6 · 279,426 / 37.5 | 33,632 / 149.0 · 33,713 / 136.8 | 33,633 / 337.3 · 33,711 / 328.6 |
| Printing pane, 60 lines | 57,799 / 5,859.6 · 57,885 / 2,857.4 | 6,115 / 2,405.7 · 6,241 / 2,407.2 | 3,573 / 2,573.7 · 3,542 / 2,495.9 |
| Connect | 27,353 / 94.6 · 27,618 / 91.8 | 4,416 / 249.4 · 4,561 / 255.0 | 4,421 / 359.4 · 4,562 / 378.4 |
| Palette | 7,769 / 13.5 · 7,807 / 9.3 | 1,584 / 121.5 · 1,621 / 124.2 | 1,583 / 319.6 · 1,621 / 315.0 |

p95 for a letter, 0.38.3 then candidate: 29.7 · 39.0 local, 139.5 · 168.2 at +100, 338.8 ·
348.4 at +300. For a notch: 17.2 · 10.5, 139.1 · 144.9, 358.7 · 352.5. The printing pane's
first output was 3,491.2 · 495.1 ms local, 137.2 · 132.4 at +100 and 332.0 · 328.5 at +300.
One candidate connect locally took 989 ms. The letter's p95 rose locally and at +100 while
its median didn't: one set of 30, so it is to be repeated before it counts as a regression
over 5%. Over SSH every case now sits within about 30 ms of the added delay, where the
development builds above were 200–240 ms over it.

**The letter's p95 repeated, 17:35:31–17:41:18Z.** I ran two more alternating sets of 30
letters per build per link, with the same binaries, local and at +100 ms. The other agents
started no guard job for the whole run. At the start the one-minute load was 2.78 and
syspolicyd 1.7%; at the end, 1.87 and 80%. Beside individual runs, syspolicyd ranged
1.6–106%. Log: `target/115-baseline/repeat.log`.

| Letter p95, 0.38.3 · candidate | Local | SSH +100 ms |
|---|---:|---:|
| First set (above) | 29.7 · 39.0 | 139.5 · 168.2 |
| Repeat, set 1 | 37.3 · 36.8 | 135.2 · 155.4 |
| Repeat, set 2 | 35.2 · 37.3 | 169.0 · 156.0 |
| Repeat, both (60 each) | 35.2 · 36.8 | 153.9 · 155.4 |

The medians stay together: 14.5 · 15.2 ms local and 128.9 · 129.2 ms at +100, with
bytes the same in both builds. Within a set, either build can be the slower one, by up to
the first set's gap. So the first set's rise was noise, and no regression is recorded. In
both builds, the slow letters locally are mostly the same keys in each run of ten. That is
structure in the trace, not in either build. For a notch over the 60, the p95 is 30.0 ·
12.7 ms local and 131.4 · 142.2 ms at +100, which is also inside the spread between sets.

A read-only review found nothing on the keystroke path between 0.38.3 and bcf2d57c that
costs extra on some keys. The driver times up to the first decoded frame, so it doesn't
cover the client's presenting. That leaves the server, where each changed step is
constant-time per key. Step 3's own changes are not in bcf2d57c: the edit journal and the
state branches in `draw_for`. Their frame-route cost is measured at step 4's landing
against this table.

### Targets for the same trace

- Locally and at both added RTTs, cached editor scroll and eligible key echo reach a
  client grid within one 60 Hz frame (16.7 ms) at p95. Measure local response and
  authoritative confirmation separately. A cached wheel notch needs no
  synchronous request. Charge asynchronous range replenishment to the trace.
- Median total bytes per key at most 100, amortized bytes per notch at most
  120 on SSH, including a full margin refill. Include both directions.
  An idle view produces no stream of state snapshots.
- On this fixture aim for at most 12 KiB local and 3 KiB remote for opening
  the large file, 10 KiB and 2.5 KiB for Review, 12 KiB and 3.5 KiB for the
  printing pane, and no increase for the picture page. Repeated placement of
  a cached picture adds no image bytes. Test incompressible text separately
  for bounded memory, request count and range size.
- Require no extra serial round trip for initial useful content on a miss.
  Repeat on the same hosts with paired frame and state builds. Investigate
  repeatable latency regressions over 5% per case. Block release on a
  regression over 5% in local warm startup, CPU at idle or while printing,
  or process memory compared with 0.38.3. Measure the client and server
  together. Also check throughput, frame time and release key/scroll tails.

## 2. State and ownership

An object ID is scoped to a server runtime. IDs survive tab moves. An edit
names a document, its revision and a range in UTF-8 bytes at character
boundaries. The component maps between that range and graphemes, display
columns, wraps, folds and pixels. A file name, screen position or index into
a filtered list is never the identity of an edit target.

| Data on the workspace machine | Replica delivered to an interested window | Owned by that window |
|---|---|---|
| Project tree, open documents, dirty buffers, revisions, undo, saves, file watchers | Tree children on expansion, tab and file metadata, line ranges, text splices, token kinds, folds and diagnostics anchored to text | Chosen file, tab order, splits, wrapping, zoom, caret, selections, scroll anchors, colours |
| Git, Review, comments, to-dos, Compass, history, agent jobs and approvals | Ordered IDs and changed records, hunk lines and decisions, threads, activity, status and permitted actions | Filters, focused row, column widths, expansion, scroll, selected hunk, unfinished local form input |
| PTYs, session hosts and emulators | Mode changes, title, cursor, scroll region, changed runs of terminal cells and requested history, image references | Pane arrangement, terminal font, fitted rows and columns, viewport, selection and copy |
| Language servers, search, agent discovery, completion, speech from tools | Cancellable results keyed to query, object and revision, incrementally delivered | Suggestions, highlight, previews, popover placement, hover and dismissal |
| Document parsing, typesetting, PDF rendering, image decoding | Block IDs, prose and marks, links, source anchors, intrinsic sizes, requested page or image at a resolution bucket | Flow, line breaking, pagination of flowing text, scaling, clipping and placement |
| Machine capabilities, settings and workspace policy | Values with scope and revision, available actions, jobs, presence and ports | Client capabilities, local appearance, keymap, clipboard, browser and OS effects |

The window asks for the visible range plus a bounded margin on either side.
For a large text file start with the visible lines and a screen ahead, then
prefetch in the direction of motion. Limit each chunk by bytes as well as
lines. Split a giant line at character boundaries and send the surrounding
context needed for shaping. Keep an index of line starts for cached ranges,
the total count, and a stable anchor through insertions. Evict cold ranges
under a per-connection memory budget, pinning pending edits. An unseen tab
needs its label, dirty state and activity count. A hidden printing program
does not stream its screen. Keep detecting requests for attention and finished
turns on the server and test both while the program is hidden. On reveal
request one current terminal snapshot. Test Find and copying a selection in
100,000 lines of scrollback through range requests without pulling the whole
history. Desktop aggregates Global Compass and Notifications locally from
the subscribed workspaces and machines.

Keep the existing bitmap ledger, compression and explicit forget messages.
A repeated image has one payload per cached resolution. The client can place
the same image twice. Local text rendering never transfers a font, atlas or
glyph bitmap. Server-produced pages carry source boxes for selection and links.
Rich text uses semantic spans. A PDF page or PTY grid is a machine result,
whereas an editor grid or a raster of an entire settings pane would violate
the boundary.

## 3. Protocol and recovery

Extend wire major 1 by negotiation. Add a default-off state version to
`Caps` with the next free minor when implementing it. Keep the frozen
`Hello`, `Welcome`, `Refused` and bridge framing. Only send a state offer
when both sides negotiated the minor and the client offered that version.
The first response after Welcome chooses the mode. An old peer gets the
existing frame stream, with its normal acks, regions and compression.
Keep a switch for comparison and rollback through 0.39.0. Make state the
default for matching clients only after the parity gates in section 6.

Proposed messages, encoded as MessagePack inside the existing length limits,
with separate compression history for state deltas on a remote link.

| Direction | Message | Contract |
|---|---|---|
| Server → client | `StateStart(version, epoch, capabilities)` | Select one version and bind it to the Welcome runtime and view |
| Client → server | `Watch(id, generation, ranges, resolution)` | Replace prior interest for that object, including an empty set on close |
| Server → client | `Snapshot(epoch, seq, objects, through)` | Self-contained initial or repaired subscriptions with object revisions and accepted input watermark |
| Server → client | `Delta(epoch, base, seq, through, changes)` | Atomically apply typed insert, remove, update, splice, scroll and invalidate operations to the stated base |
| Client → server | `Act(epoch, serial, target, revision, action)` | Semantic intent, including text, PTY bytes, program resize or workspace command |
| Server → client | `Reply(serial, outcome, revision, correction)` | Explicit result for rejection, conflict or an action with no state change |
| Client → server | `Applied(seq)`, `Resync(last_good, ids)` | Acknowledge a coherent revision or request repair |

The connection sequence orders batches. Each object revision checks a splice
or decision. The subscription generation distinguishes a late page result
from a newer request for that object. Publish the entire batch after bounds,
IDs, revisions, UTF-8 and referenced resources validate. Ignore duplicates
and obsolete generations. A gap freezes dependent edits and requests a
snapshot. Unknown required operations trigger resync, then a clean reconnect
in frame mode if the version cannot be understood. Never splice a frame into
a live state replica. Reset compression history and pending work on reconnect.

Use the current limit of three outstanding batches. While behind, coalesce
new changes against the last sent base and discard superseded reads. Keep
accepted edits and action results ordered. Bound pending bytes independently
of message count. Send visible text and action replies before prefetch and
large assets. Chunk large resources and cancel stale work. Advance the input
watermark even on a no-op. An origin can confirm identical edits by serial
and revision alone. Other subscribers receive the authoritative splice.
Never optimistically repeat an effect, a PTY write or a save after a transport
failure. Reattach to the pinned runtime and reconcile unresolved text against
the confirmed snapshot. Preserve ambiguous edits for the person to recover.

## 4. One component implementation

Create `crates/cellix-components`, used directly by the CLI and Desktop.
It depends on the wire value types, input, rendering and pure text helpers.
Keep transport, filesystem access, agent integrations, process creation and
platform SDKs outside it. Avoid a dependency from Desktop on the CLI or
from the wire crate on the component crate.

- `Replica` applies snapshots and changes. Read-only models expose the same
  shape over an in-process workspace and over a replica. The server projects
  these values from its live objects. Never serialize an `App`, raw agent
  credentials, keychain entries, editor caches or the entire working tree.
- `Window` takes the display, measure, theme, pointer, gestures and local
  overlays now in `app/view.rs::View`. Move the per-window part of editor
  navigation, selection and dock layout here too. The server keeps interest,
  presence and sizing ownership per view. A resize from the most recently
  active view supplies PTY rows and columns. Other views fit the reported
  screen without repeatedly resizing the program.
- Move the pure parts of `App::draw`, `editor.rs`, `dock.rs`,
  `settings_page.rs`, `panels.rs`, Review and document layout into component
  functions taking models and window state. Layout returns a hit map and
  semantic regions. Drawing and pointer dispatch use that same layout.
  A press resolves to a stable object and action locally. The server checks
  the action, target, revision, capabilities and policy again.
- Split `App::handle` and `App::run` by effect. Window actions change local
  state, workspace operations go through `Act`, platform effects go to the
  active client adapter. Machine work returns versioned results. Responses to
  cancelled queries or earlier focus generations cannot open a new menu or
  take focus.
- Each window draws to a local `cellix_render::Grid`. Desktop's
  `grid_paint` and native surfaces, the pixel terminal's tile cache and
  the plain terminal's cell backend consume it. Share all layout and interaction
  rules. Desktop and the pixel terminal rasterize text with the same
  code in `cellix-render` and the client's fonts. Presentation adapters own
  accessibility, native handles and OS integration. The capability table from #114 governs menus,
  palette, toolbar and Settings together. In particular a plain console offers
  an external browser route and never starts a terminal browser.
- For an old peer the server calls the same components in a compatibility
  view and encodes the resulting grid with the existing sender. When all
  clients negotiate state, a counter around `draw_view` must stay at zero.
  Keep process, in-process and embedded modes exercising the same actions.

## 5. What can change before a reply

Scrolling cached rows, moving a caret, selecting, hovering known content,
opening menus and changing appearance are local. Never ease a scroll.
Coalesce range requests across wheel events. Preserve the anchor at the edge
of cached content, show a pending region on a miss and fill it on arrival.
Dragging past the viewport requests more rows. Remote hover documentation
and completions use cancellable queries. Keep focus and menu navigation usable
while waiting. A long selection can use endpoints without holding its middle.
A copy that needs missing text requests that exact range and revision.

Typing in the editor or an explicitly echo-safe text field immediately adds
a provisional splice and caret to a separate overlay. Commit IME composition
once. Do not predict a password, terminal input, raw program output, a
destructive action or a command with unknown behaviour. Handle a burst by
ordering serials and composing edits against the previous pending edit.
Apply confirmed changes to the immutable base, drop acknowledged serials,
then replay outstanding nonoverlapping splices. Rebase through concurrent
edits by stable anchors. On overlap or invalid ranges stop prediction, retain
the draft and get authoritative context. Test two writers, rejected edits,
undo, reconnect during a burst, combining marks, emoji, wide cells and RTL
boundaries. A late reply cannot resurrect a closed tab.

Client-owned fonts (#100) and appearance (#101) use the local family,
fallback, metrics, interface scale, row height, colours, scroll preference
and Motion. Desktop migrates the local settings once. A terminal reads its own
settings. Only the derived viewport, requested resources and changed program
sizes need to cross a state link. For frame peers keep sending display metrics.
Render text on the client even when the chosen face exists only on the Mac.
Test 110% becoming 100%, changed zoom with two running programs and one
workspace open from windows with different choices. Local echo and scroll
(#111) use this same layout, clipping and measurement code.

## 6. Landing order and gates

Each step keeps the previous route working. Add a failing outside test, make
it pass, verify the staged tree, then land it. Keep the protocol and ownership
decisions in DESIGN as each takes effect. At each landing report the step,
what moved, server grid draws for state clients, trace bytes and latency, and
an estimate of work remaining. Mark counters as unavailable until instrumented.

1. After plan review, establish the common crate with basic-font and cell
   presentation rules (#113), then one capability table (#114). Check the
   cell tour with a plain font. Introduce window metrics, rasterization,
   migration and per-client appearance (#100 and #101) while frame transport
   continues to work.
2. Declare scope and move settings, shortcuts and notification ownership
   (#103–105). Handle browser forwarding across ports and HTTPS (#99).
   Move open and transfer effects, detach and stop, presence, upgrades and
   ports (#106–110) to their owners. With #107 and #109, let the CLI and
   Desktop list, restart and stop servers (#116). Restart hands unsaved
   buffers and undo history to the installed version, rejoins the same
   session hosts and reconnects each window. Check session PIDs and edits
   across the handoff. Each capability has a tested fallback.
3. Add opt-in state negotiation and golden transcripts, including mixed
   versions, malformed batches, resource eviction, view isolation, disconnect
   and resync. Start with one file and a minimal shell of tabs and controls.
   In tests run both paths against identical scripted actions and compare text,
   hit targets, region semantics, clipboard requests and server state.
4. Extract editor layout, code and prose, ranges and local prediction (#111).
   Move tabs, tree, split panes, commands, settings, dialogs, tooltips and
   palette. Add program snapshots, terminal deltas, cursor and image delivery.
   Verify scrollback, input modes, visible and hidden output, live resize,
   Unicode widths, selection and browser handoff.
5. Extract Review and history, comments, tasks and Compass, agents and
   conversation, document blocks, previews and heavy page resources. Exercise
   every surface with a state-only client and assert no server grid draws,
   hidden frame fallback or unrequested file bodies. Until coverage is complete
   keep the opt-in internal. Give the App harness an in-process server and
   state client mode. Pass the entire App suite through this mode before
   step 6 and add a Linux CI job running it.
6. Require state by default for matching clients in 0.39.0. Any surface
   still missing on that route blocks release. Update AGENTS.md to make
   explicit that each client draws its own grid. Run the entire tour in Desktop, pixel and
   plain terminals with UI review and air, Desktop scenes, old/new peer tests,
   live Linux SSH and console reconnects. Repeat the measurements with both
   modes on the same binaries. Test load, latency, capped memory, stale
   batches and slow readers. Compare release builds against 0.38.3, run Linux
   suites including Clippy and two macOS verifies. Retain the old peer route
   for the lifetime of wire major 1. Removing it requires a separate major
   protocol decision and an upgrade path.

## 7. Step 3 as built (wire 1.13)

Step 3 adds the protocol and a first state window. It keeps everything else on
frames, so a state client in this step sees one file's tabs and text only.

- `Caps::state` carries the highest state version a client reads, 0 for none.
  A server answers with `StateStart` straight after Welcome and Display only
  when the Hello says minor 13 or later and a nonzero state version, and when
  `CELLIX_STATE=off` doesn't stand in its environment (the rollback switch).
  Since step 6 (0.42) a client offers state unless `CELLIX_STATE=off` stands in its own.
- Messages, all top-level so an older peer passes over them:
  `ServerMsg::{StateStart, Snapshot, Delta, Reply}` and
  `ClientMsg::{Watch, Act, Applied, Resync}`. A change, object or action the
  client doesn't know decodes as `Unknown`, which the replica treats as a gap:
  it asks for a snapshot, and after a second unknown in a snapshot it
  reconnects on frames.
- Objects: one `Shell` (the open documents with label, path and dirty state,
  and the server's active document as a hint at attach) and a `Document` per
  open file (revision, line count, bytes, and chunks of whole lines with the
  byte offset of their first line). Object IDs are numbers for the server's
  lifetime and never an index into the tab list.
- A document changes by `Splice { id, from, to, at, remove, removed_lines,
  insert }` in UTF-8 bytes. The server reads them from a bounded journal on
  `Buffer` (edits since a revision). Past the journal's reach it sends
  `Invalidate` and the watched chunks again.
- `Act { serial, target, revision, action }` carries an edit composed against
  the replica's revision plus the client's own unconfirmed edits. The server
  shifts it past edits that came from anyone else since that revision, and
  answers `Conflict` where they overlap. Each delta's `through` is the last
  serial taken in, so the client drops its pending edits up to it.
- The server counts grid draws per client kind. A state-only client must
  leave its count at zero; tests read it from `Core`.
- Tests: wire goldens for 1.13 and transcripts (mixed versions, malformed and
  unknown batches, resync, eviction of a range, two views each with their own
  interest, disconnect and resync), and the same scripted actions on a frame
  client and a state client against two servers, comparing document text,
  what a press on a tab picked, copied text and the files on disk.

## 8. Programs on the state route (step 4, wire 1.23)

Agreed with the lead on 2026-12-17 as 1.17; it became 1.23 on 2026-12-18, when 1.17 to 1.22 went to other work. A program in a terminal pane is an object like a document,
with its id from the same counter.

- **Rows as data.** A row is runs of cells of one look (`state::program::Span`): its text,
  one char a cell, two columns each in a wide run, and marks that join the cell before them.
  A look keeps the colours as the program named them (`Default`, `Dim`, one of the 256, or
  RGB), so the window's own theme decides what they look like. It also keeps every attribute
  a terminal draws: bold, dim, italic, five kinds of underline and their colour, strike,
  inverse, hidden, and the OSC 8 link. Blank cells at a row's end aren't sent.
- **One painter.** `cellix_components::terminal::draw_rows` paints rows into the grid for both
  routes. The frame route now turns its emulator's screen into the same rows
  (`Session::shown_rows`) and paints them with it, so the two can't drift. The grid can't yet
  show strike, the kind of underline, its colour or a link; they travel already and are drawn
  once the grid can.
- **Head.** Size, title, bell count, alternate screen, whether the program takes the mouse,
  cursor place, shape and blink, whether it has ended, and how its lines are numbered (below).
  Clipboard writes the program asks for (OSC 52) are asked of the window, as frames do.
- **Numbered lines.** The screen's top row is line `base`, the rows under it count on, and the
  `history` lines above it count down to `base - history`. A line keeps its number as it
  scrolls into history, so a window keeps every line it holds by number and nothing moves
  when output scrolls: the head's new `base` says where the screen now starts, and only rows
  whose content differs from the window's copy at that number are sent. When the numbering
  can't be kept, the `epoch` goes up and the window drops all it held.
- **Changes.** `Program` (the head, whole), `Lines` (numbered rows that changed, or that a watch
  asked for), `Found`, `Copy` and `Pictures` (placements; the pictures themselves go once each
  by content hash through the bitmap ledger, with a size cap, dropped once off-screen and
  evicted). History comes only on a watch of its lines. A program no window shows sends
  nothing. On being shown again, one snapshot goes. The server keeps parsing every program's
  output and keeps telling when one needs the person or has finished.
- **Counting, exactly.** alacritty doesn't count lines scrolled into history, but its history
  grows by one for each, until it reaches its limit. While a window watches a program, the
  main screen's limit is raised by `COUNT_ROOM` (1024) lines around every chunk of output, so
  growth is the count; once half that room is used, the oldest lines go in one batch, which
  keeps alacritty from reallocating on every chunk. Scrolling a region that doesn't start at
  the top moves nothing into history and counts nothing, which the first plan's offset trick
  (holding `display_offset` at 1) would have over-counted. A new epoch starts, with `base` at the
  history's size, on a resize (lines reflow), a cleared history (`ESC [3J`, `ESC c`), a move to
  or from the alternate screen, a chunk that fills the whole room, and before the numbers
  near `u32::MAX / 2`. A server's link still compares by content the rows it sent that moved
  into history, and sends again any that changed before they scrolled.
- **Input, never predicted.** `Key`, `Paste`, `Mouse` and `Focus` are encoded on the
  server against the program's live modes: application cursor, bracketed paste, kitty
  keyboard flags and focus reports. `Resize` comes only from the view that sizes, as now.
- **The window's own.** Selection, scrolled-back viewport, Find marks and copy. Copying
  rows it doesn't hold asks for them by number; Find across history is an action answered on
  the server with where the words are, so a 100,000-line history is never pulled.
- **Pace.** A fast program coalesces to the latest rows for each window. A slow reader gets
  the newest state, never a queue. A test with a slow reader reports bytes and the server's
  memory.
- **Tests.** A golden `wire-1.23.bin` and mixed versions. Both routes are compared over a
  scripted full-screen session (as vim, less or htop draw), scrollback, resize and selection.

## 9. How a surface joins the state route (decided 2026-12-22, for 0.41)

Codex reviewed a first proposal, one generic Page of styled blocks for every surface, and
showed it loses what windows need to draw and act. The lead's decisions, from that review:

- **Typed rows, shared machinery.** Each surface keeps its own row type: Review a hunk's
  paired sides with their line numbers, intraline ranges and moved marks; a conversation its
  turns, items, tool states and plan steps; a document its blocks, with real table cells.
  What they share is the range protocol, a sparse cache of rows and the styled runs inside a
  row. Rows never arrive wrapped: the window wraps at its own width. Permissions stay on the
  question protocol, a program's output on Program, drafts in the window's own fields.
- **A press acts on what was painted.** A window keeps the hit map it last presented, and a
  press, a key on a focused control, a menu or a toolbar takes its page, revision, row,
  action and target from that map, never from the replica as it stands after a later apply.
  A gesture that spans a change of layout (a reflow, a fold, a scroll, a refresh) is
  cancelled; down and up must land on the same live control. The server checks the epoch,
  the view, that the action is allowed and the exact version of what it acts on (a file's
  base, a hunk's index, a proposal's revision), refuses on a mismatch and refreshes, and never
  replays an effect it isn't sure of. Links carry a typed destination; the one shown is the
  one taken. This holds for today's surfaces too.
- **Edits and fills are different messages.** A snapshot is a revisioned head, a row count
  and indexed chunks, with holes between. The first cut changes a page only by replacing a
  row, appending, truncating the tail, or invalidating the page so the window fetches again;
  arbitrary splices wait. A fill names the page, revision, generation and first index, and
  fills only that version's slots; a stale one is dropped, never shown beside newer rows.
  Ranges are half-open against a known revision. Unmounting, eviction, empty interest and
  deletion each mean their own thing.
- **Row identity.** Each row has an ID never reused in the page's life, apart from the turn,
  thread or hunk that owns it; a fragment of a long row is that ID and a byte interval. The
  scroll anchors to an ID and offset and falls back to the nearest survivor; the tail is
  followed only while it was being followed. Filters are per view.
- **Selection, copy and find** need a contract per surface: its selectable text (separators,
  folded parts, a diff's side, controls), endpoints as logical IDs and offsets at a revision,
  editing only where a range maps to a named source at its captured revision, a bounded copy
  of unloaded ranges by request, and find with a query ID, a revision and bounded results.
- **Budgets per connection**, not per row: the number and union of ranges with read-ahead,
  bytes encoded and decoded, pending work, pinned selections, results and pictures, across
  pages and batches, snapshots and heads alike. A malformed batch is refused whole.
- **The route is picked at connect.** A connection has a floor covering every surface, role,
  action and request that can appear; a peer below it gets frames from the start, never a
  switch mid-connection. A newer client offered an older server's start falls back to frames
  once, keeping drafts and uncertain outcomes.

**Order.** Before any minor or golden, two slices settle the envelope, built over the slow
link at two widths: a paired diff whose missing side crosses a chunk boundary, and a
streamed reply during which an earlier tool completes. Then other surfaces join. All of it is
0.41's; 0.40 carries the editor and terminal on the state route, still opt-in.

**Tests every surface must have** (the review's invariants):

1. A press between an apply and the next paint acts on what was painted, or is refused.
2. A gesture across a reflow, fold or scroll is cancelled.
3. The server refuses an action on a changed target and the window refreshes.
4. A late fill after an edit fills nothing and leaves no mixed versions.
5. Rows arrive unwrapped and draw the same at 40 and 88 columns.
6. The scroll anchor survives a rebuild; the tail is followed only while followed.
7. A selection across evicted rows copies all of it, or leaves the clipboard alone.
8. An oversized watch and a malformed snapshot are refused within their budgets.
9. An older peer gets frames at connect; two clients of different minors at once.
10. Parity with the frame route on the App suite's state route, and a slow-link run.

## 10. Documents as pages (decided 2026-12-31, for 0.42, to-do #486)

Until this lands a state window opens Markdown, LaTeX, tables and notebooks as their source,
and a PDF as an empty text file. Frames show the page.

**The window lays the page out**, with the code frames use (`rendered.rs`), from the text it
holds. The server sends what it alone can make: pictures, formulas, diagrams, and a paper's
or a notebook's facts. Two reasons. Typing is already predicted in the window's own text, so
a page laid out there changes at the keypress, where rows laid out by the server would wait
a round trip for every wrap. And the terminal client already lays out comment cards this way
(`card_page.rs`), so it has the code.

| Server | Window | Shared code |
| --- | --- | --- |
| Text, revisions, undo, saves, decoding pictures, diagrams, LaTeX builds, the paper's facts, kernels | Rows, wrapping, caret, selection, scrolling, the open formula | Layout, movement, the painter |

- A page is laid out from its first line, because list numbers, footnotes and front matter
  depend on what came before. The window asks for the text from line 0 to its view and a
  margin past it. Up to 256 KiB is a page (a first guess, to be measured); past that it stays
  source until blocks can be started from the middle.
- A figure is asked for by its place in the text at a revision, never by a path. Decoding a
  picture, drawing a diagram and building LaTeX stay on the server: they can open files, and
  project files aren't trusted. A formula is typeset in the window, as on a comment card: its
  typesetter reads the words and its own font, and nothing else.
- Places are kept as line and column. Layout counts characters and the wire counts bytes, so
  one tested converter stands between them.
- Someone else's edit moves the caret and the blocks it touches. The view stays on a source
  line, so a figure that arrives late doesn't move the words being read.

In order, each merged and verified alone:

1. A page can be read. The terminal client holds the frames' own `Editor` over the window's
   text (`held_page.rs`, behind `cellix_components::document`), so the painter needn't come out
   of it first, frames don't change, and both routes draw with the same code. It's given a
   file's name, never its path, and opens nothing the text names.
2. It can be edited: that editor runs the key, as on frames, and the window sends the one
   change it made as its prediction. Checkboxes, links and the pointer's moves follow.
3. Blocks are kept between edits, so a long page stays quick.
4. Figures and formulas from the server.
5. CSV and TSV.
6. Images and PDF tabs. These share nothing with 1 to 3 and can go beside them.
7. Long documents from the middle.
8. Papers: numbers, citations and references. Until then `.tex` stays source, since a wrong
   citation number is worse than none.
   Done (1.107, `cellix_wire::paper`): the host reads the project and sends its macros, theorems,
   counters, labels and cited references beside the text, and the window numbers from those. It
   builds what only LaTeX can draw, and only from lines the file itself has.
9. Notebooks with their saved outputs, then running cells. The server sends what stands under each
   cell (`cellix_wire::notebook`) in the batch of the text that numbered the cells, so no result
   lands under another cell. Pictures are the kernel's words for them until step 4.
10. Comments, Find, tracked changes and spelling on a page.
11. Desktop. It links neither the layout nor the grammars, so it needs them in a light crate.
    Desktop stays on frames until then: the route is chosen when it connects.

To measure before step 3: how long a layout takes by a document's size. Over about 8 ms a
keypress with step 3 in place would reopen this decision.
