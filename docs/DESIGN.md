# Cellix design

Date: 2026-11-01, goal revised 2026-11-07. Progress is in `docs/PROGRESS.md` and
`harness/features.json`.

## Goal

The editor you keep open all day in the terminal you already use, locally or over SSH: VS
Code's layout and keys, what a developer does every day without extensions, and what VS Code
can't do from a terminal. That last part is the reason to choose it:

- Agents built in: the real agent in the side pane, comments it answers, plans and turns to
  review, and sessions that outlive a quit or a dropped connection.
- Documents as pages: Markdown and LaTeX edited as typeset pages, with PDFs beside them.
- Native over SSH: Cellix runs where the code is, with nothing installed on the far side
  and no multiplexer, as light on the machine as a terminal program should be.

It began as a companion for reviewing and correcting agent work. Used standalone, with
workspaces in place of tmux, it became the place the work happens, so parity with VS Code's
everyday features is now part of the goal: the floor, not the point. VS Code's extensions are
not part of it. Most serve a way of working from before agents; languages come from the
registry and language servers, and the rest of the effort goes into the loop of working with
agents: directing them, watching them, reviewing what they did, checking it works, and keeping
what was decided. The README leads with this since 6 December 2026, at the person's request: an
agentic development terminal where development happens, with the panes inside Claude Code, Codex
and Gemini CLI as another way in, described last.

## Decisions

| Topic | Decision |
|---|---|
| Rendering | Pixels in the terminal through the Kitty graphics protocol, with a cell-based fallback |
| Rasterizer | Software, on the host (see below) |
| Agents | The real program on a PTY in a side pane, plus `$VISUAL` and thin plugins. Its interface is never rebuilt |
| Editing | Cellix's simple mode by default, optional Vim and Neovim modes |
| Multiplexers | tmux and Zellij are required targets |
| Scope | An everyday editor at VS Code's built-in level, agent-native, with document pages. No extensions; no debugger for now |
| Licence | MIT OR Apache-2.0 |

## Rendering

### Measured wire cost

CPU only on an Apple M5, with zlib level 1 and base64 framing. These are per-frame
encoder numbers. They do not include terminal or network behaviour.

| Case | 1920x1080 | 3840x2160 |
|---|---|---|
| Scroll, full frame | 0.261 MB | 0.728 MB |
| 60 fps scroll, full frames | 125 Mbit/s | 350 Mbit/s |
| Scroll, line tiles | 0.006 MB | 0.013 MB |
| 60 fps scroll, line tiles | 3 Mbit/s | 6 Mbit/s |
| Keystroke, one dirty line | 0.004 MB | 0.010 MB |
| First paint, line tiles | 0.194 MB | 0.540 MB |
| Raster one line | 0.42 ms | 0.79 ms |

Conclusion: never stream frames. Render each line or UI region once as a tile, keep
it in the terminal's image store, and move tiles by reference. Only new content
crosses the wire.

Dragging the side pane's edge is the one common gesture that breaks this: each step lays
both sides out at a new width, so every row is a new tile, about a first paint a step
against a scrolled line's thirtieth of that. With Cellix at the far end of an SSH connection
(`SSH_CONNECTION` or `SSH_TTY` is set, one check everywhere: `pane::over_ssh`) the edge isn't moved while it's dragged: a line in the
accent follows the pointer, stopping where the edge could really go, and the two sides are
laid out once, when it's let go. With no link between, the sides follow the pointer as they
did, and the edge is drawn in the accent while it's held, as VS Code's sash is. Keeping the
resize live over a link would take placing the tiles already sent with a different crop
instead of sending new ones, which hasn't been built or measured. Measured locally with the
counters (release build, a loaded machine): 30 steps of the edge in 0.6 s drew 4 frames,
each a whole layout, 94 rows rasterized and 190 tiles, 1 MB, about 250 ms a present. The
loop already draws only the latest place when frames take longer than steps come, and the
release lands the last one, so herdr's cap of a frame each 33 ms would change nothing here;
what would is not laying the sides out while the edge is held, as over SSH, which changes
what the person sees, so it's left as it is.

### Motion

One mark says something is under way, wherever it stands (`Grid::spinner`): where there are
pictures, a ring at a quarter of its colour's strength with a quarter of it in full colour,
round at its ends, turning; on cells the braille frames `⠋⠙⠹⠸⠼⠴⠦⠧⠇⠏`. Its colour says what
it means: the accent for working. A turn is ten steps of 90 ms, 0.9 s, and every spinner on
screen stands at the same step, from one clock (`spinner::clock`). A still dot in the same
colour is the same shape with no step (`Grid::dot`), which is what a spinner becomes with
Motion off on Settings' Appearance page (`motion: false`).

The grid says when something on it turns (`Grid::spinning`), and the loop waits no longer
than the next step for input. When that step is all there is to show, nothing is laid out or
drawn again: the frame shown is taken a step on, each spinner's paint and letter
(`Grid::turn_to`), and presented. Anything else that changes draws the whole interface as
before, and the steps carry on from that frame. Nothing turning, the loop waits as it always
has, so a still Cellix sends nothing and wakes for nothing new; a spinner out of view isn't
drawn and asks for nothing. It keeps turning while the terminal says Cellix isn't the window
in front: a window beside the one being typed in is still looked at, and a spinner that stops
there reads as something that hung, for a kilobyte a second.

Ten steps are ten pictures of the row a spinner is on, and they come round: once the row's
ten tiles are in the terminal, a step sends no picture, only that row's placement moved from
one tile to another. Measured with `cargo run -p cellix --example spin` on a window of 150 by
44 at 17 by 37 px cells and rows of 50, a spinner in the side pane's tab row, a row of its
list and the status bar, 11 steps a second:

| Tier | First turn, a step | After, a step | After, a second |
|---|---|---|---|
| Pixels, direct (also over SSH) | 1.8 to 14.3 KB | 83 to 91 B | 1 KB |
| Pixels, tmux's placeholders | 1.7 to 13.8 KB | 163 to 652 B | 2 to 7 KB |
| Cells | 75 B | 75 B | 0.8 KB |
| Inside Claude Code, by value | 11 to 15 KB | the same | 120 to 160 KB |
| Inside Claude Code, by file | 11 MB written | the same | |

So it turns at that rate everywhere but inside Claude Code: over SSH a step costs what a moved
caret does. A row whose other content keeps changing pays a new tile a step until it stops,
since each step is then a picture the terminal hasn't had: on the status bar, a full width
tile of about 14 KB. Inside Claude Code's pane a spinner is the still dot. The mod keeps only
the pictures on screen, so each step there would be its row's picture crossing again, and by
file the whole pane's picture written again; Claude Code has a spinner of its own.

Cellix's own waits turn where VS Code shows progress. The status bar has one item, after the
count of problems: a spinner and what's waited on, the one most likely wanted first: a push or
pull, a PDF building or exporting, an install, a search, a task running, a language server
starting, loading, or doing what it said it began (`$/progress`, and rust-analyzer's own
`serverStatus`), named by its program, "rust-analyzer: indexing". That item is a band of the
bar to itself (`Grid::row_bands`): a step sends its tile, and the cursor moving sends the rest
of the bar and not it, where a step was a new tile of the whole bar while anything else in it
changed. The Search view says "Searching" with a spinner before it under its boxes; Source
Control's button that pushed or pulled turns with its words; a language server being installed
from Settings turns in its row where its button was; a task's tab turns until it ends. A PDF
building or exporting has the status bar's item alone, as VS Code's tasks do, and it names the
file: "Building main.tex", "Exporting notes.pdf". A message saying "Building main.tex…" stood
beside an item saying "Building PDF" until 18 November 2026; the item says it once now.

### The caret blinks

The caret blinks as VS Code's does, the user's pick on 20 November 2026: in files, on pages, in
every text box, and in a terminal pane unless its program asks for a steady cursor. It's half a
second shown and half away, VS Code's editor's figure (`ViewCursors.BLINK_INTERVAL`, 500 ms;
530 ms, first thought of, is Windows' caret time), one phase for everything on screen
(`app/blink.rs`). Any key, paste, press or drag shows it and starts it over, and so does the
caret or a terminal's cursor being drawn anywhere else, so it's solid while typing or moving.
While the terminal says Cellix's window is behind another it stays shown and nothing wakes for
it (VS Code hides an unfocused editor's caret; a window beside the one typed in still says
where it is). Settings › Editor's Cursor blinking (`cursor_blink`, on unless set false, kept in
`~/.config/cellix/settings.json` like the other picks and read again as the window comes
back) turns it off. Inside Claude Code's pane nothing blinks, as nothing turns there: each half
would be its row's picture crossing again.

A terminal pane starts with a blinking block (`dock::term_config`), and its program asks for a
steady cursor as it would in any terminal, with DECSCUSR 2, 4 or 6 or `CSI ? 12 l`, which is
kept; DECSCUSR 0 is back to blinking. Claude Code hides the terminal's cursor and draws its own,
so there's nothing of it to blink.

What it costs. On cells the terminal blinks its own cursor: it's told the cursor's shape and
whether it blinks (DECSCUSR) once, as they change, a bar for a caret and a terminal pane's
program's own shape there, so a blink is no wake and no byte of Cellix's, and leaving gives the
terminal its own cursor back (`CSI 0 SP q`). So a terminal pane's cursor on cells is the
terminal's own cursor at its cell, where it was the cell inverted; one something was drawn over
since, as a tip or a menu, is left as that drew it (`App::finish_caret`). On the pixel tiers the
loop takes the frame shown to the blink's other half, as a spinner's step is taken, with nothing
laid out (`Grid::blink_to`): the caret comes and goes, and a terminal's cursor's cell shows its
own look. A tile is a hash of its row, so once both halves of the row are in the terminal a
blink sends no picture, only the row's placement moved from one tile to the other: 92 bytes in
a window of 100 by 26, about 160 in one of 170 by 46.
The tick is half a second too, so it runs at each half of the blink and not on its own time as
well (`Pace::tick_may_come`), and a window with a caret wakes twice a second as one without
does: run apart, they woke it 4.2 times a second, the tick a moment after each blink.
`a_blinking_caret_costs_a_placement_and_no_wake_of_its_own` holds it to that with the real
binary in the tour's terminal: in front, two presents a second sent, a placement's bytes and no
tile, at no more than 2.05 wakes a second (measured 2.00); behind another window, no byte at
the tick's 2 (1.91).
`harness/x perf` (release builds, a page open in a window of 170 by 46, 2 rounds of 10 s)
against 0.12.0, which has no blink:

| Idle | Window | CPU | Bytes a second | Presents sent a second | Wakes a second | Tiles |
|---|---|---|---|---|---|---|
| 0.12.0 | in front | 0.2 % | 0 | 0 | 2.0 | 0 |
| Blinking | in front | 0.25 % | 328 | 2 | 2.05 | 0 |
| 0.12.0 | behind | 0.2 % | 0 | 0 | 2.0 | 0 |
| Blinking | behind | 0.2 % | 0 | 0 | 1.95 | 0 |

The tour and the harness's other pictures hold the caret still (`CELLIX_CURSOR_BLINK=0`), so a
picture never catches it away; Settings still says Cursor blinking is on there.

### Counting what the loop does

`slow-frames.log` notes frames slow enough to feel and nothing else, which is blind to a busy
core made of many cheap frames. `CELLIX_PROF=1` (or a path) writes a line a second of what the
main loop did: how often it woke, the frames it drew and why (input, a session on screen
printing, the tick, something else coming back, a resize, a glide arriving, sessions out of
sight), the presents and how many of them sent anything, tiles sent, rows rasterized, bytes
written, and the average and longest time in each phase. It's off unless asked, and off it's
an `Option` that's `None`; the bytes are counted always, since that's an addition a write.

`harness/x perf` builds a release binary and runs it, and the last release (Homebrew's, or
`PERF_BASELINE`), in a headless terminal answered as Ghostty answers, with a throwaway home
and project. Three cases: `idle` (a file open, nothing happening), `visible` (a shell in the
side pane printing a line in place 30 times a second) and `hidden` (four shells in tabs
behind the one in front, 60 times a second each). Each warms up for 3 seconds and is measured
for 10, in two rounds of swapped order; a writer that printed much less than it should fails
the run, so back-pressure can't pass for a saving. It runs through the guard, so nothing else
of the guard's runs meanwhile, and isn't part of `check`.

#### What a person waits for, with four agents writing

The counters say what the loop does; they don't say what a person feels. `PERF_CASES=paper,
todos-many,todos-history` measures input to visible response with four shells in the side pane's
tabs printing a line each 60 times a second (`h1`–`h4`), a gate that fires their deadlines, and
`CELLIX_PTY_TRACE` naming what each stage did with their output. A response is timed from the
event's write to the first frame after it whose checked change shows on screen, so a frame that
would have drawn the same thing doesn't count; the run records p50, p95, p99 and the worst, and
a round whose p95 is over 50 ms fails, as the plan's acceptance asks, while still reporting the
figures. Every round also checks each writer delivered at least 70% of what its deadline asked
(the acceptance's bounded queue): a writer short of it fails the run rather than pass a saving
bought by starving it.

The fixtures are the plan's: `paper` is a Markdown page long enough to scroll, with a passage and
a table; `todos-many` is a 5,000-item list; `todos-history` is eight items under 50,000 events,
with an agent's edit appended between each trial as a person opens an item. The to-do cases open
an item and close it; the paper case types a letter into a passage and backspaces it, selects six
cells of it, and scrolls a wheel notch and back.

A painted page's words aren't all in cells, so with `CELLIX_SCREEN_TEXT` set the terminal also
writes each painted text run as `left\tmiddle\twords` in cells (`screen.txt.paint`); the harness
finds a passage there and clicks it. Without that, a page's click placed from the cells landed at
the page's start, on the wrong row. The paper case's typing check compares the painted words
before and after, since the writers keep changing the cells.

Measured on this machine (32–46 frames a second under the writers, load average 1.4–3.5, one
guarded job at a time), 25 trials a round, two rounds: typing into the paper 26–38 ms p95,
selecting a passage 43–59 ms, scrolling the page 45–63 ms; opening a to-do in the 5,000-item
list 41–70 ms, and in the eight-item list backed by 50,000 events 45–63 ms. p99s were 29–79 ms
and the worst stall 80 ms. The writer gate passed every round at 99–100% of what was due. Which
round lands under 50 ms follows the machine's load as much as the code: the same build measured
41–51 ms on the to-do fixtures in a quieter run, and this machine is shared. The release before
this work (`0.17.0`) opened the 5,000-item list at 109–129 ms p95 here, and the paper case
couldn't run at all.

Measured with these counters, in the headless terminal at 170 by 46 on the pixel tier, a
second each (before: the 0.10.2 code, release build; after: the debug build of this work, so
its CPU isn't comparable and isn't given; one round of 6 s each):

| Case | Wakes | Frames drawn | Frames that sent anything | Bytes sent |
|---|---|---|---|---|
| Idle, before | 20 | 2 | 2 | 44 |
| Idle, after | 20 | 0.5, the heartbeat | 0 | 0 |
| Idle, waking only for what's due (0.11.0) | 2, the tick | 0.5, the heartbeat | 0 | 0 |
| Shell on screen at 30 Hz, before | 103 | 31.5 | 31.5 | 265,000 |
| Shell on screen at 30 Hz, after | 34 | 27 | 27 | 268,000 |
| Four tabs behind at 60 Hz, before | 100 | 98 | 98 | 2,200 |
| Four tabs behind at 60 Hz, after | 35 | 2 | 0.2 | 1,000, the tabs' spinners |
| 40 keys typed into a shell, before | 96 | 2.3 a key | 2.3 a key | |
| 40 keys typed into a shell, after | 26 | 2 a key | 1 a key | |

The key's own frame now sends nothing, since nothing on screen changed until the echo, which
draws as soon as it comes. The release builds' CPU against the last release is for
`harness/x perf` when nothing else is building.

### An idle window

An idle Cellix laid the window out and sent the terminal a synchronized update with nothing in
it twice a second, at each tick: a packet each over SSH, waking tmux and the terminal. The
tick now compares marks of what it can change on screen with no key, click or answer saying so
(`App::tick_mark`: the message, files read again or saved, what waits in the inbox, agents found
or gone, how full a session's context is, a picture read, a hover) with those of the frame last
drawn, and draws only when they differ. What the marks can't name, and what tells the time
("2 min ago"), the tick's heartbeat lays out every two seconds, as often as the disk is looked
at (`pace.rs`). And a present with nothing different writes nothing at all, on pixels and on
cells, so a heartbeat over an unchanged window sends no byte. A caret blinking on the pixel
tiers is the one thing an idle window in front sends: its row's placement each half second, at
the tick's wakes ("The caret blinks"); behind another window, nothing.

### Tiles as files, where Ghostty is on this machine

Inline, each new tile is compressed, base64-encoded and written in 4096-byte pieces, and the
terminal undoes all three. Where Cellix and Ghostty are on the same machine, a tile goes as a
temporary file instead (the Kitty protocol's `t=t`, as herdr does for local Ghostty): Cellix
writes the tile's raw pixels to a file and writes only its name, and Ghostty reads the file
and deletes it. A tile costs a couple of hundred bytes on the wire whatever its size, and
neither side compresses anything, since the file is read from memory. That's what makes the
frames full of new tiles cheap: the first paint, a resize, dragging the side pane's edge here,
a theme change. In the headless terminal a first paint was 233 KB inline and 13 KB as files
at 1080p, and 710 KB and 25 KB at 4K, the pictures the same byte for byte; PROGRESS's entry
has the rest.

**When.** Only where `TERM_PROGRAM` is `ghostty`, on Unix, with none of `SSH_CONNECTION`,
`SSH_CLIENT`, `SSH_TTY`, `TMUX`, `STY`, `ZELLIJ`, `CLAUDECODE` or `CELLIX_MOD` set (set at
all, even empty), and only on the direct tier: never over SSH, inside tmux or Zellij, in
Claude Code's pane, on placeholders or on cells. Then one more question goes with the start-up
ones, before device attributes: a 1 by 1 picture in a file, queried (`a=q,t=t`). Tiles go as
files only if the terminal answers OK and the file is gone (within 100 ms of the answer, which
Ghostty doesn't need). Otherwise they go inline for the run. Later, a file that can't be
written, or one the terminal hasn't taken within 10 seconds, turns files off for the rest of
the run; a tile past a cap goes inline. `CELLIX_TILE_FILES=0` turns it off.

**Where, and why it's safe.** The files hold the screen's pixels, the code under review, so
nobody but the user may read them, and nothing may be tricked into writing somewhere else.

- The temp folder is the user's own: `TMPDIR` where that's a folder of theirs that nobody
  else can write to, as macOS gives each user under `/var/folders`, or else `/tmp`. Ghostty
  takes a temporary file only from `/tmp`, `/dev/shm`, `/private/tmp` on macOS and its own
  `TMPDIR`, judged by the path of the file it opened, and only with `tty-graphics-protocol` in
  that path. Started inside Ghostty, Cellix has its `TMPDIR`. One that differs fails the probe,
  and tiles stay inline.
- In it, `cellix-tiles-<uid>` is made 0700 if it isn't there, then opened with `O_NOFOLLOW`
  and `O_DIRECTORY`, and used only if it is a folder of the effective user's with mode exactly
  0700. A link planted in its place, or a folder someone else made, means tiles go inline,
  never a write elsewhere. In `/tmp` its sticky bit stops anyone else renaming or removing it.
- Each run makes a folder of its own in that, `session-` and 128 random bits, freshly (making
  one fails where the name is taken, and another name is tried), 0700, checked the same way,
  and holds an `flock` on it while it runs.
- Each tile is `tty-graphics-protocol-` and 64 random bits, created with `O_EXCL` and
  `O_NOFOLLOW`, 0600, and written whole and closed before the frame that names it is written.
  Nothing is overwritten, and nothing is written outside the run's folder. Cellix never reads
  one back.
- Caps: at most 1,024 files and 64 MiB waiting for the terminal, and 16 MiB a tile. herdr's
  are 8 files, 64 MiB and 16 MiB for whole images; Cellix sends a tile a row, a few hundred
  for a first paint at 4K, which is about 25 MB of raw pixels. Past a cap, a tile goes inline.
  At most 16 runs' folders, live or left behind, or tiles go inline, so runs that crash one
  after another can't fill the disk.
- A file counts as taken only when it isn't there (an I/O or permission error doesn't count),
  and they're looked at oldest first, since the terminal reads them in the order it's told.
- Ghostty deletes each file it reads. At the end of a run Cellix removes what's left and its
  folder, never recursively; a stop the loop can't see to clears the folder as it clears a
  workspace's socket. At the next start, the folders of runs that ended without clearing up
  are cleared: those no run holds the lock of and that are a minute old (a terminal may still
  be reading what a run that just ended left), and only if all they hold are the user's plain
  files with a tile's name and one link. Anything else, and the folder is left as it is.

### Output out of sight

A session in a tab behind another, or in a workspace not in front, prints as much as the one
on screen, and every look at the sessions that found any of it drew a whole frame and kept the
loop at its quick pace: four tabs printing behind the one in front drew a hundred frames a
second that showed nothing new. What a session out of sight prints is still parsed as it comes,
but it draws nothing then (`Dock::poll` says what changed on screen apart from what changed
behind it, and `Workspaces::poll` counts everything in a workspace not in front as behind).
What's drawn from it, its tab's mark and name and the workspace's tile, is brought up to date
at the next tick, so it's at most half a second behind; a session ending, which closes its tab,
draws at once.

### What wakes the loop

The loop waited for keys only, so a session's output was seen at the wait's end: every 8 ms
while anything was lively, 40 ms after that, which kept it waking a hundred times a second
with a shell at its prompt, and a key's echo often came a frame after the key's own. Where
the terminal is standard input (Unix), the loop waits on it and on a pipe of its own, which a
session's reader pokes as output comes (`wake.rs`): output on screen is drawn as it comes,
at most once every 16 ms, except a key's echo, which for 32 ms after the key draws at once (up
to 16 frames). A session out of sight doesn't poke unless what it has printed is piling up.
A reader's queue holds 64 reads, about half a megabyte; a program printing faster than that
is taken in waits, rather than Cellix's memory growing.

Nothing wakes the loop on a timer of its own: an idle window wakes only when something is due,
as herdr has it. It used to wake every 50 ms in case a language server or a thread had
answered, about twenty times a second with nothing to do. Now everything that answers pokes the
same pipe: every thread that hands the loop a result (`wake::channel`, whose sender pokes as it
sends and as it goes), the language servers' and highlighting's threads (`cellix_lang::wake_with`),
the agents' socket and the IDE's (`cellix_agent::wake_with`), a session's end, a stop, and a
resize, whose signal pokes it beside crossterm's own (`signal-hook-registry`). The look at the
disk every two seconds pokes only when it saw something the last look didn't. The wait then
ends at the soonest of the tick, a spinner's step, the caret's next half on the pixel tiers
(with which the tick then comes, "The caret blinks"), a frame of output waiting, a program's
synchronized update running out, and the terminal asked its cell's size once the window
settles, rounded up to the millisecond so it never ends just before what it waits for. What is
timed from a moment just past and checked as the loop goes round (a question for an agent
once it's been quiet, a spell check once typing pauses, the hint over a wide page, an agent's
call under way, a notification waiting for its gap) has `App::soon` say so, and the loop looks
every 50 ms while it does. Idle, it wakes twice a second, for the tick, where it woke 21 times.
A session out of sight is taken in at those wakes, or sooner once it has half filled its room. On Windows the
console's input isn't a descriptor to wait on beside a pipe, so the loop there still looks at
the sessions every 8 ms while they're lively and 40 ms after.

### Plain consoles

A cell terminal supplies its own font and line height. The selected tab uses bold accent
text so that the terminal leaves the padding blank. A button carries its fill in its
cells. The side pane spells out its actions when there is room and uses short marks
in a split. Actions share their measured spans with the mouse and tooltips.

Console controls use a basic monospaced repertoire. Text in files and terminal programs
keeps its original characters. The console tour captures the actual ANSI output through
a terminal emulator and checks character coverage against an unpatched monospaced font.
Each cell picture has a font coverage report and its own spacing baseline.

### No GPU renderer

Output would have to be read back to the CPU before it could be sent to the terminal, one
line rasterizes in under a millisecond on the CPU, and a remote host often has no GPU at
all. The on-screen GPU work is done by the user's terminal in every case. Looks come from
the paint layer, not from where pixels are computed.

### Observed behaviour by environment

Static page of the real editor, checked by screenshot in Ghostty 1.4.0 on macOS with
`harness/visual.sh`, 2026-11-01.

| Environment | Method in use | Result |
|---|---|---|
| Ghostty alone | Direct placement | Works |
| tmux 3.8, `allow-passthrough on` | Unicode placeholders | Works, no visible seams |
| Zellij 0.45.1 | Direct placement | Works |

In the spike, direct placement failed under tmux (all tiles on one row) and placeholders
rendered nothing under Zellij, which is why the method is chosen per environment:

| Tier | Used when | Method |
|---|---|---|
| Pixels, direct | Terminal or Zellij answers the Kitty graphics query | `a=p` placements |
| Pixels, placeholder | tmux with `allow-passthrough on` and a Kitty-graphics client | Passthrough transmit, U+10EEEE cells |
| Cells | Anything else, or no known cell size | Styled text cells |

Cells are a full tier, not an error state: every feature must work there. This is
what guarantees tmux and Zellij always work. Pixels are the upgrade.

Detection sends `CSI 16t`, `a=q` and device attributes, and checks `$TMUX` and `$ZELLIJ`. In
Ghostty on this machine it also asks whether a tile can go as a file (see Tiles as files). The background colour
(`OSC 11`) decides light or dark, and is asked again each time the window regains focus, since a
terminal follows the system's appearance. tmux answers that question from what it learned when
the client attached and keeps the terminal's own answer to a passthrough question to itself, but
the passthrough question is how it learns the new colour, so inside tmux Cellix asks past it
first, waits for the cell size answered after it, then asks tmux.
tmux swallows the replies, so under tmux Cellix asks tmux for the client terminal name and
`allow-passthrough`. `CELLIX_TIER` can force a tier. `CSI 16t` is preferred for cell size
because the window size call was not reliable under Zellij at startup. Window size is
polled as well as signalled, because a resize during font loading is otherwise lost.

**No press as the window changes.** Where the mouse is reported in pixels, a press is turned into a
cell by the cells' size, and after a resize that's asked only once the window has held still for
200 ms. Till then the terminal may already show other cells, and Deny pressed where it then is was
Always Allow Here by the old size. So from the moment the window's numbers change, or its resize is
signalled though they're the same, a press is refused, and said once. The window is looked at again
before a read with a button in it is taken: the press can come before the word. It's first looked
at before anything of it is measured, and a grid laid out for another size counts too, so a change
while the workspaces are opened is one. Only a frame painted since the size was settled, and
acknowledged, ends it, so one is painted though the size came out equal. The size is what the
terminal says. Where it has said nothing after 250 ms the window's pixels over its cells are laid
out by, and where there are no pixels either, or a multiplexer told it as Cellix started and isn't
asked, it stays as it was. A second change starts it again. Keys, the wheel and the pointer's
passing go on.

The question (`asked.rs`) is `CSI 16t` with `CSI c` behind it, and nothing waits for it: the loop
reads the answer with the keys. A size doesn't say which question it answers, but a terminal answers
in order. In one that said both so as Cellix started, and with no multiplexer between, each size
with the attributes behind it closes the oldest question that's out, and a change is asked about as
it's due, whatever is out. Only once all are closed is the window settled; the guess before that is
shown and can't be pressed. A question that isn't closed within a second, or within 250 ms of its
size, two sizes in a row, or attributes with no size before them, end that for the window's life, in
one place: from then on `CSI 16t` is sent alone, one at a time, and each has its whole 250 ms, as
nothing tells a late answer from the next one's. If the last question then has no size, it's asked
once more, for no press to go by a guess that can still be put right. So no change costs a press
more than 1.25 s from when it's due, and that only after an answer was lost. An answer cut after its
ESC comes as keys, and `Replies` holds those as long as the question is out, puts it together and
tells it as the fork does. A size said since the last change is kept apart from the questions, so a
lost answer never has a guess laid over it. The 1.25 s hold where the input is clear and the loop
goes round: inside a paste or a clipboard's message nothing is asked, so either can put the
question off for as long as it lasts.

It's asked seldom: once the window's size has changed and held still for 200 ms, and once more
where an answer took over a second, once in a window's life. The colour is asked as the window
comes back to the front, one question at a time. Nothing is asked on a clock, nor for a key, the
wheel, a click or a drag. Those wait for no answer, with one exception: an Esc may be an answer's
first byte, so while one is out it's held, 250 ms from the question or 100 ms from the Esc if that's
later, and whatever comes behind it waits with it, for them to come in order. Two things hold
whatever comes. Nothing is overtaken by what was read after it. And nothing waits past its first
deadline: with something behind it, that's fixed, and only while there's nothing does each further
byte of what may be an answer give it another 100 ms. An answer that begins meanwhile changes
neither. An ESC in the midst of one is a key by its deadline, unless the answer had said all by then
(a colour with its parts, or a graphics answer's `OK`): then it's the end's, never a key, nothing waits
behind it, and a `\` right after it within 2 s belongs to it. What was read before an
Esc doesn't wait for it, and a frame drawn meanwhile isn't taken for one that Esc was pressed on.

One answer can come inside another that was cut, and so can a key or the mouse. Once a colour's or a
graphics answer's body has begun it's an answer for certain, and nothing that comes inside it ends
it: another answer is read apart, a sequence that turns out to be typed goes on whole to where the
keys go, and the mouse goes past at once, so no rest of an answer is typed into the field a click
has just opened. The crossterm fork says which keys it had held for a report that was none
(`NO_REPORT`), and gives the second ESC of two read at once as well (`SECOND`), since the first can
be the end of an answer: Cellix leaves it out where both are one press. An answer whose end is lost
would have all that's typed, so it has 2 s from its body's first byte, which nothing renews. Then
only what's there to read already is looked through for its end, as a loop that was busy finds a
whole answer late; without one all of that is input, in order. The loop, and Desktop's folder
picker, wake for it.

A size said or guessed can give the window another grid, where Cellix's cells aren't the
terminal's. The grid is laid out in the step that takes the size, before anything is painted, so
that's never taken for a window that changed: only what comes from outside is. What's under a press
may have moved all the same, also where a cell is as large as before and only the number of rows,
the type's size or the foot changed. So whenever another size is taken, drags are let go of and no
press is taken till a frame painted since is acknowledged, with no question and no wait besides. A
change from outside that isn't settled yet stays open through it.

A drag ends as that begins, in whichever workspace had its press: what it carries, a file, a tab,
an edge, would land by the old size, a file with another agent. Its release still comes, at the
last place taken, so a program that has the press isn't left with it, unless that place is now on
the workspaces' bar or another workspace has come to the front (#323). A server is told by its
`Resize` said again, unchanged: at any from a terminal's window it lets go of that view's drags,
and only that view's. A Desktop's says its panes' sizes, also as its own divider is dragged, and
lets go of nothing. A server older than 0.41.3 lets go of nothing either, and a release at the last
place, or at its own once the size is known, would give the file to the agent there. It gets the
release where the press began, however long the button is held, where a file goes to no agent and a
tab stays. Three things still act there with such a server: a picture's edge writes the width it
has, to the nearest 5%; a program in the side pane sees a click where it was pressed; and where the
window's columns changed, an agent may have come to stand where the file was picked up, as with the
side pane at the left and the window widened, and is given its name. Restarting the server ends all
three.

What begins `ESC [ ?` is held only while it can be one of the terminal's reports, and for 250 ms
at most from the `?`: at the first byte that can't belong to one, or once that time is up, it's
keys, and what follows is read afresh. crossterm held everything behind it till a `c` or a `u` came,
so a report nobody had asked for, as of the system going dark where a program before Cellix had
left those notices on, left the window deaf to keys and mouse. That report and a mode's are dropped.

The answers come on the input the keys come on, and one that comes after its wait (250 ms,
three times that past tmux) has run out, over a slow link or on a loaded machine, is read by
the loop. crossterm makes keys of what it doesn't know, so a late background answer was typed
into the open file as `11;rgb:1010/1111/1414`. A late cell size isn't dropped but used: the
crossterm fork hands a whole `CSI 6 ; h ; w t` over as `Event::CellSize`, and the loop takes it
as an answer in time, before the input read with it, so after a resize over a slow link a press
in pixels lands by the size the terminal said, not by the window's pixels over its rows, two or
three pixels too tall a row. Everything the loop reads goes through
`cellix_term::Replies` first, before the clipboard's reader, which knows the shape of every
answer the questions bring (the background's, the cell size, the modes' reports, the graphics',
device attributes, past tmux or not) and drops it wherever it arrives: whole, in pieces across
reads, after a lone Esc where a read ended on an answer's ESC, or as the rest of one whose start
a wait read, which the wait says (`replies::owed`). What may start an answer is held until it's
clear, and goes on as it was if it isn't one: for ten seconds after a wait runs out an Esc,
Alt+] or Alt+_ alone waits up to 100 ms for an answer's rest, and otherwise not at all, except
where paste events are on, where it always waited that long for a clipboard message's rest. A late
background answer still sets the colour, and a wait takes the last colour and cell size it read,
since one before may be an earlier question's.

### Known rendering problems

- The placeholder seams from the spike are gone at the screenshot's zoom. The spike
  guessed the cell size and Cellix rasterizes at the exact size, which is the likely
  cause, but this has not been checked at other font sizes.
- Pixel tiers use the code font from Appearance. The cell tier uses the font of
  the terminal hosting Cellix.
- A tmux tile stream costs more than direct placement, because each cell is written
  as a placeholder. This has not been measured.

## Not yet proven

These decide whether pixels stay the default:

1. Live scrolling in Ghostty, tmux and Zellij. Real use in Ghostty showed text overlapping,
   because a placement belongs to its image and a new image doesn't replace it. That is
   fixed and modelled in a test, but smoothness and the fix itself need checking live.
2. Pixel tiers through tmux and Zellij with split panes, pane switching, resizing and
   detach. `harness/x mux` covers tmux splits, resizes and window switches, but with no
   client attached, so on the cell tier. Zellij has no automated test yet.
3. A real SSH session on a slow link.
4. Other terminals: Kitty, WezTerm, iTerm2, and whether Zellij behaves the same on them.
5. Pixel mouse reporting (mode 1016) through Zellij.
6. Rows of Cellix's own, taller than the terminal's line, which the look picked on 16 November
   2026 rests on: a row of about 26 pt for 13 pt words, whatever the terminal's line is, with
   no setting of the terminal's touched. Settings' Row height chooses it (see Row height),
   on the direct tier where the terminal reports the mouse in pixels, and nowhere else: under
   tmux, in Claude Code's pane and on cells a row stays a line. The grid has as
   many rows as fit the window's pixels. A row's tile is placed at its own size on the line
   its row starts in, `Y=` pixels into it, and the last row's runs on over what the lines
   leave under it. Words, icons, the caret and any shape shorter than a row keep the size
   they have on the terminal's own line and stand in the middle of the taller row, so the row
   is air round them; a terminal's box-drawing is drawn to the row's whole height, so its
   lines still meet. A press is so many rows down by its pixels. Nothing glides: the glide
   counts in lines. Proven by tests, by the real binary in the headless terminal (presses,
   typing, the wheel) and by one capture of a real Ghostty. Not yet: a person's hand on it in
   Ghostty and kitty, and over SSH; the glide; pictures and PDF pages on a taller row; and
   every one-row rule in `measures.rs` looked at again on one.

If 1 or 2 fail, cells become the default in that environment.

## What each client can offer

`cellix_components::support` declares a row for each feature and maps every
`Command` to a row. A new command has to choose one. Menus, the pane toolbar,
the palette and Settings use the current view's row before they check the open
file, installed programs or other workspace state. This matters when a cell
terminal and Desktop are looking at the same workspace.

| Feature | Desktop | Pixel terminal | Cell terminal |
|---|---|---|---|
| Other commands, including editing, review, agents and shells | Shared | Shared | Shared |
| Switch or open workspaces | Desktop workspace list | Shared | Shared |
| Browser pane and agent page actions | Native browser when advertised | terminal-browser | Unavailable |
| Browser setup | Built in when advertised | Install from Settings or the pane | No installer |
| Open a page or link | Native for web addresses, otherwise external | Pane or external | System browser |
| Interface size and file zoom | Shared | Shared | Terminal zoom |
| Row height | Shared | When the terminal supports custom rows | Terminal line spacing |
| Smooth scrolling | Client rendering | Pixel scrolling | Whole lines |
| Pictures and PDF pages | Shared | Shared | Image details or PDF text |
| Copy, cut and paste | Native clipboard | Terminal clipboard | Terminal clipboard |

A Desktop connection without a native browser uses the system browser too.
A configured external opener takes precedence where it can run. A saved
terminal-browser path cannot enable a pane on a cell terminal. Settings
explains the alternative there, as do the zoom keys and the Web button
when there is no link under the cursor.

## Paint layer

Cells alone read as an ASCII drawing, even as pixels. So the grid stays the source of truth
for layout, hit-testing and the cell tier, and a list of paint items sits above it for the
pixel tiers: proportional text, rounded panels, hairlines, shadows, icons and a thin caret.
Paint positions are in 64ths of a cell, so they can sit between cells. A row's tile hashes
the paint that touches it, so caching and reuse work as before. Cell text marked `painted`
is skipped on pixel tiers and kept for the cell tier and tests.

Cellix embeds Inter, JetBrainsMono Nerd Font and Twemoji. Desktop draws text on
the computer displaying the workspace, including when the server is over SSH.
A pixel terminal running inside SSH draws on the host running the terminal client.
Inter is set with its contextual alternates off, so what it shows of code and of what people
and agents wrote is quoted as written: they drew "->" as "→", and a hunk's header and Search's
results misquoted a function's signature (0.11.0's final review). A row of a list too long for
it, Review's Compare-with or a Search result, is cut with a "…" clear of its band, never
through a letter at the list's edge.

A floating layer, a menu or a tip, covers the words and icons of Cellix's own furniture whole
or clears them by 8 px (0.39's review, #157). It is told once, for every layer, by
`Grid::layer_hazards` and `Grid::foot_ink`: a menu that has just opened slides by whole columns,
at most three either way, to the first place that cuts or touches no label, icon, button, tab,
heading or row (`App::settle_menu`), and stays where it opened where none does; a tip's box grows
down to take in a heading row its foot would touch, with its words centred in the taller box, and
slides along, over its control's middle, or widens, to clear or take in a name its edge would cut.
It does not hold for text a person scrolls (a terminal, code, a page, a transcript): that is a
surface a menu floats over, as in VS Code. Over dense text no place is free, so a menu would jump
about and end far from the press, which is worse than a word cut under it. Such text is cells
or one long run, and the rule counts only short runs of words, so it never moves a menu for it.

Text is measured with the same fonts the rasterizer draws, through the `Measure` trait, so
carets and wrapping use real glyph positions. The cell tier measures one column per
character. Where the terminal offers mode 1016 the mouse reports pixels, because a cell
can hold two thin letters.

An emoji in painted text is drawn in the machine's emoji font, in its own colours: a line's
mask keeps the colour of each pixel that has one (told from text by drawing the line in white
and again in black: what changes is text). It's set as a run of its own in that font, because
Inter holds a plain heart and a plain smiling face and would draw those. The measure sets it in
the same font, which it finds once for the process and loads by itself beside the built-in ones,
so a caret after an emoji is where the emoji ends. The cell tier measures by what reads as one
letter, so an emoji of several code points is its two columns once.

Which font that is: the machine's own (Apple Color Emoji, Noto Color Emoji, Segoe UI Emoji), so
emoji look as they do in its other programs, when it has one this rasterizer draws in colour,
which is tried, since a newer Noto is in a format it can't read; and otherwise Twemoji, which is
in the binary (Mozilla's COLR build, 1.5 MB, vector, Emoji 14.0), so a server reached over SSH
shows emoji too. `CELLIX_EMOJI=built-in` keeps to Twemoji everywhere. Noto's bitmap font draws
as well and is current, but is 10.7 MB, a third of the download; the user chose Twemoji.

Paint can be kept to a band of rows (`Grid::keep_to_rows`): on any other row it isn't drawn, and
a row's tile doesn't hash it. A list scrolled in a pane paints its cards whole, and the part of
one past the pane's foot was landing on the status bar. The Comments pane keeps all it paints to
its own rows; rows are what tiles are made of, so a band of rows is an exact cut.

Tiles are whole rows, so one region can't scroll by itself. For a wheel notch on the direct
tier, a layer of region tiles goes above the row tiles, moves by pixel offsets, and is
removed in the same synchronized frame as the final page. Nothing in the row pipeline
changes, and tiles move by reference, so a frame is only placements. tmux can't place
between cells, so it keeps jumping by lines.

## Pages

A page keeps to a reading width: its text is set to at most 88 columns, about 140 characters
a line in the interface font and 88 on cells, and in a pane wider than that it stands in the
middle. Only text keeps to it. A table or block of code wider than the text widens the page
around itself, as far as the pane has room between its margins, by as many columns either side
of the text's middle, so it stays on the column the page is read down and the pane's margins
stay even; set from where the text starts, it would hang off one side of a page in the middle.
A table wraps its cells only once its words don't fit across that room, and none of its
columns is wider than the text, so a cell of prose wraps at the reading width as a paragraph
does rather than run across the pane (the ui-expert's review: a 191-character line in a cell).
A table that fits in the text's width is set as before. Its ◆ and change bar stand in the margin beside its own
left edge. What's still wider (a table with too many columns, a long line of code) moves
sideways inside that room. Until 3 December 2026 tables wrapped to the text's width and code
ended with it, and anything wider moved sideways even in a pane with room to spare; the user
asked that "the doc width can grow up to the available width and after that tables can get
horizontal scroll". A letter that would be cut in half at its edge is left out, as are
all of a table's cell's words once either edge cuts them, its box and fill kept: "col06" showed
as "l06" at the left, and "cc" and "1.1" at the right (0.12.0's release review). A misspelt word in
a table's cell has its dots up under its words' tails, inside the cell, where at the row's foot
they lay on the cell's line.
The middle is that of the columns the page has: the pane's, less its minimap's when one is
showing, and a column of air before the map, so a long page or a line of code isn't pushed
against it (#126). A page is laid out before that's
decided, so its first frame is where it stays. A pane no wider than the page sets it as
before, from its own margin, with blocks running into the right margin. A sheet of data (CSV, TSV) keeps the whole pane,
since it's read across. `reading_width: false`, or Reading width under Settings, Editor, lets
every page run the width of its pane, as all pages did from 1 to 10 November 2026 by the
user's choice then; the user chose the reading width after a day in a wide window. A line
break inside a paragraph shows as a space that keeps the newline's source position, so a
hard-wrapped file fills the page and saves unchanged. On a page, arrows and Home and End move by what's shown.

A page selects as any document does, with one selection, the editor's: a drag, a double click for
a word, a third for the line, Shift with the arrows, and a click that sets where a selection starts
and a Shift+click that ends it there, across headings, lists, quotes, tables, code and formulas,
however far the page has been scrolled in between (the user's ask, 18 November 2026: "scan it
through"). A drag covers more than the screen too ("or selecting text with scroll support"): held
past the text's top or bottom edge, onto the tabs or the bar at the foot, the text scrolls that way
and the selection takes in what comes onto the edge row under the pointer, at 8 rows a second just
past the edge and 16 more for each row further, as browsers grow it with the distance, the end
kept in view where the edge row is empty and the text after it is further on; it stops when the
pointer comes back over the text or lets go. Only while it's held there does `App::soon`
have the loop look every 50 ms, so nothing is timed otherwise. The wheel turned with the button
held scrolls, and the selection follows to what's under the pointer then. Until then a drag past
the foot scrolled only as far as the pointer moved, one past the top not at all, and the wheel left
the selection where it was. Another Shift+click moves the end and keeps the start, and one after a drag or a double
click keeps that selection's start. A Shift+click is about the selection wherever it lands, so it
ticks no box, folds nothing, opens no included file and isn't counted towards a double click; a
plain click on those still does what it did. An end on a formula or a picture, by a drag or a
Shift+click, takes in the whole of it, so it stays drawn and selected rather than opening to half its
source; one already open is text like any other. One inside a selection reads as taken in: a
formula's ink stands on the selection's colour, with half a column and 7 px of it round the ink as
a word's letters have, and a picture of its own colours lies under a see-through wash of it, as a
browser shows one. A selection is drawn as a browser or VS Code's Markdown preview draws one, a
shape that reads as one: each line of it is one stretch the height of its row, so a paragraph's
lines touch, painted over inline code's and a highlighter's grounds and under the words; a list's
bullet or number, a task's box, a section's number and a citation's brackets are inside it where
the selection runs through them, and an equation's number goes with its picture; a table's cells
taken whole are filled from line to line, under the table's lines, which still say it's a table.
Until 0.11.0's review it was a band for each run of one look, 38 px of a 50 px row, so it had a
seam at every change of look, holes where code and highlights kept their grounds, a gap under every
line, the markers and numbers left out and a table selected word by word. The status bar counts the
words selected in a paper as it counts the paper's, without its commands. The selection gets Comment
and Ask Agent as a dragged one does, by the rule below, and its comment quotes its first line and
hears all of it. Code in the source view, notebooks, data, plans and transcripts are the same
editor, so they select the same way. Ghostty and xterm keep a Shift+click for their own selection
unless the program asks for it, so Cellix asks as it starts (XTSHIFTESCAPE, `CSI > 1 s`) and hands
it back as it ends; until it did, a Shift+click on a page selected the terminal's cells instead.
Inside tmux, the outer terminal isn't asked, and Claude Code's pane passes no Shift with a click.

### Companion

A press on words a comment is about lights that comment's card in the Comments pane, with
the accent's edge, and scrolls the pane to it; a press on other words puts the light out. A
pane open on another tab turns to Comments for it, the tab it was on staying in the row (the
user's ask, 14 November 2026: until then the card was lit behind whatever was in front, where
nobody saw it). That's only for a press that puts the caret in those words, not one on the
scrollbar or a checkbox while the caret is already there. A pane that's shut stays shut, since
the pane holds what was opened and a press in the text isn't a press on the pane. So with the pane
shut, resting the pointer on commented words shows their comment on a card, made as a menu is
(raised, half a row of air over its first words and under its last, two columns in): who made it
and its kind, quietly; its words, three rows at most; the last answer, its verdict on a chip and
its author in bold, as the pane's card has them, two rows at most; and under a rule, how many answers and "Open in
Comments" in the accent. A press on the card opens the pane on that comment as a click on its card
in the pane does: its words selected, its card lit and in view, the keyboard in the file. The card
stands on whole rows of its own under the words, its words starting where theirs do, or over them
where there's no room under; never on them. Where a row has air the panel stands down into the
next row's air over its words, up to 8 px, clear of the words' tint, and what whole rows leave over
goes to the room round its rule, as a menu's goes to its rules. It goes
when the pointer leaves the words and the card, and at a press anywhere else, the wheel or a key.
It's for words a comment tints, which pages show; code marks a commented line in its gutter
instead, and has no card (`app/glance.rs`). Next Comment
and Previous Comment, in the palette with no key of their own as VS Code's Next Comment Thread
has none, go through the file's comments in the order their words stand in, round at the ends:
each opens the pane on its comment, selects its words and lights its card, and the status bar
says "Comment 2 of 7". A press on a line's ◆, in the gutter or a page's margin, does the same
for that line's comment (presses there only folded). Check My Review is in the palette too. It goes the other way too: a click on a card goes to its
words, selects them so they're plain to see, lights the card, and leaves the keyboard in the
file; the buttons that offer to comment on a selection stay away from those words. The pane lists in the document's order, or by which comment was made last or first
(a comment's number counts up as they're made), chosen from a
button under the kinds, which names the order in use beside a chevron and opens a list that marks
it. With no file in view a heading still
goes wherever the file changes, so by recency a file can have more than one.

Resolved comments are folded away under a button that stands after those still open: a chevron
and "Show N resolved". Pressed, it stays where it is, its chevron turns down, and the resolved
ones unfold under it in the pane's order, so the same press in the same place folds them away.
Until 14 November 2026 they were mixed in among the open ones and the button ended the list, so
with eighty resolved it was eighty cards from where it had been pressed, and it was loose words
that read as a third line of the hint over it. The user asked for both controls as buttons with
chevrons. They're the quiet chip a card's own buttons are, on the pane's ground, starting at the
pane's text edge where the summary and the kinds start, with their words a column inside, on the
column the kinds' words and a card's are on (`threads::control`). The order's chevron comes after
its words and is the small one the branch's and the heading's menus have, since it opens a list;
the other's comes before and is a folder's, right while they're folded and down while they show,
since it unfolds what's under it. That one says "Hide N resolved" unfolded and is as wide as the
wider of the two, so nothing of it moves when it's pressed. Under the kinds or a card a chip is
painted two fifths of a row down its row, into the empty row after it: 21 px under the kinds and
18 over the first card, 30 under a card and 18 over the one it heads, where a row of its own each
side left it adrift in three. It's pressed where it's painted, by the row's fraction the terminal
reports (`threads::hit`), and the order's list drops from the first whole row under it. Under the
words that say no comment is open it keeps its row, an empty one each side.

A review has an output. Comments are kept in `.cellix/threads.json`, out of git, so a finished
review, a referee's report say, went nowhere. Comments: Copy Review as Markdown puts it on the
clipboard the way every copy goes (OSC 52), and Save Review as Markdown… asks for a name in the
project, offering `review.md` or the next one free (`review-2.md`), asks before it replaces a
file that's there, writes it and opens it as a page. A right click on the Comments tab has both:
the pane has no header menu of its own, and the list its order button drops is only orders. The
order picked there (Document order, Newest first, Oldest first) is kept as `comment_sort` in the
user's own `~/.config/cellix/settings.json`, so it holds for every Cellix on the machine, and a
workspace's `.cellix/settings.json` can still set its own. A Cellix already running reads it again
as the menu opens, as the list is shown and as the terminal comes back to it; there's no watch on
the file. Until 19 November 2026 it was the session's only (the user: "it should be persistent for
all cellix sessions on the machine"). Tests read nobody's own settings file. The
review is every comment the reviewer kept, open and resolved: a file at a time by name, as the
pane lists them with no file in view, a terminal's output last; in each file a kind at a time,
in the strip's order, those with no kind last under Other; and down the document within a kind.
An agent's suggestion goes in once it's kept, which makes it the reviewer's; one dismissed or not
yet decided doesn't. A short head says how many comments, on how many files, how many resolved,
and how many of each kind. Each comment is headed by its line and whether it's open or resolved, quotes
its words (the whole selection) as a block quote, and has the reviewer's words and every answer
under them, named, an agent's verdict first as its card puts it, "Agrees · Claude". Its heading
ends with when it was made, as a date and time in UTC ("Line 4 · Open · 2025-11-18 13:00 UTC"),
since a review is read anywhere; one kept from before comments said when says nothing of it.

A comment and each answer say how long ago they were written, after who wrote them: "You ·
5 min", "Claude · 2 h" (`at`, seconds since 1970, kept with each; a comment's number had been the
only record of when, and one kept from before says nothing). A suggestion has Reply between Keep
and Dismiss, so the agent can be asked about it without its being kept; it's waited on as the
reviewer's own comment is, and the agent hears it's its own suggestion. A suggestion's card stands
on the ground every card has, with a dashed edge in a quiet grey until it's kept: the accent's
tint and edge are the lit card's alone (a suggestion was a shade of the accent, which under a lit
card read as the same card). Words a comment was made on that are gone, "Words gone" and "Removed
in version 2", are in the removed colour, as a diff's removed lines are, not the colour of what
needs you. A press on a kind's pill
lists only that kind's comments, the pill in the accent's colours with a × after its count, and
another press lists them all; with none of that kind the pane says so and how to list them all.
While a kind is listed alone the head says so, "Evidence · 1 of 4", in place of how many are
whose (it said "3 of yours · 1 suggested" over the one card). Every other pill is an outline, its
kind in the words' colour where there are comments of it and quiet where there are none, its
count quiet: filled grey, the kinds with comments read as switched on, which only the picked one
is. The pills count the
reviewer's own comments: a suggestion not yet kept covers nothing, and was counted. With no
comment open, the pane says to select text and press Comment, the button a selection shows,
which names the keys as they're set; it named only Alt+C. With suggestions in the text it names
them first, "3 suggestions in the text: Next goes to each.", since "3 suggestions" over "No
comments yet." read as the pane saying two things. A list that runs past the pane has a thumb at
its right, in the air between the cards and the sheet's edge, as the file has; and the order's
and the resolved comments' buttons, which stand part of a row down theirs, aren't painted or
pressed on the pane's last row, where its foot cut them in half, until a scroll brings them up.

An agent that has done what a comment asks says so with `cellix reply <id> --done "what it
did"`, a reply that starts "Addressed:". Its card says "Addressed by Claude" in a green pill, and
its buttons are Resolve and Not Done: the reviewer settles it, never the agent. The answer under it
has no chip of its own while the pill says so (the card said "Addressed" twice); an earlier one, or
one on a resolved card, has the chip. Not Done begins a reply "Not done: " for the reviewer to
finish, which goes back to the agent as any reply does. "Resolve N addressed", a quiet button at
the end of the order's row, settles every one of those listed. The agents' skills, and how every
comment is put to an agent, say so.

The same thing has the same words wherever it's shown. A button says what the palette calls the
same thing, in VS Code's Title Case: Ask Agent and Check My Review on the cards and the pane's head,
as in the palette, Problems and a selection's buttons, where a card had said "Ask agent" beside its
own hint's "Ask Agent"; Not Done and Not This too. A button with a count in it says it as words
("Show 2 resolved"). An agent's verdict reads as the pane's card has it on the card the pointer
brings up over the page too: its word in its colour, then who ("Agrees Claude: …"), where that card
said "Claude agrees:"; and as it shows the last answer, its foot counts the others ("1 more reply ·
Open in Comments"), where it said "1 reply" over the one reply it showed.

The pill on a comment whose words were reworded since, "Changed since your comment ›", opens
what changed in the quote's place, on its bar: the words commented on and the words there now as
one run, a word at a time, what went in the removed colour and struck through, what came in
green, what stayed as the quote's words are (`threads::word_changes`, from `similar`'s word
diff), and the pill's chevron turns down. Another press on the pill closes it. (It opened as a row
under the quote, which said most of the quote's words again.) A plan's "Changed in version N ›" goes on opening the plan's versions
side by side, since a plan has each version whole; a document has only the words commented on.

Where the pane is small, in a window as narrow as Claude Code docks Cellix in or stacked under the
file, a card is short until it's lit: who and when, its pills, what it's about, and two rows of
its words, the second ending "…" where there's more. Its last row says how many answers it has
and what it waits on ("2 replies · Waiting for Claude Code…"), and while the pointer is on the
card its buttons stand there instead, so nothing moves as the pointer comes and goes; a card with
nothing to say there shows its buttons, so no row stands empty (a kept row with nothing in it read
as slack in the pictures). Lit, by a click on it or on its words in the file, it's whole. A wide pane keeps
every card whole, which read better there in the tour's pictures.

A comment's kind is picked as it's written: under the hint stand the five kinds, a chip each,
outlined and quiet as a coverage pill with none is, the one picked in the accent's colours as a
kind listed alone is, and a press on it again takes it back. Changing a comment starts from its
kind. A reply has none, since it's about its comment. Until 18 November 2026 a kind came only from
an agent's verdict.

A web address in a comment's words or a reply's (`http://` or `https://`, up to the next space,
without the full stop or bracket that ends its sentence) is drawn in the accent and underlined,
on every row it wraps onto, and a click on it opens it the way Open in Browser opens a page: the
side pane's browser where one is set up, the system's otherwise. A click anywhere else on the
comment is still the comment's.

Each card says its comment's number, last in its header and muted, as VS Code's comment says
when it was made: "You · Clarity · 5 min · #33". The comment glance card says it after who made
it, and the review's Markdown at the end of each comment's heading. Agents are told "Comment 33
on …" and answer "#33" or "comment 33", which no card showed (the user, 20 November 2026:
"there are references like comment #33, etc., but since comment boxes are not showing them it's
impossible to find that #33"). Such a mention, "#33", "comment 33" or "Comment #33", in a
comment's words, a reply or an agent's answer, is a link, drawn as a web address is; a "#" inside
a word or an address isn't one. A click on it opens the Comments pane on that comment, lit and in
view, its words selected in the file, as a press on a line's ◆ does; a kind listed alone gives
way, a resolved comment is listed with the resolved ones and the bar says it's resolved, and one
that isn't in the project says so. A right click on it has Go to Comment #33. In a terminal's
output in the side pane, Ctrl+click on a mention goes there too, and a right click has the same
row. The Comments pane has no filter of words to find "#33" by, so none was added.

A right click on a link, wherever one can be clicked, opens a menu with Open Link and Copy Link
(decided 18 November 2026: the user found a link opened in the terminal's browser hard to
share). It drops from under the pointer's row, at the pointer's column, so the link it's about
stays in view: opened on the pointer's own row, as a code menu is, it hid all of the address but
its first letters. Over a comment's card or peek it's a menu's colour as every menu is, its line
and shadow setting it off the card. Open Link does what a click on it does, or Ctrl+click where a click puts the
caret; Copy Link puts its address on the clipboard the way every copy goes, by OSC 52 through
the terminal, so it reaches the person's own clipboard over SSH and in tmux, and says "Copied the
link". The address is where the link goes: a Markdown link's target, `\href`'s and `\url`'s
argument with LaTeX's escapes taken out, never the words it's shown as. A link to a file has
Open File and Copy Path instead, as a `file:line` in a terminal's output, a Markdown link to a
file beside the page, a paper's `\input` row and a comment's picture shown as its name (Open
Picture); a link to a place on the page itself, `#section`, has neither. The places are a comment's
words and its replies in the Comments pane, a file's text, rendered or as source (transcripts
are pages), and a terminal's output in the side pane and in peek, where a web address now opens
on Ctrl+click too, found whole where it wrapped onto the rows under it. A file path there is
found whole the same way, so one a chat wrapped onto the rows under it opens. A terminal's path
is read from the folder its program is in now (an agent that moved into a worktree, a shell
after `cd`), then from the one it was started in, then from the project's, and the disk is
asked afresh each time, so a document an agent has just written opens. What ends a sentence
after it (". ; ! ?") isn't its name's, and curly quotes and a table's `│` end it as straight
quotes do. With Ctrl held, the hand is only over a path whose file is there: over any other
word it promised a click that opened nothing (the user, 10 December 2026: "even though I see
the hand cursor, it's not opening the file"). Ctrl+click in a
file does what the hand promises: a link to a file opens the file, a web address opens in the
browser, and a bare path the words name (a transcript's step, a page's aside) opens too, as a
terminal's path does; elsewhere Ctrl+click is the page's own browser, as it was. In a paper,
Ctrl+click on what a `\cite` prints opens its entry in the `.bib` files the paper names (or an
inline `\bibitem`), and on what a `\ref` prints opens its `\label`, across the paper's own
files, root first; any of a citation's printed words is the place, the key under the pointer is
the one followed, Go Back returns to the same paragraph, and the menu says Go to Reference (or
Label) and Copy Key. Where a right click
already has a menu, as on a page or in code, the link's two rows stand at its top, a rule under
them; in a terminal, where it had none, a right click off a link still opens none. On a comment's
card it opens the card's own menu, the link's rows over it where there's a link.
No key opens it: Cellix's context menus have none (no Shift+F10), and Open in Browser in the
palette is the keyboard's way to the link at the caret. The Task page, Settings, Review's comment
cards and the inbox show no links to click, so they have none.

A card's words and its answers' can be selected with the mouse as a page's are (the user, 20
November 2026: "I cannot do copy paste from comments, which is a crucial feature"): a press on
them goes to the comment's words in the file as it always did and begins a selection, a drag
carries it on, a double click selects a word, a triple click the line of the comment or answer
it's on, every row it wraps into, and Shift+click reaches from where it began. It's tinted in the
selection's colour taken toward the accent until it stands 1.8 to 1 from the card under it, about
as far as a page's stands from the sheet (`Theme::selection_on`): in the selection's own colour it
was 1.27 to 1 from a lit card and could hardly be seen. The words on it are deepened where they'd
read under 4.5 to 1 there, as the light theme's are. The copy key, Command::Copy as Cmd+C or Ctrl+Shift+C reach it,
copies it, the way every copy goes, by OSC 52 through the terminal: as written, with the new lines
it had where rows wrapped and a new line between a comment's words and an answer's. Any other key,
or a press off the cards, lets it go, and the copy key is the file's again. A right click on a
card has Copy where its words are selected, Copy Comment (the comment's own words, as written),
Copy Quote (the words it's about, as its agent is told them) and Make a To-do, with a link's rows
over those: the author's way to track the fix in the shared list, which opens the To-do dialog
with the comment's first words as its title, the quote it was made on, and a link back. What's
pasted into a comment being written goes in whole, its lines and all, as the terminal pastes it
or from Cmd+V.

A comment takes emoji three ways, all of which leave the emoji itself in its words, so an agent
reads it as written. A name between colons, GitHub's names, becomes its emoji as its second colon
is typed (`:+1:`, `:100:`), unless a letter, a digit or another colon comes right before it, so
`a::x::b` and 10:30:00 stay as typed. A name half typed (two letters or more) is offered under the
words in place of the hint, the nearest first: Tab takes that one and a click any. Under the words
stand the eight last used, the usual eight until then, each a click. A state window keeps its
own recent choices while open. A frame window keeps them with the project's other state
between runs. After them a face opens every emoji in a grid under a search field, by kind
under the most used, where the arrows move, Enter or a click takes one and typing looks through
names and GitHub's names both; the grid is as tall as what's found, up to nine rows, where it stood
about 450 px empty under one row, and opened over its place it keeps its foot there. What's offered is what the emoji font in the binary holds whole (Emoji 14.0, asked of the font
itself once), so no machine is offered a box; one typed by name is taken whatever its age. A name
an agent spells out in an answer shows as its emoji. Should no font draw emoji in colour, none
of this shows and names stay as typed.

A picture is in a comment as a word of it: its path from the project's root, which is what an
agent reads and can open, so nothing about a comment's shape changed. It gets there while the
comment is written: pasted through the terminal, dropped as a file (which arrives as its path),
with Paste's key when the clipboard holds a picture and no words, or from the picture button under
the words, which offers the project's pictures and the clipboard's. One from outside the project,
or with a space in its path, is copied in under `.cellix/pasted`, out of git, with its spaces
closed up; one of the project's own is named where it is. A word names a picture when it ends as
a picture's file does (png, jpg, jpeg, gif, webp, svg) and isn't a web address. Where the screen
shows pictures the card takes the name out of the words and stands the picture under them, at its
own size up to the card's width and eight rows, with a line round it, on an answer as on the
comment, and under the words being written too; a click on it opens it in the Preview. It's read
small once and again when its file changes, so a picture an agent makes after naming it shows
when it's there. Where the screen can't, or the file is missing, the name stays in the words as
a link that opens it.

A comment being written stands in a box, as a field does, on the card's columns (it stood 8 px
from the card's left edge and 17 from its right), its words a column inside it: its words and,
inside the box under them, the eight emoji and the two buttons for the rest and for a picture, each a glyph in the
middle of a square chip that shows while it's pointed at. A row is kept between the words and
the tools, with the words a little down into it and the tools a little up, so both stand clear
of the box's lines, and the list of every emoji hangs from its bottom line. Under the box is the hint, or the emoji
offered for a name (the first on the selection's chip, with Tab named at the row's end), and under
that two buttons: the one that sends it, filled and named for what sending does (Comment, Reply,
Save, Ask Agent), and Cancel. They do what Enter and Esc do. While a comment is answered or
changed they stand in place of its own buttons, since one thing is being done to it. The filled
button is the pane's one: what's being written is what's under way.
The list's head, what's yours and what's suggested, Check My Review, the kinds and the order,
stands on the cards' edges: from where a card starts to where it ends, where there are pictures
(it stood 8 px inside them on the left and 17 on the right). An agent's answer stands on the
card's column under a line across the card, its verdict's chip first, the line 16 px from the
words over it and from the answer's own (`ANSWER_AIR`: the words over it go up a few pixels
for the room, and over a rewrite the answer's words keep 8 px from its box; it stood 12 px
under a comment and 10 over "Claude suggests a rewrite"): it stood in a box of the
buttons' colour whose words were 10 px from its edge.

The reviewer's own card on a page of the project has one filled button, "Send to Claude Code",
naming the agent it goes to ("Send to Agent" with none here, which offers one), then Reply and
Resolve, quiet, and a "⋯" at the row's end with Validate, Polish, Copy, Edit, Delete and Make a
To-do. Eight equal buttons stood on it, with nothing to say which was the one to press (the
person's tour of 13 December 2026, to-do #66). A short card keeps one row and its last buttons go
behind the "⋯" after those. A remote doc's cards keep their buttons as below. Validate and
Polish keep their names, which the palette, Validate All and Polish All share; "Check" would
have read as Check My Review. The kinds' pills over the list show only the kinds that have
comments, and the one listed alone: five pills at 0 stood over one comment. The "⋯" is a quiet
button with its dots in the words' colour, as Reply is, since it holds five actions (as plain
dots it was the faintest thing on the card), and Send is quiet once the comment has gone and the
card waits on the answer, so nothing invites sending it twice.
A reply has them too, as plain words at the end of the line that says who wrote it, while the
pointer is on that reply (`threads::reply_edits`): Edit and Delete on the reviewer's own, only
Delete on an agent's, whose words aren't the reviewer's to change, and the "⋯" in their place
where they'd reach the author's name. Edit opens the reply's words in the box replies are
written in, the caret after them, Enter saving and Esc leaving them as they were; Delete asks
first. An edited reply an agent hasn't been told of goes with its new words; one it was told of
isn't sent again, as a changed comment isn't. Deleting a reply an agent was told of counts it out
of `told`, so nothing it had is handed over again; an agent's "done" goes with its reply. Until
23 November 2026 only the comment itself had Edit and Delete (the user: "make it possible to
edit delete the reply").

Whatever can be seen can be talked about. A selection, in code or on a page, gets Comment and Ask
Agent beside it, each naming in brackets the keys that do the same as they're set now (Alt+C and
Alt+A unless changed), and a picture, diagram or formula gets a Comment button under the pointer.
Where they stand is one rule (`App::selection_bar_at`, after 0.11.0's review): in a row of their own
over the first selected line, `LINE_AIR` or more clear of words, lines and the selection; where
the line is in a block, a table or front matter or a paragraph's later lines, that's above the
block. With no such row over it in view, its start scrolled away or only blocks over it, the same
under the last selected line, and failing both, beside the end of that line, then over it. Until
then they stood on the row over the first line whatever was there, straddling a box's edge, over a
label or 0 to 5 px over their own selection, or under the end on a table's lines when the start was
out of view. Over or under, it's the gap next to the block the line is in, never one past
whatever comes after that: under a paragraph with a table after it they stood under the table,
11 px over the next paragraph. In the gap they stand in, their foot is 12 px over what they're for, or their top 12 px
under it where they stand under the last line (`measures::SELECTION_BAR_AIR`); where that would
leave less than `LINE_AIR` on the gap's other side, they stand in its middle (in the middle of any gap
too small for 12 px both sides, they stood 9 px over a selection under a title, 0.12.0's release
review), and so they do past the rest of the line's block, a paragraph's other rows, which they
aren't for. A label of something else right
over the first line, a paper's "Abstract", sends them under the last line first, 12 px under it
in the gap right under it, and with words there too, a table's caption, beside the line's end;
only then past what's in the way: in the gap over the label they stood 54 px from the selection
and read as the label's (0.12.0's release review). Their left edge is at the selection's
start, or at the text column's with the start out of view. In 0.11.0 they leaned no more than a
fifth of a row from their row's middle, which put them 5 to 45 px from the selection scene by
scene, and at the caret's column with the start out of view (its release check, P1). Lifted so,
they can reach into the row by theirs, and a click takes them where they're painted; a terminal
that reports no pixels says a click is in its row's middle, and there their own row takes it. Comments are written in the side
pane, with what they're about in view. Ask Agent sends the comment to the agent as soon as it's
written, with its file, line and all of what was selected, and how to answer
with `cellix reply`, so the answer lands under it. It goes alone, as does Ask Agent on one
comment's card: Cellix keeps a key of the prompt it typed in (its words, however they're spaced,
`cellix_agent::prompt_key`), and the prompt hook asks first whether its prompt is one of those
(`alone <key>` over the socket, answered yes once). Told so, it hands the agent nothing else, and
the other comments wait for the next ordinary prompt or Send. Until 20 November 2026 the hook
handed every waiting comment to every prompt, so an agent asked about one answered all of them.
Inside Claude Code the mod starts the turn with that comment as its prompt, where it started one
with Send's prompt for the hook to fill. A Cellix from before answers that it doesn't know the
request, and the hook hands over everything as it did. Inside Claude Code it puts the file and the whole
selection in Claude Code's prompt instead, a passage set out as a quote. A comment is typed as any
text box is, and every box edits as the file does: Shift selects, the Mac's word deletes, undo. Resolving one
stops marking its words at once; the pane can show resolved comments again, to reopen them. A picture's comment names its file, so the agent can open it. All of
this works the same in code, Markdown, LaTeX, data and notebooks. A PDF or image in the side pane
takes a comment too, from a button or a right click, and a paper's PDF lands it on the source line
behind that place, so it stays put through every rebuild.

Output is seen too, so a failing run needs no copy and paste. A selection in a terminal tab gets the
same two buttons, where they cover none of the output: on the row above the selection when its text
ends before them, else on the row below, their right edge on the selection's as both are painted
(it stood 4 px short, at the chip's side inside its cells), and failing both after
the end of the selection's last row, each as a page's are, `LINE_AIR` clear of the output and the
selection over and under them, and as far from the selection as a page's: their foot 12 px over it,
or their top 12 px under it, or the middle of a smaller gap. Only output with no such room has them
over the end of the row above, still 12 px over the selection, where they stood 6 px over it. A terminal tab selects as a page does, and as terminals do: a drag, copied as it's let go,
and a Shift+click that ends the selection from where it started or from the click before, however
far the scrollback has been scrolled in between, since a selection keeps to its words as they
scroll (it kept to the screen's rows until 18 November 2026, so a scroll moved it onto other words).
With Shift held a press selects even where the program takes the mouse, as every terminal lets it.
A drag held past the top or bottom of its screen scrolls the scrollback as a page does, and the
wheel turned while dragging takes the selection on with it.
Scrolled out of view, the selection's buttons go until it's back. The agent hears all of the output, the command that printed it and every
`file:line` in it that is a file of the project. Cellix knows the command from where the first key
was typed while the shell was at its prompt, read off the screen when it's asked. A comment on output
has no file, so it shows in the Comments tab whatever file is in view, and opening it goes to the
first place it names. A row of the Problems tab gets Ask Agent under the pointer, which sends what the
checker said, the file and line, and three lines of code either side. In the code, every problem
the tab lists, a language server's or a task's, marks its line the same two ways: the line's number
in its worst problem's colour, a warning's as well as an error's, and the word the problem starts
at underlined in dots of its colour (its cells underlined on the cell tier), or the line's letters
where it starts on none. A problem says only where it starts, so its word is what's marked. Until
19 November 2026 the number was red for a language server's problems alone and nothing was
underlined (132-task-problems: line 2 red with nothing under `count`, line 1's warning unmarked). With no file in view the tab lists every file's
comments, so each file's stand under a heading with its icon, its name and how many, as in VS Code's
Comments view: a file at a time by name, a terminal's output last. A click on a heading opens the
file, and the list is then that file's alone.

### Ask, a side question

A question isn't a comment. The user selected "ICL" on a paper, pressed Ask Agent and asked what
it meant, and the agent answered every comment in the review: Ask Agent made the question a
comment and typed it into the agent, and the prompt hook handed every waiting comment over with
it. A comment is feedback the agent is to act on, counted, sent and answered under its words; a
question wants an answer, now, for the reader, and nothing done (approved by the user, 20
November 2026).

So Ask runs the agent's own command line once, in the background, non-interactive and
read-only, in the project's folder (`ask.rs`). It never types into the agent working in the
side pane or disturbs its session, and it brings in no comments. Which command line: the
Default agent, a row of Settings › Integrations (Auto, Claude, Codex, Gemini) over the cards,
kept machine-wide as `ask_agent` (`default_agent` names it too); Auto, or nothing set, is the
kind of agent in the side pane where that's installed, else the first installed of Claude
Code, Codex and Gemini CLI. Polish and Validate run the same one (25 November 2026), and so does
Compass's work: its summaries, catch-ups and answers. The row says "Answers Ask, Polish, Validate
and Compass.", and Compass's own words call it the Default agent, so the one choice has one name
(13 December 2026: it said Ask, Polish and Validate while Compass used it too). With none,
the card says what it needs and has Open Integrations, which opens Settings there; with the
Default agent one that isn't installed, it says that. Integrations scrolls whole, as
Appearance does, so every card under the row stays in reach on a short window. Kiro CLI doesn't answer: its
`chat --no-interactive` needs a `KIRO_API_KEY` (paid plans) rather than the person's sign-in, runs
on its V2 harness unless told `--v3`, which a Kiro CLI before 3.0 doesn't know, names its
read-only tools only by example (`read_file`, `grep_search`; V2's `read` group from 3.3), and
documents of its `stream-json` output only how a run fails (22 November 2026, from its docs).
With a Kiro CLI tab in front, Ask goes to the first of the three that's installed.

What it knows, by layer:

1. The document whole, with the selection marked ⟦like this⟧, the headings it's under ("The
   selection is under: Notes › Method", a paper's numbered as LaTeX numbers them, "2 Method ›
   2.1 Training"), its path in the project, so it can read the bibliography or anything else,
   and a paper's `\input` and `\include` files read in where they're named, each between lines
   naming its file. Past 150,000 letters (`WHOLE_LIMIT`), it gets the widest section round the
   selection that fits, else as much round the selection as fits, after the document's outline
   with each heading's line, and is told the rest is in the file. Output selected in a terminal
   tab goes with the tab's name, the command that printed it and the project's places it names.
   The rules come first, every time: answer only this question, briefly and for the reader;
   change, create or delete nothing; ignore any review comments.
2. Read-only tools. Claude Code: `-p --output-format stream-json --verbose
   --include-partial-messages --allowedTools Read,Grep,Glob --disallowedTools
   Bash,Edit,Write,MultiEdit,NotebookEdit`. Codex: `exec --sandbox read-only --json
   --skip-git-repo-check -C <root> -`. Gemini CLI: `--output-format stream-json --approval-mode
   default -p …`; without a person to ask it leaves out every tool that would need one, the
   shell, edits and writes. Every prompt goes on the program's input, never as an argument,
   which a whole document would take past Linux's 128 KB for one. Those options were read from
   `--help` on this machine (Claude Code 2.1.311, Codex 0.166.0); Gemini CLI isn't installed
   here, so its are from its documentation and unverified.
3. One side conversation per document. The first question records the session the command line
   gives (Claude Code's `init` message, Codex's `thread.started`, Gemini's `init`); a later one on
   the same document, on any of its words, resumes it (`claude -p --resume <id>`, `codex exec
   resume <id> -`, `gemini --resume <id>`), so it remembers earlier questions and the document is
   mostly cached. The ids are kept in `asks.json` with Cellix's own state for the project (beside
   its sessions, `hold::folder_of`), never in the project's files. Each keeps the hash of the
   document's text as it last went: unchanged, a later question sends only the words, where
   they are and the question; changed, it resumes and sends the document again as it reads now,
   saying it changed, since the earlier questions still mean something. A resumed conversation
   that fails before saying anything (its command line forgot it) is forgotten and the question
   asked once afresh. Another command line than the kept one starts its own.

4. With the agent's conversation, a choice under the field where a Claude Code agent working here
   has a known session (the side pane's, by its hooks, or inside Claude Code the one the pane is
   in): it asks in a copy of that conversation, `claude -p --resume <id> --fork-session`, with the
   read-only tools, so it knows the work and the agent never sees the question. Its follow-ups go
   on in the copy. Codex 0.166 has `codex exec fork`, but Codex's sessions in the pane aren't
   offered yet, and Gemini can't be copied.

Every hook ignores a side question. The run carries `CELLIX_SIDE_QUESTION=1`, and under it
`cellix hook` does nothing for any agent or kind (`hook::handle_for`, and before it the binary's
own session-start work), and `cellix pane`, which Claude Code's mod starts as a session starts,
doesn't start. Otherwise the side question would collect every waiting comment, the very bug,
take a checkpoint, log a turn and show up in the Agents list. It also leaves out what says it's
held by Cellix or named by it (`CELLIX_HELD`, `CELLIX_NAME`) or inside another Claude Code.

On screen: a selection's buttons are Comment and Ask, on pages, in code and on a terminal's
output, each naming its keys (Alt+C, Alt+A). The Problems row's Ask Agent still sends the problem
to the agent to act on, and a comment's card keeps Ask Agent, which sends that comment alone
(see Companion). Ask opens a card under the words, standing as a comment's glance card does,
under them where there's room and over them where there isn't, never on them, its words where
theirs start: "Ask Claude Code" at its head, naming who answers, a field whose hint is "Ask
about ‘ICL’…", and Explain, Define and Simplify as quiet buttons before a filled Ask. The
selection's own Comment and Ask give way to the card while it's about those words.
Enter with nothing typed explains; Esc or a press elsewhere closes it. Asked, its head is the
question with who answers at its end, quietly, a spinner turning before the name, and the answer streams in as it comes, its Markdown
shown as a page shows it, by the page's own layout at the card's width (`card_page`): headings,
lists, bold, code, quotes, links, and a table in its columns with its lines, its cells wrapping to
the card. A comment's and an answer's words on their cards in the Comments pane are shown the
same way wherever they hold Markdown; plain words keep the card's own wrapping, and a glance at
a comment shows Markdown's plain words. While nothing has come, it
says what's going on ("Thinking…", "Reading refs.bib…"). Past 14 rows the wheel scrolls it. Its
buttons: Copy, Follow Up (a field in the card that goes on in the same side conversation), Make
a Comment, and Dismiss (Esc). It stays while the file is worked on, so it can be read beside the
words, and goes when dismissed. An answer is never a review comment: never counted, never in
Send N, Check My Review or the prompt hook's hand-over. Make a Comment makes one of it, for when
it's feedback after all: the question as the comment, of kind Clarity (a word that needed
asking about is a clarity finding; the five kinds have no Question), on the same words, with the
answer as the first reply by the agent that gave it. Its last word is the agent's, so it waits
for nothing until the reviewer replies. What goes wrong is said on the card in words, with Try
Again: not signed in, the command line's own failure, or no answer in four minutes
(`TIME_LIMIT`), after which it's stopped. Inside Claude Code Ask is the same side question,
where Ask Agent had filled Claude Code's prompt box.

In a state window (1.107), Ask on text, pages and sheets uses the same
card. The window keeps the field and the host checks the file, revision
and selected byte range, reading the words from its own buffer. A refusal
keeps the typed question. Editing after submission leaves the answer
coming. A follow-up names the file and turn on this connection, even if
the words have changed. The document's saved conversation is shared
with frames. When another window is using it a new question starts fresh
and leaves that conversation alone.

If a command line finishes without naming a session, a follow-up that
would need to send the selection again checks the original revision.
On a mismatch the window keeps the follow-up and asks for a new selection.
Preview uses the file and quote held by the window. Asking in a copy names
the offer, so the host can check that the working conversation is still
the one offered without sending its session id. Make a Comment names a
completed turn on this link. The host checks the original file and
revision and records the question and its own copy of the answer once.

Only the asking connection receives progress and answer text. A slow
window catches up in pieces of at most 16 KiB. Selection, question and
answer are limited to 1 MiB, 8 KiB and 256 KiB respectively, with one
running state question per window and four per host. Stop, dismissal,
closing the file or disconnecting ends that run. Reconnecting never
replays it. Older links keep their existing controls.

### A document review to try

"Help: Try a Document Review" makes a small workspace under the person's cache
(`~/.cache/cellix/try-review`) and opens it as a workspace: a methods section whose sample
size an agent has changed, the table it cites, the reviewer's unresolved comment on the changed
sentence, and Claude's prepared reply proposing the correction (`Rewrite: …`). The workspace
opens at that comment with the comments in view, and the reply waits in the Inbox as one that
came while the app was closed; the mark in `.cellix/exercise.json` is what the app opens at, so
a reviewer who quits comes back to the same sentence. The reply is written with the comment
rather than arriving after an Ask — the exercise has no agent to ask, and the way it teaches is
the rest: the passage, the cited table and the way back, the correction kept or dismissed, and
Make a To-do on the card for the fix.

### Reviewing a remote doc

Docs that live behind a doc tool Cellix can't reach (a web app behind a security key, which
the person's agent reads through an MCP server they already have) are reviewed as a silent
review is: read, ask, write a comment, polish it, and post it, one by one, only when chosen
(approved by the user, 24 November 2026; board "Reviewing a remote doc").

The agent is the bridge. Cellix never speaks the doc tool's protocol and doesn't know its
tool names: it runs Claude Code in the background, as Ask runs it (`ask::start_run`, the run
carrying `CELLIX_SIDE_QUESTION` so no hook stirs), with a fixed instruction, and the agent
answers with data that Cellix checks and writes itself (`remote.rs`, `app/remote.rs`).

- Which server: those Claude Code knows, read and never written: `mcpServers` in its
  `.claude.json` (in `CLAUDE_CONFIG_DIR` when set, else the home folder), the ones it keeps
  for this project there, and the project's `.mcp.json`. The machine-wide setting
  `remote_docs_mcp` names the doc tool's; the first review asks, with a menu of them, and the
  strip's menu has Read Through Another Server…. A test names its own config (`Remotes::env`)
  and without one reads none.
- What a run may do: `claude -p --output-format stream-json --verbose --tools ""
  --allowedTools mcp__<server>__* --disallowedTools Bash,Edit,Write,MultiEdit,NotebookEdit,
  WebFetch,WebSearch,Task,mcp__<every other server>__*`: no built-in tool, only that server's,
  never `--dangerously-skip-permissions`. The server's name is made as Claude Code names its
  tools, anything but letters, digits, `_` and `-` as `_`. `--tools` was read from `claude
  --help` on this machine. Polish runs the Default agent, not the reader: Claude Code with no
  tools at all, `--tools "" --strict-mcp-config`; Codex and Gemini CLI, which have no flag
  that takes every tool away, read-only as Ask runs them (`ask::toolless_args`). Reading and
  posting stay Claude Code's whatever the Default agent is.
- A read is told to use the tools that read only and to answer one JSON object, `{title, link,
  version, markdown, comments: [{id, author, quote, text, at, resolved, replies: [{id, author,
  text, at}]}]}`, or `{"error": …}`; times may be ISO 8601 or seconds. Cellix writes
  `.cellix/remote/<slug>/doc.md` and `remote.json` (title, link, version, server, when synced,
  how many comments are others'); `.cellix/remote` has a `.gitignore` of `*`, since it's
  someone's company's content. The slug is the link's words and six letters of its hash.
- Others' comments are threads with an `author` (empty for the reviewer's own) and a `remote`
  of the doc's id and a state, `draft`, `posting`, `posted` (when) or `failed` (why); replies
  carry the same. They're anchored by quote; a remote thread is never handed to the agent at
  work here with a prompt (`Thread::waiting`), and Ask Agent sends one when pressed.
- The doc opens as a page, read-only, its tab named by its title with a cloud in the accent.
  The row under the tabs is its strip: a cloud, "From <server>, read by Claude Code", then
  quietly the version, "synced N ago" and how many comments are others', and at its end Sync,
  Open in Browser (the system's browser, where the doc tool's sign-in is, never the pane's)
  and a menu with End Review. A remote doc's tab comes back with the session as any file's
  does, and one whose tab was closed stays closed: its review waits in `.cellix/remote`, for
  End Review to drop or a deliberate reopen to bring back.
- Cards: someone's says "Priya · in the doc", the name bold in the words' colour as a reply's
  author's is (the reviewer's "You" stays plain), with Reply, Ask Agent and Open in Doc. Post
  to Doc, Post Reply and Retry carry a paper plane before their words and Copy two sheets, as
  the board draws them. The server menu opens with a row lit for Enter. The
  reviewer's is a draft until its own Post to Doc (filled), then Validate, Polish, Copy, Ask
  Agent and Reply, and Edit and Delete as plain words at the end: the same buttons in the same
  order as the reviewer's card on a page of the project, which has Resolve after Reply where a
  remote one, resolved in the doc by the doc tool, has none. Posted, it has Validate, Copy,
  Ask Agent and Reply, then Open in Doc: its words are the doc's, so no Polish, Edit or Delete.
  A card's buttons flow over rows where one doesn't hold them, and a short card keeps one,
  the rest behind its "⋯". Its pill says "Draft, not posted yet", "Posting…", "Posted N ago" in green, or "Not
  posted" in red with why under the words and Retry and Copy. A sign-in the doc tool wants
  again reads "The doc tool asked to sign in again. Sign in (your security key), then Retry."
  The list's head says "Yours: N posted · N drafts" and "Others: N" in place of Check My
  Review and the kinds. The composer's button says Save Draft.
- Nothing posts but that press, or Post All Drafts once its question is answered Post. Not
  Sync, not Enter: a post carries one comment, its quote and words, and asks for `{"id": …}`;
  a reply goes under its comment by the doc's id. One posting or posted isn't posted again;
  one under way when Cellix closed comes back failed, saying to look in the doc before Retry.
- A quote anchors a comment to the copy it was made on: the selection's place names the copy
  where the doc writes the words more than once, and the draft keeps the version and the words
  around it. The prompt names the copy and the version read, and asks the agent to look for
  the person's own comment (or reply) before adding, so a retry after a lost answer adds it
  once and another author's same words are not taken for it. When the doc has moved, the copy
  is found again by its own neighbours; a passage removed with a like one left, or two copies
  the same neighbours fit equally, is refused with the draft kept and the reason said, never
  guessed onto copy one.
- At the top of the Comments pane, on a page and a remote doc alike, under its head: Validate
  All and Polish All, each where a comment of the reviewer's has nothing from it yet (Polish
  leaving posted ones), and on a remote doc Post All Drafts (25 November 2026). Validate and
  Polish run two at a time; Post All Drafts first asks "Post 4 comments to the doc?" with Post
  and Cancel, then posts one at a time, each as its own Post to Doc would, a failed one saying
  why on its card while the rest go. While one runs the row says "Validating 3 of 7" with a
  spinner, and Stop, which lets what's under way finish and starts nothing more. A press on a
  kind's pill lists only that kind, and the row acts on what the pane shows; the buttons flow
  over rows where the pane's head has no room, each whole, never cut short, as a card's do.
  The question's detail wraps in the dialog's width, and the dialog grows with it.
- Polish runs on the draft's words, its quote and the paragraph round it ("make this review
  comment short, clear and kind; keep its meaning; answer with the text only"); the
  suggestion stands under the draft in a box of the page's ground, "Polished · Claude Code ·
  17 words, from 41", with Use This and Keep Mine. It's still a draft either way.
- Validate, on the reviewer's own comment here or on a page of the project alike
  (`app/checks.rs`): the Default agent with no tools, given the whole document, the words the
  comment is on and the comment, answers one line, `Verdict (Kind): why`, the verdict Holds up,
  Doesn't hold or Already answered (naming where), the kind one of the five. It stands under
  the comment in a box as Polish's words do, its verdict on a chip, green where it holds up and
  the warning colour otherwise, then the kind and who said it, why, and Dismiss. It never
  changes the comment, its words or its kind. Both may stand at once, Validate's first.
  What each said is kept with the comment in the comments file (`Thread::validation`,
  `Thread::polished`), with the words it was said of: so it's there after a Sync, a restart or
  the doc opened again, and goes once the words change (Edit, Use This). A run under way or
  failed is only on screen.
- Sync reads again: comments and replies new by id come in, someone's edited or resolved ones
  are brought up to date, `doc.md` is replaced and every thread found again by its quote (one
  whose words went says so). Drafts are never touched or posted. End Review asks, then deletes
  the folder, its tab and its comments.

Claude Code only, for now: Codex has no way to allow one MCP server's tools and refuse the
rest in `exec` (its MCP servers are all-or-nothing per config, so a run would need a config of
its own naming just that server), and Gemini CLI's `--allowed-mcp-server-names` would do it
but its MCP tools still ask for approval it can't get in `-p`, unless trusted. Both are left.


### Line numbers on a page

A page can number its source lines, as code does, for pointing a reader or an agent at a
line of a paper (asked for on 2026-12-06). **View: Toggle Line Numbers on Pages** sets
`page_line_numbers` in the machine-wide settings, as the reading width is, and every open page
follows. The numbers stand in a column at the pane's left edge, the digits the file's last
line needs (three at least) and one after, and the page's margin and centring start after
them, so its text keeps its width where the pane has room and gives up those columns where it
hasn't; a pane too narrow to spare them keeps its page as it was. A row is numbered with the
source line it starts on when it's the first row of that line and shows something (words, a
picture or equation, a rule or a table's row): a line the page keeps as an empty row, a blank
between paragraphs or `\end{abstract}`, gets none. A tall heading's number stands beside its
words in the row below its own, as its change bar does. The caret's line is brighter.
## The pointer

Cellix tells the terminal which pointer to show with OSC 22: a hand on what can be pressed, a bar on
text, an arrow elsewhere. Left to itself a terminal picks one from its own state, which can stick.
The workspaces' bar at the foot says its own, since it takes the moves over it (`Workspaces::pointer`):
a hand over a workspace's tile, New Workspace and Resume, the arrow between them, and the workspace
in front's off it, on either route. Until 21 December 2026 it said nothing, and the pointer kept
the shape of what it was over before, the text bar coming off a file.

A link takes the hand: on a page or in a terminal while Ctrl is held, since that's what a press
there needs, and on a comment's card, where a plain press opens it. Ctrl held is learnt from the
key and mouse events' own modifiers; a terminal sends nothing when Ctrl alone goes down or up, so
the shape follows at the next event — the move that takes the pointer to the link, in practice —
and it's told again each time a frame is drawn, so one message lost costs one change, not the state.

Where the terminal reports the mouse in pixels, a press is turned into a cell by the cell's size,
so that size has to be the terminal's own. It's asked for at the start (`CSI 16 t`) and asked
again whenever the window's size in cells or in pixels has changed and held still for a fifth of
a second, by a terminal that answered the first time. The window's pixels over its cells is only
the fallback: a terminal that counts its padding or a tab bar in the height it reports makes
every row seem a few pixels taller than it is, and a press low in the window then lands lines
above the pointer. That guess used to replace the terminal's answer at every resize.

A press is aimed at what the person sees, so it's placed by the cell size of the last frame
acknowledged, never by one that came since: read with a new size, a press on Deny fell on Always
Allow Here. From a size that changed, answered or guessed, or rows of another height, until a
frame at it has been acknowledged, a button going down answers nothing, whatever is under it, and
Cellix says it moved. Once a frame at another size has been painted, that holds though the size
goes back: nobody can say which frame the press was made on. Its drag and release go with it, that
button's and no other's; the pointer and the wheel are placed as before. That's in the window's
loop (`Aim`), ahead of a local workspace and a server's. It's never let through by time alone: a
pointer that never rests holds it as it holds every acknowledgement, till the first gap.

What was being dragged as the size changed is let go of, by the workspace itself
(`let_go_of_drags`): a file or a tab would land by where another place is now. A selection stands
as it is, and the drag that made it goes no further.

The bar of workspaces waits like the rest, though the window draws it itself: placed by the new
size, a press low in the editor is on a tile, and what's typed after it would go to a workspace
nobody has seen yet. So a server that stops giving frames as the size changes leaves its window
taking no press, till that window has a view of its own to show and be pressed on (#318).

## Guidance

Nothing should leave someone wondering what to do next. An empty window lists its actions as rows
that can be clicked, and its first line changes with what's going: with an agent running and no
file open, it says to click a file on the left, or in the compact layout, to pick one from ☰. The
agents panel says how working beside an agent
goes before offering to start one. The first start says how to move between the two sides. Every
panel says what would fill it. Getting Started is a real page, so reading it shows what a page does.
The empty window also carries a walkthrough whose steps are buttons (start an agent, comment, set up
a harness, track in Compass), a one-press Start for each agent found on the machine, and, where VS
Code's user folder exists, an Import VS Code Settings row that stands until it has run. As VS Code's
Walkthroughs do, it stands in the column beside Start (under Recent, when there is Recent), or under
Start where there's no room; no step repeats a row of Start, a step done is greyed with a ✓, and the
Getting Started guide closes it rather than being a row of Start.
An empty folder's Explorer offers New Document and Start an Agent. Icons without words are named by a
tip under the pointer, the bar's Workspaces, Compass and bell included; the layouts button has its own
icon (`Icon::Layout`) so it is not read as the document's table. The Agents tab's How it works shows
whether or not agents are listed: above the list when none are, at its foot otherwise. Its first
step names Start ("Pick an agent under Start"), which is true in both places, and its steps are
captions in the quiet colour at a note's size, so they don't read as rows to press.

A page of the app's own (Review, Settings, Project setup, Compass) lays out compact under 90
columns, as a file does under 70, so its sidebar is a drawer behind the button at the start of the
tabs and the page has the window.

A file dragged from the Explorer onto an agent's tab or screen is typed to it as `@path`; what is sent
to an agent while it works is shown as queued chips over its screen, from what Cellix saw typed, and
is forgotten when the agent stops working.

## Documents

A Jupyter notebook opens as a page too, with what each cell printed and drew under it. Its cells
become Markdown with a hidden line above each, and saving puts the text back into the JSON beside
the outputs it already had. Cells run in a real Jupyter kernel, through a small Python program that
passes lines of JSON between Jupyter's client library and Cellix, using the project's own Python if
it has one. Outputs land under each cell as they come, and are saved with the notebook. A notebook
gets its own bar with Run, Run All, Interrupt, Restart, adding cells and what the kernel is doing,
and Jupyter's keys: Shift+Enter runs and moves on, Ctrl+Enter runs and stays.

A notebook's cells are work, as an agent is: closing its tab, quitting and stopping the workspace's
server ask before they stop one, and a server stays while one runs. The runner ends its kernel and
says so, within a bound; where nobody saw it end, Cellix says that rather than that it stopped, and
never signals a process by its number. A result that can't go into the file is kept with the unsaved
edits, goes back only into its own cell, and is never put over a file that changed. A kernel nobody
saw end is a note in Notifications, by its row's key, with its process and where to end it. A
terminal's own report to Desktop (OSC 777) carries no keys, so a Desktop that has only that shows
the row as done, without its process.

CSV and TSV files open as a table on the same page, with cells edited in place and rows and columns
from the menu. A long file shows its first 2,000 rows and says so. Every table moves like a sheet:
Tab and Shift+Tab go along the row and select what they land on, so typing replaces it, Enter goes
down the column, and going past the end adds a row.

Cells merge and take colours in a paper's `tabular` (and `tabular*`, `tabularx`) and in a page's
table. A selection from one cell into another takes the cells between its corners, as a sheet's
does, and is drawn that way; the menu's Merge Cells joins them, Split Cell parts a merged one, and
Cell Colour offers seven light tints and No Colour. Both formats read into one grid
(`cellix_doc::cells`), where a merge grows to take whole any merged cell it cuts. LaTeX writes
`\multicolumn` across and `\multirow` down, keeping an empty cell in each row a merge runs into, and
a row it didn't change is written back exactly as it was. A colour is `\cellcolor`, or `\rowcolor`
for a whole row; a coloured cell merged down is written in its last row as `\multirow{-n}`, since
colortbl paints each later row over the words of one written in its first. The packages go into the
preamble of the file the paper is built from: xcolor with `table` right after `\documentclass`, before
anything such as TikZ loads it with no options, or `table` added to an xcolor already there, or
`\PassOptionsToPackage` when it's loaded with others; multirow after the last package. Markdown has
no merged or coloured cells, so the first merge or colour asks, then writes that table as an HTML
table a row to a line, its header in `<th>`, its alignment as `align`, its spans as `colspan` and
`rowspan`, its colours as `style="background:…"` (GitHub keeps the spans and drops the colours). The
page draws such a table as a table, and its rows, columns and alignment edit as a Markdown table's
do; an HTML table written other ways shows as written. The tints are xcolor's own colours mixed with
white, and the HTML writes the same hex, so a light page, the PDF and a browser agree; a dark page
washes the sheet with the colour instead. A merge across columns with no alignment of its own is centred. Each change, with what it adds to the same file's preamble, is one step to undo.
Shift+F10 opens the menu at the caret, so all of it works from the keys.

Spelling and grammar come from Harper, which runs here with no network. What isn't prose is blanked
out first, keeping every char in place, so a finding lands on the right word in the source. It runs
on its own thread after a pause in typing. Words added to the dictionary go in
`~/.config/cellix/words.txt`. A document that doesn't read as English isn't checked.

Pages read more than CommonMark: strikethrough, `==highlight==`, `H~2~O`, `x^2^`, footnotes, GitHub
callouts such as `> [!NOTE]`, and CriticMarkup for tracked changes. All of it is still plain text in
the file, and it reaches the web page and the PDF. A reviewer's note in the text (`{>>note<<}`) is
shown as a comment is, three spaces after the words before it (two on cells), after the comment's
◆ and on a comment's tint, in the small words; until 0.11.0's review it stood against the period
before it in small grey words and read as a typo. The tint keeps `LINE_AIR` before the ◆ and after
the note's last letter, its spaces at either end left out; it had 6 px before the ◆ and 11 after a
row's last space. Where the note wraps, the tint is cut flush there, as a browser slices an inline
box: a row it runs on to starts its tint on the text's column, and a row it runs on from ends it
at its last letter. With 8 px on every row, the row it ran on to put its tint 8 px into the page's
margin, where nothing else goes (0.12.0's release review). A
line under words, as an insertion's, or through them, as a deletion's, runs from the first letter
to the last: under the space at an insertion's end it ran on under the next word. A horizontal rule is one hairline across the text's column, as
wide as its words are set; its dashes are the cell tier's (in 0.11.0 they were drawn over a shorter
hairline too, a line that changed colour part way and stopped short in a wide pane). Track Changes
keeps edits as suggestions in the text itself, as CriticMarkup or the `changes` package, so they
travel with the file and any tool, agents included, can read them. Not in a notebook yet: marks
would stand in the code of its cells, which runs (#311, #319).

A suggestion is settled where it stands. While the caret is in one, or the pointer is on one,
Reject and Accept stand over its first row from where it starts, Review's two words for the same
thing, with Accept filled as it is there; under its last row when the first is the top of the page,
which Next keeps it off. They keep to the page's reading column, and lean a little toward the
suggestion in the row's air. They're the chips a selection's Comment and Ask Agent are, and give
way to them while anything is selected; edged and filled, with no shadow, since the shadows of two
side by side met in the gap between them as a band of grey and stood out past them with a hard
top edge. A selection's Comment and Ask Agent, and the pair over a terminal's output, are the same
since 0.11.0's release review: theirs made the same band, #dadada on white, 10 px past Comment. The one under the pointer comes first, and stays while the
pointer goes up to its chips across the row's other words. A press settles it as one edit to undo
and says how many are left. Until 18 November 2026 Accept and Reject were only in the right-click
menu and the palette, where they still are, with no key: the user asked for them at the change.

A document with suggestions opens the Comments pane's list with them, as Google Docs and Overleaf
keep suggestions with comments: "3 suggestions", or "Suggestion 2 of 3" while the caret is in the
second, then Accept All, Reject All and Next, quiet as every button there is, on a
row of their own under the count where the pane is too narrow for one. Next goes to the next one
round the document and leaves the keyboard in the file, where the chips then stand by it. The row
is the document's in view, so the list of every file's comments has none. The suggestions are found
once for each revision of the text, since every frame asks for them.

An agent's rewrite of commented words (a reply starting `Rewrite:`) offers Accept Rewrite, Apply as
Suggestion and Not This. Accept Rewrite puts it in place of the words as one edit to undo and
resolves the comment, as committing a suggestion on GitHub resolves its conversation; Apply as
Suggestion puts it in as a suggestion to settle on the page, which was the only way until 18
November 2026. Both replace all of the commented words as they read now, found as a comment's
words are (below). Where the three don't fit a card's row they flow left to right, as many on
a row as fit: Accept Rewrite kept alone on a narrow card's first row had 400 px free beside it.
The rewrite stands in a box on the card's columns, 16 px round its words and 16 px over its three
buttons. Accept Rewrite is the card's one primary, filled, the other two quiet: quiet beside a
blue Check My Review, it read as one choice among equals (0.11.0's release review). Check My
Review is quiet too, with its agent's icon in its words' colour, so one button in view is filled
(0.11.0's release check, P4: both were blue). Its box
had its words 10 px from its edge and stood 10 px over its buttons, and the two rows of buttons
under it were 23 px apart where a card's are 11. A paper's suggestion whose words run onto another
line shows on its page as one, as a Markdown one does (`Spanning`), where a line's own command left
a brace and lost the new words; across lines its new words stand before the old, as they do in its
source and its PDF.

The Outline in the sidebar lists a document's headings, or a paper's sections, and a click goes
there. The side pane keeps what the last build said in a Log tab, and a line that names a place
goes to it. Wide glyphs are looked up as sans-serif rather than monospace in the cells: asked for a
monospaced Han glyph, the font search stops at a font that holds only blanks.

Diagrams are text in the document. A fenced `mermaid`, `dot` or `svg` block stands on the page as
a picture, and opens to its source with the picture under it while it's written, 16 px under the
source's box as a drawing's note is: a formula's numerator touched the box (46). A pie's slices
and swatches take colours 3:1 or more from the page in both themes, where the renderer's first was
white on white (67), and the slices are drawn whole, as the swatches are: at the renderer's 0.7 to
0.85 opacity no slice was its swatch's colour. A state diagram's labelled edge to the state right under it goes straight
down with its label beside it, 8 units clear of the line, in the middle of the gap: the renderer
leaves that gap the label's height and routed the edge round its own label, so the arrowhead
stood on the label's foot (66). Cellix lays a diagram out with the renderer and changes that
much of its layout before it's drawn. They are drawn by
pure Rust (`mermaid-rs-renderer`, `layout-rs`, `resvg`), so nothing needs a browser or Node, and
the web page and PDF export carry them too. What only LaTeX can draw (TikZ, `tikzcd`, `forest`,
`circuitikz`, `algorithm`) is built alone in the background with the paper's own engine and setup,
and kept by its content in the cache folder, so typing never waits. Until it's drawn its source
stands in its box, with "Drawing with LaTeX…" 16 px under the box and a thumb for its width inside
the box, 8 px clear of the box's border at its sides and its foot and of the code over it, where
the thumb ran through the note (0.11.0's release check, P4), then stood 2 px from the border 4 px
inside the box's edge (0.12.0's release review). A box wider than the page reaches 5 px further
under its last line to hold it (`THUMB_ROOM`, laid out with the page so what's under the box keeps
its air), where it stood 6 px under a "$$". A code box's or a formula's source's is the same; a
table, which has no box, keeps its thumb under it.
LaTeX that gives no answer in a minute (`snippets::LIMIT`) is stopped, with whatever it started,
and the note says so where it waited for ever; what held it up may pass, as a first fetch of
packages does, so each session asks once more. With no LaTeX installed the note says that. Line art becomes ink in the
sheet's colour, so it reads in both themes. An image's size is written as `{width=50%}`, which
Pandoc reads as well, and as `width=0.5\linewidth` in a paper. Dragging an image's edge sets the
same thing, in steps of five percent.

Markdown and LaTeX share one page: `rendered.rs` lays out Markdown and `rendered/tex.rs` lays out
LaTeX, into the same rows of glyphs that each remember their source position. So clicks, selection
and editing work the same in both, and the file is always the document.

LaTeX on the page is a reading of the source, not a compiler. Commands it knows hide, and anything
else shows as source, so a paper can never lose text to the page. Numbers come from a first pass
over the labels, as LaTeX's own does. An equation's number stands at the right margin level with
its row's math axis, a quarter of an em over the row's baseline, as each row measures alone: on
the middle of the row's height, limits under it pulled the number about 30 px under its line. The
PDF is the truth for how a paper prints. A page or picture zoomed in the side pane keeps 16 px
from the pane's sides however far it's zoomed (`pdfview::SIDE_AIR`).

Formulas are pictures made by `latex-rust`, in pure Rust with STIX Two Math in the binary, because
pixels are drawn on the host and a server has no TeX. A picture holds one place in the text, inside
its source, so reaching it from either side opens it. PDFs draw with `hayro`, also pure Rust.
Building a PDF uses a real engine, since only TeX typesets TeX, and Cellix offers to install one.

A standalone PDF opens as a document tab of the main editor, as Markdown and TeX do (the user's
decision, 28 November 2026, built the same day). The tab shows the reader with its own page, zoom
and scroll; reopening the file brings that tab forward; two papers have a tab each, their pages and
annotations independent; closing, reopening and restoring a workspace follow any file. The tab's
buffer is an empty read-only stand-in, never read, and refused where every save is written
(`Buffer::write`), whoever asks for one; an ACP agent's read or write of it is refused too, and
Replace All leaves every PDF; its status bar says its page ("PDF
Page n of m") rather than a text buffer's counts. The reader stays read-only, its notes and comments
outside the PDF. The side pane shows a PDF only when a build or an explicit Preview asks for one,
with SyncTeX to its source, not as a second way a PDF file opens. Ask, Document Notes and a jump
from Comments or the Inbox name the document of the tab in front — the PDF there, the TeX or
Markdown beside a preview — and when another tab, such as the document's own Notes, is in front
they name the PDF looked at last, so a preview or another tab cannot take them to the wrong file.
The side pane may hold Comments or an agent while the PDF stays in the main editor.

A PDF read on its own can be commented on where it matters. A drag across a text-layer page's words
picks out the passage; Alt+drag marks a rectangle on any page, a scan's as well; and a click without
a drag still goes to the source. A comment keeps an anchor outside the PDF, in `.cellix/anchors/`,
by page and by bounds as fractions of the page, so zoom and window size never move it, with the
words it was made on and the document's path hashed apart from a same-basename one. The comment's
card opens the reader at that place, and the place is ringed. A PDF changed after the comment keeps
the anchor; a passage whose words are gone is marked uncertain, and drawn in the warning colour,
rather than dropped. The text layer comes from `pdf-extract`, off the input thread with the pages,
and nothing ever writes the PDF. Its letters are made into words by where they stand, as PdfCraft
reads them: a letter goes on the word before it while it's on the same baseline and closer than
the line's usual gap between letters plus 0.15 of their height, and a letter drawn twice in one
place is read once. The pieces a page's program wrote its text in aren't words: many write a
kerned word a letter or two at a time, and a word ended at each read "Ge r m a n". `Comment: The Page in View` is the keyboard's way to the same
thing, the page whole as its region.

A PDF is selectable by keyboard as well as by mouse. Enter puts a word caret on the page in front;
arrows move it by word or line, Home and End take a line's ends, Shift+arrows select from the
anchor, and Alt+C or Alt+A act on the selection as the buttons do; Esc lets go. Alt+R marks a
rectangle for a figure or a scan: arrows move it a fortieth of the page, Shift+arrows resize it,
Enter marks it. Both tiers do this: the pixel tier rings the selection or rectangle, and the cell
tier says the selected words or the rectangle's measure under the page with the keys that act on
them.

Ask is the reader's other button, distinct from Comment: with a passage or region picked, Ask
stands by Comment, and the page in front can be asked about from the palette. Before anything is
sent, Preview shows exactly what will be sent — the file, page, quoted words and the whole page's
words from the text layer, read from the same material the prompt is built from — and previewing
runs no agent. A region asked about is sent to an agent that reads pictures as the actual crop of
the rendered page, kept under `.cellix/ask` and shown in the side pane before it goes, with its
page named as its evidence; an agent that takes words only is told the picture isn't sent and is
given the page's words. Nothing is uploaded, and the PDF is never sent or written; its answer is
asked to cite the page each point rests on as "p. N", and the card draws each cited page as a press
that opens the reader there. A question and its answer can be kept in the document's Notes entry,
outside the document. On a scan, whose page has no words, an agent that reads pictures answers from
the marked region's crop; one that doesn't is answered honestly without running an agent at all.

A comment on a document is a thread kept in `.cellix/threads.json`. Comments on plans and `--wait`
files also go back as the answer the agent is waiting for. A plan's threads move onto its next
version: words still there, or only rewrapped, take them along. A thread on words that went stays
open, marked with the version that removed them, and leads to what changed. Words reworded are
not taken as the same, since one word can turn a sentence around: the thread keeps the words it
was about, is marked as changed in that version, and leads to what changed too. A negation or a
number in or out never counts as a reword. Approving a plan settles its threads: they're resolved
and kept with the approved copy in `.cellix/plans`, and the hook puts that plan's versions away in
`Approved N`, so the next plan the session sends starts at version 1 with no threads.

A comment reaches an agent one of three ways, and its card says which until it has. One on code
goes with the review's comments; one on a document is a thread no agent has had until it's told.
The prompt hook of Claude Code, Codex or Gemini CLI hands over everything waiting with the agent's
next prompt; a card's Send to <agent> sends one now; and Send Comments to Agent sends all of it, the review's
comments and the threads, in one message to the agent the side pane sends to (inside Claude Code it
starts a turn, which the hook fills). Until 18 November 2026 it sent only the review's, so on a
page it said there was nothing to send. A waiting card says "Goes to Claude Code with your next
prompt, or now with Send to Claude Code"; for an agent whose hooks can't hand comments over (OpenCode,
Copilot CLI, Cursor's agent, Kiro CLI) that only its Send sends it; with no agent here, that it goes with
the next one's prompt. Once it has gone, "Waiting for Claude Code…" names the agent it went to:
the one in front of the pane, which is the one sent to, where it named the first agent there.
Check My Review asks for a verdict on each comment, so each counts as told and the hook doesn't
add them to that prompt again. A suggestion kept is the person's comment, and goes as theirs do.
Under Check My Review, ending where it does, a quiet "Send 3 to Claude Code" sends what Send
Comments to Agent sends, as GitHub's Finish review does, where there's an agent to send it to now:
in the side pane, or the Claude Code Cellix is a pane of. It counts the review's comments and the
threads no agent has had, and goes once they've gone.

A comment is about all of what was selected, over as many lines as it took: its quote is the
whole selection, found again across line breaks and runs of spaces (`threads::span_from`), so
words selected over a hard-wrapped paragraph are marked on every row they stand on, quoted whole
to an agent asked to check the review, and replaced whole by a rewrite applied. Until 18 November
2026 the quote was the selection's first line, and Apply replaced that line with the whole
rewrite, leaving the rest behind. A comment keeps the words it was made on, which its card
quotes. When an agent rewords them, the words as they read now are kept beside them (`now`) and
are what the page marks and a click selects, and the card says "Changed since your comment";
when they're gone, it says "Words gone", strikes the quote through and marks nothing. It used to
take the new words as its quote, so a card showed words nobody had commented on. An agent told
of it hears both, the words commented on and what they read now. A word or two changed is
followed over as many lines as the words take, and never onto a "not" or a number in or out.

## Surfaces

There are two surfaces: the frame, and the sheets on it (the user's choice of 16 November
2026, after a picture of Lapce; until then there were three, the sidebar and the side pane a
step between the frame and the file). The frame is the views, the sidebar and the bar at the
foot, in the terminal's own colour, so window padding can't show as a seam round them, and
nothing is ruled off on it. The file and the side pane are sheets: one colour, their tabs on
it with the accent's line under the one in front, a column between them that is the frame's.
With pictures a sheet has a line round it and round corners, and its edge stands half way
across that column, so what's in the pane keeps half a column from it, and its tabs start
past the column, a whole one from the sheet's edge; past the grid's right
edge a row runs on in the frame's colour (`Grid::edge`), so a sheet ends where the grid does.
Under the file, the pane is the lower part of the file's sheet, with a line between them.
Without pictures the sheets are square and there's no line round them, and a tab in front
has its cells underlined. Every surface moves together when the terminal's background does,
so the step between them holds on any colour. The sidebar is drawn in `Theme::on_frame`: the
panels' colours on the frame's ground, with what washes a row moved as far.

Quick Open, Commands, Go to Line and the server notice clear one column of
background text on each side and end on row boundaries. In light pixel windows
these panels use #F3F4F7 with white inputs. Text terminals retain the stronger
tint that separates the panel from the sheet without a shadow.

Paint can't go under text, so a rounded surface is coloured cells with its corners painted
back in the colour behind. Icon pills work the same way. Floating panels reach past their
rows in paint, which gives them padding that a row of cells couldn't. A card whose panel starts
and ends inside its first and last rows hides those rows' words whole, so none shows half
covered, but not a picture or a drawing: that shows whole up to the card's line, and the card
hides only what it covers (`Grid::pictures_again_in`). An equation under the Ask card's foot
lost 29 px of its first line (0.12.0's release review, q4-ask-follow-up).

Ghostty doesn't clip images, so on Ghostty tiles reach past the text area: each row runs on
into the right padding in its edge colour, and the last row runs on to the bottom of the
window, with the status text moved down to the middle of that band. Left and top padding
can't be reached, since an image can't start before the grid, and that's why the frame there
is the terminal's own background. Other terminals clip or keep this to themselves, so
nothing changes there. Ghostty's config is never touched.

A tile is keyed by what its row shows, and paint can stand in several rows, so a row with
paint on it keys by its own number too.

### Git beyond staging

Every row of the code view is a line of the file, so nothing is drawn between lines. A merge
conflict is a card made of its own marker lines: `<<<<<<<` is the header, naming the current
side and holding Compare, Both, Current and Incoming; `=======` names the incoming side;
`>>>>>>>` is the foot. Current is tinted green, incoming blue, both mixed from the theme.
Incoming is the filled button; the header's other three are the quiet kind every other action is,
raised off the green band in the dark theme (toward graphite's sheet they were darker than the
band and looked sunk), toward the sheet in the light one, where that's lighter.

The commit graph sits at the end of Source Control, as in VS Code. Its lanes are straight
lines with square joins, box-drawing characters on cells and hairlines on pixels, and a merge
is a hollow dot. A lane takes two columns on cells, where a join's arm needs one of its own,
and one where there are pixels, where a hairline is a stroke: two lanes there put the message
three columns in, not five, and the space the graph takes from a narrow sidebar's words is
what the user asked about on 27 November 2026. A commit opens to its files under it; a file
opens the diff view against the commit's first parent. The open file's commits are the
Explorer's Timeline. Every git Cellix reads with runs in a process group of its own, and a
file's history is given 20 s: past that it's ended, with what it started, and the file shows
none. A server ends every git it started as it stops, and starts no more, so none outlives it
(a slow `git log --follow` ran on 30 s after one said it had stopped). A Cellix in a terminal, or
Desktop's, ends its own as it quits or is hung up on, since a hang-up never reaches their groups.

The branches and tags at a commit stand before its message as chips, as VS Code's graph has
them: each name in its commit's lane colour on a wash of it, in a chip's words and at a
chip's height, its words in its middle by their font's span. They share the row with the
message: they take what leaves the message 14 columns, and at least half of what the two
share, so in the sidebar, 28 columns at most, both are cut rather than the names left out
(as plain words, and only where the message kept 14 columns, no name ever showed there). A
name too long for its room is cut in its middle, as the merge panel cuts a branch's, so
"agent/queue-bound" keeps both ends, and one that can't keep three letters isn't shown, nor
any after it. On cells a chip is its name on the wash. In paint the message runs to a column
before the age's measured words; the age's count of cells left 72 px empty after it.

Commits, stashes and Compare With use the diff view read-only: no Keep or Discard, a list of
what's in them, and a title naming both sides. A stash is named by its commit, never its
place in the list, since every worktree shares one list and agents push and pop it.

## Theme

`theme` is `auto`, `dark` or `light`. `auto` is the default: Cellix asks the terminal for
its background with OSC 11 and takes the matching theme, staying dark if nothing answers.
Dark is herdr's graphite and light is Catppuccin Latte's surfaces (under Look).

A scrollbar's thumb in the dark theme is white at 20% over the sheet, 1.9 to 1 (from
21 December 2026). It had been the strong wash the minimap's view and a page's edge still
share, 1.57 to 1: below VS Code's dark thumb (1.68 on its editor), and ours is a bar
0.4 of a column wide where VS Code's is 14 px, so it read faint. The light theme's is
unchanged.

## Quit, at the foot

The button that quits Cellix is the power mark at the far end of the status bar, after the
bell and Settings, with a line and two columns between them so a press meant for one can't
land on the other. The line stands half way between the chips either side of it. In cells it's the word Quit. Its tip, on the row over the bar, says "Quit
Cellix (Ctrl+Q)". The first screen has it in the same place.

Settings stand just before it, after the bell: the sliders Settings' page has as its tab's
mark, the bell's size and in its kind of chip, three columns, on the tint and in the accent
while the page is open (the words' colour, as the bell has while its list is up, didn't read
as lit in the light theme, where it's the bar's own grey), named "Settings" on the row over the bar (with its keys, should it get any), and the
gear ⚙ in cells. A press opens the page in the workspace in front, and a second closes it;
the palette's Preferences: Open Settings still does. They were the last of the views across
the top of the sidebar until 10 December 2026, when the person said they belong at the bottom
right, since they're over every workspace and not one sidebar's: the frame, which belongs to
no tab, pane or workspace, is where the window's own things are. They stand wherever the
status bar does: on the row the workspaces share with it, on its own row over theirs, in a
narrow window where the rest gives way, and inside Claude Code's pane, which has no bell. A
window under 40 columns goes without them as it goes without Quit, the frame's pair, since
their four columns cut the hint short there ("Ctrl+P ope"); the palette still opens them. The first screen has
no bar and no workspace in front to open them in, so it has only Quit.

It was an × at the top right until 16 November 2026, in the pane's tab row beside the
control that hides the pane. The user said it read as closing the workspace, not Cellix:
every other × on screen closes the thing it's on, a tab or a workspace's tile. So it left
the sheets for the frame, which belongs to no tab, pane or workspace, and took a mark no
other control has. A window under 40 columns goes without it, and the key still quits.

## One bar at the foot

The workspaces lead the status bar's own row (the user's choice of 16 November 2026: two bars
with chips of two kinds were the first thing they called clutter). From the left: a tile for
each workspace, the one in front in the accent with its words in the colour that reads on
it, the button that opens another as its mark alone, a rule, then what the status bar says:
the branch, the count of problems, what was last done. At the far end the file's details,
the machine's name, Compass's item while anything is tracked (Compass, under In the window),
the bell, and the button that quits. `Workspaces` tells each `App` the columns it has taken
(`status_room`: the lead, and the room before the bell), and the status bar starts and stops
short by them. A press on a workspace or Resume is the bar's; anywhere else in the row it's
the status bar's. What the status bar painted is raised with the bar's own, so the two stand
level and keep their air at the window's edge.

The bar has a row of its own under the status bar, as it had until then, where fewer than 72
columns would be left between the workspaces and the machine's name, Resume and the bell: a
narrow window, or many workspaces. That's what the status bar gives a message, 64 columns,
and a branch before it; with less, a message was cut short (the real-binary tests caught
one). It has a row of its own too where what's left wouldn't hold the status bar's words at
their fullest, measured as they're drawn: a branch, a language server's wait and a file's
details (`App::status_full_room`). The status bar's words come before the workspaces'. Those
are fixed words, not what it says now, so the foot keeps its rows while a server starts or
stops fetching. With the 72 columns alone, and Resume and the bell not counted, the tiles had
the row once they were narrower, when agents outside Cellix stopped giving them words, and
"Spaces: 4" went while rust-analyzer fetched (the review of `next` before 0.11.1). There its
button says New Workspace. Without pictures there's no chip, and the workspace in front
has the brighter name.

A workspace's tile shows what its agents are doing with the marks their tabs have: the spinner
while one works, and a dot in the colour of what needs the person (#f0705f) while one asks, at
the size of a spinner beside the status bar's words, standing in the room a word's mark has.
On the tile in front, which is the accent, the spinner is in its ink, and every dot keeps its
own colour in a ring of the ink 2 px wide: plain, the needs-you dot stood on the accent at
1.23:1 (1.09:1 light), and the green and dimmed dots were the ink's, telling nothing apart
(0.11.0's release review). Until 0.11.0's review the tile said "working" after
a still dot, and "needs you" in the chip's ink with nothing of its colour. It has those marks
and only those: a green dot for a finished turn, where it had a check, a dot dimmed as an ended
tab's mark is once it stopped (it had none beside chips that each had one), and no mark where
a tab would have none, idle or empty, where it had a dark dot and a ring no tab has; with no
mark its name has the chip's padding before it. The status bar's "An agent needs you" has the
same dot at the same size, where a dot half that size stood. What it says is the most urgent
thing any of its tabs says, and the Agents icon's alert and the status bar count the same
way: a tab asking stood beside a tile that said "done just now" once another agent's news from
the same process had taken the asking one's place among the agents (`App::needing_you`). What
waits in a workspace's Inbox and no tab's mark shows, as a plan to review, gives its tile the
needs-you dot too, so the bar names where the next step is. An answer to a comment doesn't since
24 December 2026 (#287), nor does a failed test run:
it's news, listed with finished turns, since the agent that ran it works on and nothing waits on
the person (11 December 2026, after a workspace said "needs you" for a run in an agent's own
background that the person could do nothing about). So is what ended with the server on a
signal, an ACP conversation or a terminal no host held: a row each on the next open, once, with
the status line saying only how many and when (0.40; one sentence each there pushed a narrow
bar's own words off, and cut the second short). Only agents the Agents list
shows count anywhere, the tiles, the Inbox, the badge and the bell alike: one outside Cellix
has nothing here a press could act on. The
first screen, the workspaces to pick from, shows the same marks, a spinner where it had a
still dot, and Open and Quit are buttons, the main one filled and Quit quiet, where they were
words.

Under the sheets the frame fills a band: the bar's own row, what the terminal's lines leave
over under the last of Cellix's rows, and the terminal's padding under its lines, which
Ghostty lets a picture run over (`Bleed`). The bar stands in the middle of that band
(`PixelBackend::bled`: half of what's left over, known to the pixel, and of the padding,
which isn't reported and is taken as what Ghostty is set to and half a line). Until then it
stood at the band's top with all of what was left over under it: the user's first point on
trying 0.10.0, "bottom there is too much space". A press under the last row is a press on it
(`on_the_grid`).

Where the workspaces have a row of their own under the status bar, the foot is two rows, and
the grid says so (`Grid::foot`). They stand evenly in the band (`stood_apart`): a third of
what's spare over the status bar, a third between the two and a third under the workspaces.
With only the last row moved, all of it lay between them: 12 px under the sheet, 40 between
the rows, 35 under. The status bar's tile is grown by the pixels it stands below its place,
and the workspaces' is placed where that tile ends, so nothing is drawn twice and no tile
lies over another. A row at the foot is then drawn below where it begins, and a press is on
the row drawn under it (`on_the_foot`, from `Backend::foot_drops`): half of what's between
the two belongs to each. Rows that are the terminal's own lines can't stand off them, and
there only the last row is moved, into the padding.

Evenly apart as rows, the two weren't as what's drawn: the status bar draws on 30 px of its
50 and a chip is 37, so there were 28 px over the status bar, 35 between the two and 26 under
the chips. On rows with room the status bar's paint is 0.04 of a row lower in its row and
the workspaces' 0.06 higher (`PAIR`), which makes that 30, 29 and 29.

A tip over the bar, the app's or the one over New Workspace, stands high in its row on rows
with room, its words raised with it, and not in its middle. Its shadow reaches 11 px under it,
and the row under it is the bar's, drawn lower than it begins: the shadow can't run on into it,
and stopped dead after 5 px in the middle of the row. The app's stands with its foot `LINE_AIR`
over the sheets' line at its row's foot, reaching up into the row over it: a box of 43 px from
the row's top stood 6 px over the line. The one over New Workspace stands at its row's top, and
where the foot is one row, so that the row is a sheet's with the line at its foot, it's no
taller than keeps it 8 px over the line. The one over New Workspace is kept to its own row there, the status bar's where
the foot is two rows, since the row over it is a sheet's and isn't drawn where it is.

So that little is left over, a row's height is fitted to the window (`fitted`): of the
heights within a twentieth of what Settings asks, 47 to 53 px for 50, the one that leaves
least of the window's lines, and the nearest to what's asked among equals. Up to some 45 rows
that leaves 12 px at most where a fixed 50 left up to 49. A taller window can hold about as
many rows as a row has pixels, and then a pixel more or less on each changes nothing; so can
Comfortable rows in an ordinary window. What's left there is shared over and under the bar.
`CELLIX_ROW_FIT=0` keeps rows the height asked, which the tour needs to count its presses.

A message has the room of every detail it needs. The details give way from the far end, and a
message that still doesn't fit has the cursor's place too, which is back when the message
goes, at the next key. Until 0.10.0 a message kept 64 columns and no more: sharing the row,
what BibTeX said lost its end, the name of the file it couldn't open, to the cursor's place in
a window of 140 columns.

Each item on the bar, the branch, the count of problems, the zoom, the workspaces, Compass, the
bell, Settings and Quit, has one chip, measured round what it holds, and its control region is
that chip. Desktop lights a control under its own pointer over the region at once, so the server
fills a hovered item's chip only for terminals, and fills it in Desktop only while what it opens
shows. By the cells the branch's region was a column a letter and the row's full height: Desktop
lit a box wider than the name down to the window's foot, over the chip (to-do 121, 17 December
2026). The branch's chip keeps as much air after the name as before the mark's ink, and where there are
pictures what follows it starts two columns after the chip, measured: by its letters the hints
stood 85 px after "mainline" and 28 after a long branch. On cells it's a column a letter, as
drawn.

## Row height

`row_height` is `airy`, `comfortable` or `terminal`, chosen on Settings' Appearance page under
the theme. Airy is the default: a row 1.4 of the terminal's lines tall, which for a terminal
set to 14 pt is 26 pt for 13 pt words. Comfortable is 1.2, and `terminal` is the terminal's
own line, as every row was up to 0.9.2. It changes as it's clicked: everything is measured and
drawn again in a grid of as many rows as the window then holds. Where Cellix can't lay out
rows of its own (see "Not yet proven", item 6) the choice changes nothing, and a row is a
line. `CELLIX_ROW_HEIGHT` overrules the setting with a number of lines, 1 for the terminal's
own, which is how the harness chooses: the tour's terminal counts its size and its steps in
Cellix's rows (`TERM_ROW`), so a scene has the rows it always had.

On a taller row words and icons are the sizes they are on the terminal's line, in the middle
of the row. So is anything shorter than a row: a chip, a mark, a rule. What all but fills
its row on the terminal's line is a control with the row to itself (a button, a text box,
the band behind a picked row, a tip), and on a taller row those are one height, 0.78 of the
row: about 20 pt in a row of 26, as the look's seventh rule has it. The rule is the
rasterizer's (`stood`), so no control sets its own height for it.

A chip that holds words (a workspace's, a pill in the comments pane, what's under the pointer
in the status bar) is the design's 20 px in a row of 28: 0.714 of a taller row, by the same
rule, for anything drawn 0.7 to 0.8 of a row. What's shorter than that is a mark or a badge
and keeps its height.

Where a row has that room (`measures::roomy`: 1.3 lines or more, so Airy and not
Comfortable), words stand in the middle of what holds them, as they do in the design. On the
terminal's line a box or a chip is too short for a tail, and its words are raised a pixel or
two: `FIELD_LIFT`, the bar's `BAR_LIFT` and `WORD_LIFT`. None of those apply on a roomy row,
where they put a capital 6 px under a box's top and 13 over its foot (the user's second and
fourth points on trying 0.10.0 in Ghostty). A button's words stand by their font's span on
either (see Look). Three more follow from the same room:

- A card (the offer to install a language's server, the notice about logout, a stopped
  session's) has about a quarter of a row over its first row and under its last, as the
  design's has, set so its title's capitals are as far from its top as its buttons are from
  its foot (`CARD_EDGE`), and no empty row between its words and its buttons. The sheets'
  edges are drawn again under the two rows it only partly covers. On the terminal's line it keeps
  the half row and the gap, where a button all but fills its row.
- What's under the pointer in the status bar has one chip, a workspace's height, in the row's
  middle, with 0.6 of a column either side of what it holds: the branch, the count of
  problems, the bell, Settings, the button that quits. The bell, Settings' sliders and the power mark are 0.7 of the
  line, the design's size for an icon in the bar. On the terminal's line they're as they
  were, with the chip 8 px clear of the sheet over it.
- A button at the end of a pointed row paints its chip on the row's wash and leaves its cells
  the row's own ground. Given the wash's colour, they were a whole row of it behind a button
  that's 0.78 of one.
- That button stands inside the wash (`Grid::row_button`, `raster::inset`): it's the
  height it has on the terminal's line, 32 px, in a row of 50, and a row of a list that holds
  a button is washed its whole height when pointed at (Problems, Settings' language servers),
  so the button has 10 px of it over and 8 under. In a wash of 39 px set in from the row, its
  foot lay on the wash's once it went down onto the row's baseline (the polish review). A
  capital's height of its words stands in its middle, as every button's does, and it goes down
  with its words onto the baseline of the row's own words (`Grid::beside_words`,
  `WORDS_BASELINE`, a pixel on a row of 50): 10 px over it and 8 under in the row. A label in
  90 per cent of the row's size rode 3 px over the words beside it (0.11.0's release check, R2,
  and the polish review: Keep, Ask Agent, Keep as Tab), and 3 px down, Keep and Dismiss stood
  6 px over the next line in Review (the release review of next). Where its row's foot is an
  edge, the line under peek's header, a whole-row wash, a suggestion's row in Review, a button
  that would stand within 8 px of it stays in the row's middle instead
  (`measures::row_button_foot_lift`); on a row of 50 the pixel keeps 8. As tall
  as the wash, its edges lay on the wash's and the two read as one shape with a step in it; at
  27 px, for 6 px of wash, a "p"'s tail ended on its foot (0.11.0's release review: Keep, Keep
  as Tab, Show Source, Ask Agent, Install). Its corners are 6 px where a button's are 8 (`ROW_BUTTON_RADIUS`),
  nearer the wash's 4. Ask Agent on a problem's row and Install on a language server's are
  the two. Only on Airy rows: on Comfortable ones the wash is under 2 px taller than the
  button, which would be a rim of less than a pixel, and they stay the same height.
- A problem's message that doesn't fit ends in an ellipsis, two columns short of the button
  on a pointed row (`context::elide`): cut at whatever letter came a column before the
  button, "identifier 'c" read as what was said. The wash behind a pointed row of Settings is
  4 paint units inside its row at each end (`ROW_WASH`), so its middle is the row's: at
  0.055 of a row it rounded 0.4 px low, which a button inside it shows.

Appearance is taller than a short window, the more so on taller rows, so it scrolls: a part
that doesn't fit whole isn't drawn, and nothing is drawn over the bars under the page. Every
control keeps its turn under Tab, in view or not, and the page goes to the one the keyboard
is on.

## Code and terminal type

Appearance starts at JetBrainsMono Nerd Font, 14 pt. Four bundled faces cover
regular, italic, bold and bold italic, including Powerline and developer symbols.
To keep first launch fast, the build stores byte ranges common to the four
faces once. The process reassembles them once and shares the buffers across
sizes. A test compares each face to the original font file byte for byte.

Larger rows put more pressure on the terminal's 64 MiB image cache. A
printing terminal pane generates rows that may never be used again.
Among tiles off screen, eviction weighs the time since last use by the
number of bytes cached for the same horizontal span. This keeps recent
editor rows available beside a busy shell. Visible tiles and rows used
by an active scroll stay protected.
A missing choice stays in the preference file. Settings names the bundled face
in use until the choice is available. Font family lists installed monospaced
faces. Interface words keep Inter. Choosing another point size also scales
interface words and controls to keep the same proportions. Font family's and Font size's
pickers drop from their control, as VS Code's Settings dropdowns do: at its right
edge, under it, or above it where the list wouldn't fit under it.

Desktop imports local appearance preferences once, before reconnecting to
workspaces. After that the gear owns the theme, code family, points, interface
size, row height, smooth scrolling and Motion. In the workspace a single button
opens those settings. The terminal client keeps its choices in settings.json.
The cell tier explains that the host terminal sets the type.

Each Desktop view sends its preferences during the greeting and on resize.
It keeps the previous pane bounds while another tab or Settings covers it.
Changing the font invalidates glyphs and tiles in that client. The wire carries
the family name, point size and grid dimensions. The font files stay on the
computer drawing the text. A server without the chosen family can still lay
out the fixed-pitch cells using the dimensions from the client.

On the Linux SSH fixture, opening shipment.txt from a Mac set to Menlo
18 pt at 110% produced a 1,326-byte initial frame, a 598-byte update for
the file and a 1,141-byte frame after changing the theme and size. Including
the greeting and metadata, Desktop received 4,040 bytes. In this development
run the first frame arrived after 352 ms including SSH startup. The host
had no Menlo. The editor row matched a locally rasterized Menlo row pixel
for pixel and differed from the bundled face. This check measures one
connection, separate from the paired release timings. Glyph masks stay in
the client's rasterizer across frames. Switching the family or changing
the cell dimensions replaces the rasterizer and the affected tiles.

## Interface size

**Interface size**, on Settings' Appearance page under Row height, sets everything Cellix
draws larger or smaller than the terminal's own size, as the terminal's zoom does, but for
Cellix alone (asked for on 10 December 2026: "a size option in settings where I can increase
and decrease the whole, text, icons, etc. of Cellix, something like zoom in from the terminal
but Cellix specific"). Its choices are 80, 90, 100, 110, 125, 150 and 200 per cent.
On a wide page they sit beside the title with the explanation underneath. Where space is
short, the categories wrap above the filter, a theme selector replaces the preview cards,
and choices use the full line under their title. The sizes can split across two lines.
Search results use the same controls. The palette has
**View: Larger Interface**, **Smaller Interface** and **Reset Interface Size**, which step
through the same sizes and say where they stop. It's the machine's, `interface_size` in
`~/.config/cellix/settings.json` (a workspace's own settings can set it too), and 100 unless
set; a number between the steps is read as the nearest of them.

At 14 pt, 100% now has the dimensions of the previous 110%. For a saved
percentage without an interface_base marker the client divides by 1.1 and
chooses the nearest step. A marker of 110 prevents a second conversion.
The client multiplies its base cell by 1.1, the percentage and the ratio of
the chosen point size to 14 before rounding to physical pixels (`Display::own_cell`): columns
that many pixels wide and lines that many tall, which Row height's rows are then 1.4 or 1.2
of. Code, agent terminal text and interface labels share the same base font size from
the scaled line. Monospaced letters also have to fit a column. Box drawing keeps its full
advance so lines join. Icons, including the bell, Settings and power, scale with the line.
Row height gives the icons and letters extra space. The grid holds as many columns and
rows as the window has room for (`grid_size`). Choosing a size lays the window out again.

Rows already stood between the terminal's lines (see Row height). Columns now stand between
its columns the same way: a band of a row starts so many pixels across, in the terminal's
column it falls in and so many pixels into it (`X=` beside `Y=` in the placement,
`OwnRows::across`), and the last band's tile runs a column on past the grid over what the
terminal's columns leave at the right, which the terminal cuts at its edge. A press in pixels
is counted in Cellix's columns as in its rows, and one past the last column is on it
(`on_the_grid`). Beside the screen's text the harness is told a column's width (`.cols`, as
`.rows` tells it where rows stand), so the tour presses where a scene's words are at any size.

Only where Cellix lays out its own rows: direct placement with the mouse in pixels. Under
tmux a tile is cells, and on the cell tier the terminal draws every letter, so there a choice
changes nothing and says the terminal's own zoom (Cmd or Ctrl with +) is the one that sizes
everything. Past 150% or under 80% the terminal's zoom is the better way: a column of 13 or
14 pixels at 80% is as small as Cellix's letters are still read at.

The current tab's zoom also scales running shells and agents. Each pane
fits a whole number of the new columns and rows, sends its PTY the updated
dimensions and maps pointer positions back into program coordinates. When
several windows share a PTY, the last window to interact sets its dimensions.

## Zoom

**View: Zoom In** and **Zoom Out**, Ctrl+= (Ctrl++ and Ctrl+Shift+= too), Ctrl+-, Ctrl+0
(**View: Reset Zoom**) and Ctrl with the wheel set the words of the file in front larger or
smaller, as a browser zooms a page (asked for on 6 December 2026: "add zoom functionality to
the files (md, tex, code files, etc.)", then "work on code zoom"). A press steps through 50,
67, 75, 80, 90, 100, 110, 125, 150, 175 and 200 per cent, as browsers and VS Code do. A PDF or
a picture keeps the zoom of its own preview.

Ctrl+- was Go Back first, and Zoom Out had no key of its own, until the person found Ctrl+-
not zooming out (10 December 2026: "I can zoom in with CTRL+ but CTRL- is not working"). It's
Zoom Out now, as in VS Code and browsers, and Go Back moved to Ctrl+Alt+-, VS Code's on Linux
and Windows; Go Forward stays Ctrl+Shift+-. Telling Ctrl+- from Ctrl+/ needs the Kitty
keyboard protocol: without it most terminals send the two as one byte, which stays Toggle
Comment (as does Ctrl+_), so there the wheel, the palette and the bar's menu zoom out.

It's the tab's, not the machine's: kept with the tab in the workspace's session (`zoom` on a
kept file in `state.json`, left out at 100), so a restart brings it back, and a file opened
in another tab, or again later, starts at its own size. While a tab isn't at 100 the status
bar says "Zoom 125%" beside the caret's place, which it outlasts as the bar narrows, and a
press says only that Ctrl+0 resets it: saying the size there too put it on the bar twice.

The bar's "Zoom 125%" is a button, as the branch, the problems and the bell are (asked for
the same day: "that part should be actionable"): a hand and a chip under the pointer, a tip
naming the keys, and a press opens a menu just over it, from its left edge: **Reset to 100%**,
a rule, then every step from 50% to 200%, the one shown checked in a column of its own as the
Comments pane's order is, and Reset with Ctrl+0 at its end. Choosing one sets the tab there as
the keys do. A step larger than the rows hold is greyed rather than hidden, so the menu keeps
its shape, and the first of them says "needs taller rows: Settings", the reason a press past it
gives and where Row height is (said on each, it named nothing to do); a press on one leaves the
menu open. The menu's panel stands on the chip's left edge and stops 8 px over the sheets' line
above the bar. The words stand lit on the tint while their menu is open (the hover's colour is
lighter than the light theme's bar), their chip moved back by what the "%" stops short of its
advance, so it has as much air either side of their ink. Where they are is the bar's to know as it lays out its details
(a message can push them out), so it keeps their place as it draws them.

Rows don't grow. A row's height is the window's (see Row height), so words go only as large as
a row holds them with its air, their em at most 0.7 of the row (`zoom::FILLS_ROW`,
`zoom::page_most`, `zoom::code_most`): a page's words to 110% on Comfortable rows and 125% on
Airy ones, and no larger on the terminal's own line. Code's letters already start larger than
the interface's words, since one fills a cell across as the terminal's do, so code goes to 110%
on Airy rows (for a terminal's usual cell, whose shape sets it) and no larger on shorter ones.
At 0.8 of the row a page went to 150%, where an inline formula reached 14 px into the next line
and a table's words came 3 px from its rules, and code to 125%, 6 px from the caret's band (the
ui-expert's review of the first pictures). A press past that says how large these rows hold
words and that a taller row height, under Settings, Appearance, gives them room. Smaller isn't
held back. On the cell tier the letters are the terminal's, at its size: zoom changes nothing
there, and a press says the terminal's own zoom (Cmd or Ctrl with +) is the one that sizes the
text.

A page is laid out that many times narrower and every place in it multiplied after
(`rendered::scale_row`, as a card's answer is set smaller), so its words, margins, list
markers, a code box's padding and a table's columns all grow together, and a press, the caret,
a selection, wrapping and sideways scrolling go by the larger words. Formulas are typeset at
the zoomed size, from a library made again when the zoom changes. A heading whose zoomed size
no longer fits a row stands two rows tall, as the first two levels always do: a third-level
heading at 125% on Airy rows (`rendered::stands_tall`). A task's box grows with its words, its
corners as round for its size. Images and diagrams keep their size in pixels. The reading width
is so many letters, so zoomed it's as many of the larger ones as far as the pane has room, as a
browser's is: in a wide pane a line keeps its words, in a narrow one it wraps sooner. What
stood at the top of the view stays there.

Code is cells, and a cell is the terminal's, so zoomed code is laid out in columns of its own,
each as wide as a letter at the zoomed size (`zoom::code_scale`), as many as fit the pane
(`Editor::text_area`). Its rows, wrapping, scrolling, folds, pinned headers, hints and the
caret's moves are worked out as they always are, in those columns. It's drawn as it would be in
a grid of them, which is then moved onto the screen's (`zoom::blit`): each column's ground as
an exact fill, its letters as runs of the chosen code font at the zoomed size, a guide's line as a
hairline the row's height, and what's painted (a fold's chip, a hint's chip, the caret's
bracket, a problem's dots, a change's bar, Find's ring, the pinned headers' shadow) with its
places and widths multiplied and its words as much larger; a mark or an icon grows about its
middle as far as its row has room. The chosen code font, here and in a page's code, is set
with its contextual alternates off, as Inter is: on, it drew "->" as an arrow and "==" as a
bar, which code in cells, a letter a cell, never shows. What's asked of it from outside, where
a press lands, where a popup or a bar stands (`position_at`, `cell_of`, `fold_spot`,
`row_inks`, `code_layout`, `text_start`), goes through the same multiplication (`on_screen`,
`in_columns`). The minimap and the scrollbar don't zoom. At 100% none of this runs and code is
drawn in cells as it was. Zoomed code is painted, so the screen's cells under it hold no
letters, as under any painted words; its bold is semi-bold, as painted words' is, where a
cell's is bold.

Two other ways were looked at and left. Laying code out as a page is laid out (the
proportional pipeline already maps places and pixels both ways) would have set code apart
from `rows.rs`, its folds, pinned headers, hints and brackets, which all go by columns. And
zooming code only by whole cells, two cells a letter, isn't a zoom.

## Look

The interface follows VS Code's layout, because that is what the target users already read
fluently: views, explorer, tabs, breadcrumbs, current-line highlight, indent guides.
The views (Explorer, Search, Outline, Source Control, Agent Context, To-dos and Compass)
run across the top of the sidebar, level with the tabs, an icon every three columns, the one
in front with a line under it in the accent (the user's choice of 16 November 2026, after a
picture of Lapce; a rail down the left edge took five columns for them until then). A hairline runs under the row, the sidebar's width and level with the one under the tabs, between the views and what the one in front shows (asked for the same day). The side pane's tabs, and the icons at the top right after them, have the same line under them, so one line runs across the top of the window, broken by the frame's columns.

Under the views there's a row of air, and the heading of what the one in front shows
(the folder's name and its branch, OUTLINE, SOURCE CONTROL) is painted a third of a row up
into it (`SIDEBAR_RAISE`, 0.34): the same air between the line and its capitals as between it
and the capitals of the first row of its list. A view's tip, and the sidebar button's, stands
8 px under the views' line, in that air over the heading, where a row has room for it: on the
heading, it ended part way along its words and cut them ("QUEU", the branch's chip to "ma"). On a
row the terminal's line tall there's no such room, and it stands on the heading, covering it
whole. On the row straight under the line the heading read as part of the views (the user's
third point on trying 0.10.0). Only the heading's paint is raised
(`raise_sidebar_heading`): its cells, and every row under it, are where a press finds them,
and a press on the row of air counts as one on the heading (`on_sidebar_heading`). The
sidebar has a row less for its list. What a view says when it has nothing to list wraps
inside the sidebar, with two columns clear at its far edge.

The Explorer's heading is measured as it's drawn and stays inside the sidebar, a column clear of
its edge (`explorer::header_layout`). The folder's name gives way first, cut with "…" down to
eight letters; the branch then, cut in its middle so its end, what tells branches apart, stays
("feature/harv…orchard-block"); the name to four letters only where the branch would keep fewer
than six; and where not a letter of the branch fits, the name has the row. The branch's picker
is the bottom bar's branch button with a chevron, as it opens a list: the branch's mark and
name, no fill at rest, where a fill read as a chosen row in the light theme, and lit under the
pointer as the bar's items are, its region its chip and its chip the bar's height. The
heading's words share one baseline: the branch's, a size over the name's, is raised a device
pixel (`BRANCH_BASELINE`) with its chip, as each centred by its own size stood a pixel apart.
A cut is moved to a "/" or "-" within three letters, so neither end is a piece of a word. On
cells the picker stands two columns after the name, with "▾" after the branch. A
whole branch's chip is as wide as its mark and words; a cut one's runs to the heading's end. Counted by the cells, a long
folder's name pushed the branch to "m", with its chip still the whole name's width, past the
sidebar into the editor (to-do 122, 17 December 2026); the first fix's four letters of the
name read as nothing, and a branch cut at its end lost its distinguishing part (the
ui-expert's review).

A file's icon says its kind, as an icon theme's does: a disc with the letter cut out for Rust
and Python, Markdown's mark, git's diamond, braces for JSON, brackets for a config, angle
brackets for other code, and a page for the rest, each in its kind's colour. Folders are
filled, the same open or shut, since the chevron says which. The tree has a column for the
chevrons before the icons and a line down from each open folder; a file's tab has its icon
before its name. All of that is where there are pictures. In cells every file has the same
mark, a row starts a column sooner, and a tab has no icon.
 The view
itself starts a row down. With the sidebar closed the views go with it, and a button at the
start of the tabs brings both back; in Review it shows Source Control, which stands beside a
review. On a terminal without pictures an icon is block art two rows tall, so there the views
stay on a rail four columns wide down the left edge.

The sidebar has a button of its own, the side pane's mirrored (17 November 2026: it hid only by
Ctrl+B or a second press on the view in front, and nothing said so). It ends the views' row,
in three columns as a view has: a window with its left part filled, the size of the
icons at the top right and on their chip when pointed at, named "Hide Sidebar" with Ctrl+B
quieter after it. Hidden, the button at the start of the tabs is the same window with its left
part in outline, "Show Sidebar". The narrowest sidebar is 26 columns (`SIDEBAR_MIN_WIDTH`),
and since Settings left the views for the bar at the foot (10 December 2026) those hold the
seven views and the button after them, with a column clear at each end
(`SIDEBAR_WITH_BUTTON`), so the button ends the views' row in every window, a 72-column one
too, whose file keeps its 46 columns. Before, eight views took the 26 and the button needed
29, so in a window under 116 columns it stood at the start of the tabs, filled, "Hide
Sidebar", where the one that brings it back stands (decided after 0.11.0's review: a minimum
of 29 took a 72-column window's file 50 px). It still stands there for a drawer narrower than
26 columns, between the rail and the side pane. The narrowest stayed 26 rather than shrink to
the 23 seven views and no button would need: the sidebar's lists are laid out for 26. The edge between the sidebar and
the file is dragged as the side pane's edge is, and what it's dragged to is the width both
kinds of sidebar take from then on (the user, 27 November 2026: long to-do names couldn't be
read in 23 columns). Only the width: its button and the views stay where they are. The edge
stops leaving the file `MIN_MAIN` columns, and the side pane `MIN_WIDTH` of its own where it's
open, and it never goes under the 26. Over SSH the sides are laid out once it's let go, as the
pane's are, with a line in the accent where it would land. Without pictures the rail ends with it, ◧ at the rail's foot, and keeps it
as ◫ while the sidebar is hidden, since there the tabs have no button. Ctrl+B does the same.
Both themes are two surfaces: the frame (the views, the sidebar, the status bar) and the
sheets on it (the file and the side pane, whatever it shows, a terminal too, each with its
tabs). Cards, menus and dialogs are raised over those, and a text box is sunk. Text
has three weights of colour and there is one blue.

The dark theme is herdr's: the default dark look of its desktop app, the preset it calls
graphite, as herdr.dev shows it (the user's choice of 18 November 2026, "make the dark mode
color the same with herdr"; it had deep blue-grey surfaces of its own until then). The colours
are taken from herdr-app's `src/settings.rs`, where every role is worked out from graphite's
palette, and checked against the live mock on herdr.dev; herdr is Apache-2.0 and only its
colours are taken. The frame is herdr's chrome, #101114 (its sidebar, tab strip and status
bar: graphite's background a third of the way to black). A sheet is graphite's background,
#17191d, what herdr's panes stand on. What's raised, a menu, a card or a dialog, is herdr's
popover, #25272b (6% toward white), with a line round it. A page's code block is sunk to the
frame's depth and a text box a step under it, #0d0e11, as a box was before. Where herdr lays white over its ground, Cellix lays the same: a hover at
5.5%, a hairline at 9.4% and a scrollbar at 14%. What's picked is one colour everywhere, the
blue at 16% over its ground, as herdr.dev's picked rows are blue: a list's row on the sidebar or
a sheet (#263041 on the sheet), a palette's or a menu's (#323c4d), Settings' page, and the words
a comment is about on a page (`Theme::tint`). It was herdr's white at 9%, which was 1.10 to 1 from
a hover beside it and read as one; the review of 0.11.0 found both, and the workspace picker and
Settings already picking in blue. A picked row's words keep the text's bright colour on it,
Settings' page too, whose were the accent (on cells, with no wash, the accent still says it). A file listed twice in Agent Context, an instruction the
session also read, is picked only on the row it was opened from. A text box without the
keyboard has a line of white at 20% over a menu round it (`Theme::field_line`), 2.4 to 1 on the
frame: sunk a step under the frame, its fill is all but the frame's, and a menu's line round it
left an empty Replace box nearly gone; Source Control's message box has it too, where it had a
menu's, 1.7 to 1 on the sidebar. A menu is one colour wherever it opens: over a card, the
Comments pane's order menu or a link's, its line and shadow set it off the card, as in the light
theme (decided by the final review of 0.11.0, which found the order menu the one menu a step
lighter than the rest, #3d3f42 where every menu is #25272b). The emoji picker
drops from under the buttons that send what's being written, a row clear of them, onto the pane,
and is a menu's colour as any other: from its own button it covered the hint over them mid-word,
on the card. Text is
#eeeeef; the second weight is herdr's muted, #98999b, six tenths of the way from the sheet to
the text; the third is 0.55 of the way, #8d8e91, since herdr's dim (0.38, #696a6d) is 3.3 to 1
on the sheet and what's read here stays at 4.5 to 1. Dim is kept for what can't be done and
what git ignores. A selection is graphite's #394454. The blue is #76a8ff, the ring round a
focused box #96b2d7. Meaning is herdr's, but for one colour: the spinner in the blue while an
agent works, approval's amber #e3a93e when one needs you (herdr's blocked #f0705f until #131,
when red came to mean a failure and nothing else), green #4cc48c when one is done and for what's added,
a blue #8cbff8 for what changed and graphite's red #dc8c95 for what's removed or failed. A
warning in the problems list is graphite's yellow #d8be87, beside an error in the red: in #f0705f it read as
worse than the error (the light theme keeps its peach and red). A page's Important and Warning
callouts are graphite's magenta #b5a2ce and the yellow. Only the words at the foot that say an
agent needs you take the amber; the file's details at the bar's other end stay its quiet colour
(they took it too, which in a red read as errors). Matches Find isn't on are a wash of the
yellow, 28% over the sheet, 1.9 to 1 (at 18% they were 1.48 and hard to find), and the one it's
on is the blue at 35% with a ring of #96b2d7 round it where there are pixels
(`Theme::current_match`), in a file, on a page, in a terminal and in a list: in the selection's
colour it was 1.2 to 1 from the others. Light, the one it's on keeps the selection's blue and
takes the ring. Two selections, as Ctrl+D makes, are both selections and alike, as VS Code's
are. A diff's lines are washes of that green and of #f0705f, a fifth of the way over the
sheet and 0.36 for the words that changed: herdr's own washes, at 9%, read as grey beside a
review. Code
keeps Catppuccin Mocha's hues (mauve keywords, green strings, yellow types, peach numbers), each
7 to 1 or better on the new sheet, with functions in the blue and comments in the third
weight. A terminal in the side pane has graphite's sixteen colours, as herdr's panes have.

Where `settings.rs` and the site disagree, the code is followed, but in one place. The code
calls graphite's soft blue #96b2d7 the accent (it rings herdr's focused pane) and gives #76a8ff
to an agent that's done, with yellow #e5c07b while one works; the site paints the spinner and
its accents #76a8ff and a done agent green #4cc48c. Cellix's spinner is its one blue, and a done
dot in it would be the spinner's colour, so it takes the site's set, and #96b2d7 does here what
it does in herdr, ringing what has focus. herdr's canvas, #131518 in the 8 px between its
panes, has no surface of its own: the column between Cellix's sheets is the frame.

The light one is Catppuccin Latte's surfaces, unchanged by herdr's, the
editor on base, the sidebars on mantle, the frame on crust and menus white; its text and code
colours are Latte's hues deepened until each reads at 4.5 to 1, which Latte's own green,
yellow and blue don't (the end-to-end design the user approved on 2026-11-12, which replaced
"Latte's own colours for code" of 2026-11-09).
On a terminal, both themes move together so the frame sits on the terminal's own background and
its window padding shows no seam; a Latte terminal therefore shows the light theme a step paler
than Latte (decided with the user on 2026-11-09). So herdr's colours show as they are on a
terminal whose background is herdr's frame, #101114. On any other dark background the frame is
that background and every surface keeps its step from herdr's frame, the sheet 7, 8 and 9 above
it in red, green and blue and a menu 21 to 23: on #282c34 the frame is #282c34, the sheet
#2f343d and a menu #3d424b, and on black the sheet is #070809. The selection, Find's matches and
a diff's washes move with the sheet, or on most terminals an added line would be darker than
the sheet it's on. Text, the blue and the meaning colours stay as they are, but for the quiet
words: where their ground came up toward them they're brought toward the words' own colour
until they read as well as on herdr's (the third weight on #2f343d was 3.8 to 1). The light
theme does none of this and stays as Latte has it. It's all drawn to the grid, so it holds on the cell tier, which
writes every colour as 24-bit; a terminal that has only 256 colours maps them itself, and
graphite's surfaces, being nearly grey, land on separate steps of its grey ramp in their order
(the frame on 233, a sheet on 234, a menu on 235), where the blue-grey ones before them put the
frame and the panels on one. Activity icons span several cells:
shapes on the pixel tier and block art on cells, because a font glyph is too small beside a
real IDE. The highlight behind a selected or hovered icon on the rail keeps 8 px or more from
the icon on every side; it reaches into the rows either side, so the rail sits half a row lower,
its first icon a row from the top, which keeps the first one inside the window.

Sizes are VS Code's, measured in a terminal set to 14 pt, where a row is 18.5 pt (decided with
the user on 2026-11-15, who found everything too small; the Sizes board of the end-to-end
design). Words are seven tenths of a row, 13 pt, where they were three fifths, 11 pt beside 14 pt
code. Small words, a button's, a chip's and both bars', are nine tenths of that, and a section's
heading four fifths. A page's words are the interface's, so they grew with it. An icon beside a
name is 16 pt (`GLYPH`). The top-right actions share Desktop's 16 pt icons and the terminal
button uses the same framed prompt. At 160 columns and above, a graphical window with
room for the tabs gives each action four columns, about 32 pt. Narrower panes retain
the compact strip so the tabs stay usable. Badges follow the icon's upper right corner
as the space between buttons changes. All hover chips in the tab row share one height
(`measures::bar_chip`). The strip stays one row tall in both rendering modes.
A rail icon is 24 pt, on a rail five
columns wide with two rows from one icon to the next, either of which presses it; in cells the
rail keeps its four columns. Code is the terminal's own size and didn't change. Words a sixth
wider leave a name in the sidebar about five letters fewer before it's cut.

A row is 18.5 pt and words of 13 pt nearly fill it, so what's one row tall is sized for them,
and for their tails: words stand with their capitals in the middle of their row, and a "g"
reaches 4 px further down than an "h" reaches up. A text box is seven eighths of its row
(`FIELD_AIR`), the palette's nine tenths, and what's typed in it is raised 2 px (`FIELD_LIFT`),
which leaves a tail as far from the box's foot as a tall letter is from its top; the caret
stands in the box's middle, and what shares the box's line, a search box's switches and the
Find bar's count, is raised with the words. The band behind a picked or pointed row, a
palette's and a menu's, is 33 px of 36 (`BAND_HEIGHT`). A button's words stand by a capital's
height in its chip (`Grid::button_label`, `Paint::Text`'s `span_centred`): a capital's top as
far from its top as the baseline from its foot, in their font ("H"), whatever letters they
have, so every label of a size has one baseline, a row of buttons with it, and tails hang
under it as in any interface, 4 to 5 px over the foot of a button of 38. On Airy rows
the quit dialog lifts its whole row of labels about 2 px so Keep Running has 8 px
under its tails. The buttons and their click targets stay where they were. In the font's line,
as other words stand, "Show Source" had 5 px over its capitals and 10 under, and a card's
"Accept Rewrite" 9 over and 6 under its tails (0.11.0's release check, P2). Centred on its own
ink for a while, each label had its own baseline, and a row's rode high whenever one had a
"p": "Dismiss" stood 4 px under its button's top and 10 over its foot (0.11.0's polish
review); centred by a capital's top to a tail's foot, "Hg", every label without tails stood 2
to 3 px high and segmented controls 3 px over their row's words (the release review of next). A
button in a row of words, at the row's end or on its own, goes down with its words onto the
row's baseline (`Grid::beside_words`), the box moving and not the words: Discard and Keep
on a hunk's heading, Keep and Dismiss on a suggestion's row, Ask Agent, Install. A button by
itself is 38 px, one in a row 30 (32 nominal). A selection's buttons, the conflict header's,
the pane's order, segmented controls and Check My Review stand by it too. A workspace's chip is three quarters of the bar's row, keeps 8 px from the
window's edge where the terminal has no padding of its own, and its words and icons are
raised a pixel and a half in it; a pill in the comments pane is three quarters of a row too,
its words in its middle. An icon inside a text box or a chip is 13 pt (`SMALL_GLYPH`), an
arrow or a × in the Find bar the size of the ones beside names. A panel with a line round it
is drawn on whole pixels wherever it stands in its rows, so the line is one pixel of its own
colour on every side: between pixels it was two rows at half strength on one side and one at
full on the other. On a page, a heading two rows tall stands high enough in them to keep 7 px
over the line that follows, a paper's title over its subtitle. A line whose formula hangs under
it by more than a tail's depth, a fraction of sums, keeps an empty row under it, which the caret
doesn't stop on: it lay over the next line's words. In Agent Context a check has three rows
before it's cut, and a name is cut by what it measures, at the cell its room ends in; the
Timeline's heading is measured in its own small bold capitals before it's cut.

Air from lines (0.11.0's review). Nothing stands within 8 px of a line or a sheet's edge
(`measures::LINE_AIR`: 8 px of a Retina screen, 4 pt), measured from the line and not from a
row: on a row of 50 px a control 39 px tall has 5 px over it, and on the row under a tab row
that was 5 px from the tab row's line. So, where a row has room: a control on a row between
lines keeps the height it has on the terminal's line (a button at a pointed row's end, Show
Source under the tab row, the conflict header's buttons, the chip of the view showing in a
docked pane's header: a panel's `inset`; Show Source stands as far under the tab line as its end
is from the sheet's side, 15 px, and the scrollbar beside it starts `LINE_AIR` under its foot, where
its thumb stood 2 px under it); a tooltip under a bar stands under its control 8 px under
its row's top, where the line it hangs from is (10 px from the line's top), and ends 8 px from
the line down the window's side (`App::tip_end`). It's a layer, and covers the top of what's
under it, the branch's chip on the heading under the views or a minimap's first lines: moved
past them, as it was for a night, the rail's tip and Hide Sidebar's stood 85 px under their
icons and cut a folder's name in half, and a pane view's 60 px under its line (0.11.0's release
review). A pane's tab's tip, a cut name or an agent's context, stands from the tab's start,
inside the pane and 8 px from its lines, and is cut with "…" where it's longer: from the
pointer, the context's ran over the file's sheet's line and to 9 px from the window's side; a
menu that opens on the row under a tab row starts 8 px down it and
takes another row where it needs one (`Menu::hang`), and one dropped from a button stands on
the button's left edge 8 px under its foot (`Menu::under`), the Comments pane's order menu
too, in a menu's colour as every menu is; a submenu's first row is level with the row that
opened it, with every menu's air over and under its rows (`Menu::level`), and its panel stands
right against that menu's edge, its border touching the other's, and casts its shadow down and
away from it, not onto it: nothing of the menu, its border, its round corner or its ground, is
covered. With its shadow on the menu, its shadow darkened 10 px of the other (0.11.0's release
review, B7); 4 px over the menu's edge, it covered the menu's border and cut off its round corner,
and the two read as one shape (0.12.0's release review); a floating panel,
a menu, a palette or a tip, keeps both its sides 8 px or more from the sheets' upright lines,
moving a column along where it would stand on one (`measures::clear_of_lines`): Go to Symbol
and a tab's menu had their left line on the file's sheet's; the Find bar over the side pane
stands a row under the tab line, as it does over a file, ends where the pane's lists' words do,
two columns in, with its box from its edge where it has no chevron, and a sliver of what's
under it either side is cleared. While the match it's on in a terminal would be under it, the terminal is drawn lower, by
the rows down to the bar's foot and a row of air, as VS Code's editor makes room over its first line; the
program keeps its size (#126). A band behind a pointed or picked row stands 8 px in from the sheet's line on both
sides (`measures::band`), counting the half of the frame's column the side pane's sheet starts
in and the line's own two pixels (`measures::line_pixels`; counted as one, Problems' band
stood 7 px from it), in the sidebar's lists too (Source Control's, the Timeline's and Agent
Context's were 0.4 of a column in, 6 px); a comment's card is as far from that line on its right as on its left, a column, as every
card over the side pane is (`PANE_CARD_LEAD`, below); a program in the
side pane keeps the window's last column as air, as its first keeps the half column before the
sheet's edge. A floating panel's grid, the table picker's squares and the math panel's
buttons, stands as far from the panel's top as from its sides, and the table picker's label stands
on the squares' left edge, its capitals 24 px under them and its words 22 px over the panel's foot,
the panel no taller than that: it stood 15 px right of their edge, 59 px under them and 12 over
the foot. A task's box on a page is
square, at most two thirds of the line, in the room a list's marker has, with 9 px before its
words, which line up with every other item's (`rendered::MARKER`). A status message has the
bar up to where the details at its other end are painted, and an ellipsis only where that's
too short. Where a row is the terminal's own line there's no room for this air, and things
stand as they did.

One set of parts, everywhere. A button is one chip, nearly nine tenths of its row and inside it
(four fifths left its words 7 px under its top, which read as cramped): the
primary one filled with the accent, the rest a quiet fill, the least of them plain words (Edit and
Delete on a comment), and each takes a click anywhere it's painted, from one rectangle the painter
and the hit test share. Under the pointer a quiet one stands a second step off what's behind it,
lighter in the dark theme and deeper in the light one, on a card and in a dialog as in a pane
(`Theme::secondary`). A card that asks has its buttons at its right, ending where its words do,
one gap between each and the answer last and rightmost (`App::card_buttons_right`): Never, Not
Now, Install; Not Now, Copy Command, Turn On; Deny, Always Allow Here, Allow; Close, Start
Again. The install and logout cards had theirs from their words' left edge with the answer
first (0.11.0's polish review). Every action that isn't the main one is that quiet kind: Deny beside Allow,
a suggestion's Keep and Dismiss, Review with…, New Workspace and Resume at the foot, Cancel
(the design review of 0.11.0 found Deny and Dismiss as plain words, New Workspace in a picked
row's wash, and hovers in a menu's colour that went darker than the button at rest on a card). In
the dark theme the quiet fill is 20 steps over its ground, about herdr's raised, white at 9% over
graphite's sheet; 14 left Review with… dimmer than a picked row beside it. A row of choices,
Settings' and the New Worktree dialog's, is one track a button tall with a text box's line round
it (`Theme::field_line`; a menu's line was 1.34 to 1 on a dialog) and its ground showing through:
the chosen one is filled with the accent a pixel or two inside the line, the others are plain words, and
one pointed at takes the quiet fill. Each was a
box of the frame's colour, which read as more text boxes. A theme's card on Settings' Appearance
page is the theme as a tiny window, its frame, a sidebar in what's raised and a sheet: with the
sidebar in the frame's colour, as it really is, graphite's surfaces were 1.07 to 1 apart at that
size and the window showed no panels. One
measure sizes them all (`measures.rs`): a button's words keep a column
and a half either side inside its chip, whatever they are, and buttons side by side stand two
columns apart. In cells a button is its words between brackets. Text stands two columns inside
whatever holds it, a panel, a menu, a prompt; a card starts one column from its pane's
edge and is raised over it, as a menu is over the page. Beside the file, the side pane's sheet
starts half way into the pane's first column, so a card there, peek's or the one
asking to start an agent, has its panel start half way into its first column too
(`PANE_CARD_LEAD`), a column from the sheet's edge on both sides (it stood 6 px from it at the
left and 15 at the right); the pane's sheet shows in that half column, whatever stood there (a
terminal's cursor in it showed half of itself beside the card).
A comment's card keeps one inset on every side, `CARD_INSET` in `measures.rs`, 24 px: its words
start 24 px in from its left edge, what stands at its right end (a pill, Edit and Delete) ends 24
px from its right, its first words' capitals are 24 px under its top and its buttons' foot 24 px
over its own (`card_air`). A box inside it, as an agent's rewrite is, keeps `BOX_PADDING`, 16 px,
round its words and over the buttons under it. Its words stood 25 px in beside the file and 34
docked, the pill ended 33 px from the right and Delete 51, and a short card's foot was 44 px
under its last words where its top was 19 over its first. The cards' edges, and the list's head,
stand at the pane's text edge, where every view in the pane starts its words: the docked
Comments started at x27 where the Agents list did at x45.
A dialog's buttons, as a card's, stand on the row after its last control on a row with room,
and a row further down only on the terminal's line, where a button all but fills its row
(`card_gap`): New Worktree had two rows, 62 px, of nothing over its buttons. On a row with
room a dialog ends with its buttons' row, and its parts are raised in their rows, by paint,
so there's as much air over its title as under its buttons, about what its sides have (30 to
33 px beside 34), and 24 px between its last line or control and its buttons
(`measures::dialog_lifts`, `DIALOG_GAP`); a press lands where they're painted. A press
answers with the button drawn under it and nothing else: where a row can't hold all its
buttons, the leftmost that aren't the safe answer (Cancel, or Don't allow where a site asks)
go until it can, so none ever overlap, keys pick only among the buttons shown, and Enter on a
pick left out answers with the safe one. With no safe answer, a row too narrow shows no button
(Codex's batch 8 review, 2). Keys and presses answer against the dialog as that window shows
it (`DialogDrawn`): a window this process draws shows what it draws, and a server's window shows
a layout once its client acknowledges the frame that carried it. Layouts are numbered for the
server's life, never from one again, so an acknowledgement of one question's layout can't name
another's; a layout counts only with a frame that carried it, so a new question drawn in the
pixels already sent gets a whole frame of its own at once. Every Resize, a font or interface
size in the same cells too, leaves nothing shown, and an acknowledgement after it gives only its
credit back. A letter answers only by itself, not with Ctrl or Alt. A window from before 1.27,
which acknowledges as it takes frames (`Caps::acks_shown`), answers by its buttons and Escape
alone, and its dialog says so. Before it shows the question no
key but Escape answers, arrows included; a resize leaves what it showed stale until it shows the
dialog at the new size; a row below the window has no button that answers; and Enter answers
with the pick shown, or a safe one picked since, never with an answer moved to but not yet shown. A letter names the
same button at every width: n the one that says Don't (Don't Save, Don't allow), else the safe
one; y the first; another letter the first button it starts. No letter answers with what can't be
taken back (`Choice::loses_work`, which names every choice so a new one is placed on purpose):
deleting, discarding, removing, reloading, overwriting or replacing a file, ending a review
with its drafts, posting, stopping what runs, undoing a turn, dropping a stash, abandoning a
merge, lasting site access, exporting a PDF over its files, but n's Don't Save, which its button names; those take a press or
Enter (Codex's review of a8cdda61 and its recheck of b57541d0). And an answer that loses work
is taken only once the dialog's buttons have stood on the window, where they are, for 300 ms
(`DIALOG_ARM`): a key or press sooner does nothing but dim its button until then, and Escape and
Cancel answer at once. It closes every path by which a key sent before the dialog was seen
could arrive after its frame was acknowledged (a terminal's input read in slices, a platform
whose look at waiting keys misses some, Desktop's first frame, a resize and a press in one read)
without a fix for each; browsers wait the same way on install and download dialogs. The time
is the window's: a frame names the dialog placement it draws (`Frame::dialog`, the same number
while the buttons stay put), the window starts its 300 ms when it has put that placement on the
screen where the person sees it (presented, not behind another workspace or tab, not under a
layer, not minimised) and starts again on a resize or a hide, and before each key or press it
says how long the placement had stood as it read the input from the system (`ClientMsg::Seen`).
Time with the terminal behind another window or tab doesn't count, though it goes on presenting
there: the clock stops when the terminal says it lost focus and starts again at the first
presenting after it's back, so a key in the read that brings it back answers nothing that loses
work. A terminal that never reports focus counts as always in front: its time runs while it
presents, as before. A local workspace, drawn by the window in the same process, goes by the
same clock, from presenting and not from drawing (`Shown`, which a state window's rows can use
too; Codex's review of bde23a36, 1 and 4). The time starts not at the presenting itself but at
the first look for input after it that finds none waiting, the poll after presenting or a read
that empties what was waiting, so input typed before the dialog showed and read late, as when
the loop was held up writing a frame, is never counted as having seen it (claude-5 on #138). An
input is timed by when its read began, the earliest it can have been read, and not when it's
dispatched (2). While a dialog is timed, a read with a resize anywhere in it, or after which the
terminal's size is no longer the one drawn, leaves the dialog unseen before anything in it acts,
so a press the terminal sends before saying it resized answers nothing (3); the terminal is
asked its size only then, as it's a system call per read. A resize the terminal hasn't said at
all yet, as over SSH where the window change may follow the bytes, can't be seen: the press
then lands on the layout Cellix still shows.
The server takes an answer that loses work only where that placement is the one it shows and
the time is 300 ms or more, so input held up on its way is never older than what it answers
(Codex's recheck of 0163907a). A window from before 1.27 keeps the server's clock. A frame
drawn without the dialog, as under the window's layer, hides what was shown of it, and a resize
to the same display sends a whole frame so the dialog shows again (Codex's recheck of ad643bff).
Unit tests run `App` with no wait unless they arm it; the binary always waits. With a row
empty over the title and one under the buttons it had 65 px over and 54 under, and its buttons
17 px under its words. A card in the window's corner, the
logout notice or the offer to install a language's server, and the cards over the side pane
(a stopped session's, an agent asking to start another), starts and ends inside its first and
last rows, and is a dialog in a corner: on a row with room its words are raised so 24 px stand
between them, or the box of a command, and its buttons, and its panel starts and stops so its
title's capitals and its buttons' foot have the air its sides have, 24 to 32 px
(`measures::card_parts`); they had 21 over and under and 17 or 11 over the buttons. On the
terminal's line a row stands between its words and its buttons. Its words wrap inside it, and
it stands inside one sheet, never across the line between the file and the pane
(`App::corner_frame`). Every floating card keeps 24 px of its ground inside its line on all four
sides, 26 from its edge with the line and the blended pixel inside it (`App::card_room`): its
panel half a column into its first column (`App::card_lead`), so its words' ink is 24 px in,
its buttons painted right of their cells so the last ends as far from its right
(`App::card_button_nudge`), its title's capitals 24 px under its top and its buttons' foot 24
over its foot, and a command's box on those insets, ending where the buttons do, with the
command 12 px into it (`COMMAND_PADDING`), as the Ask card's question's field is, with what's
typed 12 px into it: a column into the card's cells it stood 20 px from its line (the release
review of 0.12.0, q1-ask-field). The agent's name over an answer ends there too, where two
columns in it ended 37 px inside the line (q4-ask-follow-up). The install card over the file had 32 px and 29, and
over the pane the buttons ended 32 to 34 px from the right; 12 px outside the words, the box ran
22 px past them (the release review of next), and 24 px from the edge, the buttons kept 22 of
ground. Over the side pane every card is the asking
card's: a column in from each of the pane's sides however wide it is, so it stands about 16 px
from the pane's lines. The asking card's mark beside its title stands taller than the title's
capitals, so that row goes down 4 px.
Two columns in and capped at its width, the install, logout and stopped
cards stood 24 px from the pane's left and 33 from its right with their words 33 px in
(0.11.0's release review). A card in a sheet's corner ends on the sheet's last row and is
painted part of a row lower, so its panel's foot stands as far over the line at the sheet's
foot as its side stands from the sheet's side: 16 px over the side pane, about 32 over the
file (`App::card_drop`), where a row has room; a press lands where its buttons are painted. They ended a row higher
and floated 79 px over the pane's foot (0.11.0's release check, P6). The rows its round ends are on
keep the colour of whatever each cell lies on, since the corner can be over the file, the side
pane and the line between them, and that colour is painted over them, so a page's words under
the card don't show their tops over it. Its panel's top and bottom are moved to the nearest whole
pixel, which keeps those two lines as sharp as its sides'. A bar that holds a text box, the Find bar
and a prompt, keeps a quarter of a row clear above and below its rows, which only paint can show,
and a box's text starts a column inside it; a prompt's question and box are raised so its box's
foot is as far from the bar's as the question's capitals are from its top (they were 10 px and
19). What a box holds stands in its middle the same way: the symbols panel's last line as far
from its foot as its buttons from its top, peek's card as far from the pane's foot as from its
sides (reaching part way into the pane's last row, `Grid::exact_fill`, since a panel shorter
than a row is stood as a control), a chip's mark and words with the same air either side (the
branch's, New Workspace's "+"). A section's heading is small, bold, quiet capitals
wherever it is. Nothing is as wide as its panel for its own sake: Commit and Sync are as wide as
their words, from the panel's text edge, where Commit had filled the sidebar. In a list of many
rows an action is words in the accent until its row is pointed at, then a button: Install,
beside the language servers. Every list in the side pane starts a row under its tabs, and the
pane's first tab starts flush with the pane, as a file's does with its sheet. Settings has one box that looks through every page, where only its Keyboard page
had a search of its own: what fits is listed in one column with each row's page named beside
it, the pages at the left count what was found on them, and a row works there as it does on
its own page, a switch, a choice or a command's keys. These came from the end-to-end design (canvas PLJ1YE4pkaPSHEfKwBv42N, version 7)
and the measurements taken of every surface before it was applied: buttons had from 1.4 to 3.6
columns of room and stood one apart, and a menu's text stood one column in while a dialog's
stood two. Every sidebar is one width,
Review's list too, with the same title row: its name in small quiet capitals, two columns in.
A tab is one shape, in the editor and in the pane: the strip is the frame's colour, and the
tab in front takes the colour of what's under it, the sheet or the pane, with the accent's
line along its top. One behind is its name, brighter under the pointer. A menu open takes the
pointer: nothing under it, or beside it, is lit while it's open, where the Agents list's row
under the + menu lit as the pointer crossed the menu; the menu's own rows go by where the
pointer is over it. A menu that drops from under a line, a tab's and the pane's +'s, stands
8 px clear of the line's far side (a line is two pixels thick on a Retina screen; counted as
one, a tab's menu stood 7 px from it and the +'s on it), and one from a button 8 px clear of
the button's foot (`Menu::hang_under`); with no rules to take what whole rows leave over, a
hung menu keeps the rows it would have had and the drop comes out of its air, where another
whole row shared over and under gave Review with… 56 px to its words against every other
menu's 40. What an overlay stands over is cleared of its paint first (`Grid::clear_paint_in`),
words set to the right by where they end: judged by a guessed left end, four units a letter, a
row's count at the right of the Agents list was taken to start outside peek's card and showed
through it (#199). Overlays sit on row lines: a menu
is whole rows, with half a row of air over its first row and under its last in every menu and
half a row at least for each rule, its hover band clear of them; where whole rows leave half a
row over, which an odd number of rules does, the rules share it, never the edges (they had a
quarter of a row or half by how many rules there were, 26 px from the edge to the words in one
menu and 39 in the next). A row that can't be picked and says why, an agent not installed, has
its name and its note in one colour, readable and quieter than a row that can be picked
(`Theme::unavailable`): the quiet words' in the dark theme, Latte's subtext0, #6c6f85, in the
light one, whose quiet words are all but its text's. Dimmed past its note, the name read as less
than "not installed". One that can't be picked and says nothing is dimmed. A menu that marks the one in use, the Comments pane's order, has its check in
a column of its own, as an icon is, so every row's words start in one place. It drops from the bottom edge of what opened it; a tooltip is one row, on
the row under its icon. A tip longer than the room it has, as an agent's tab's on what its
context holds, goes on to a second line, the terminal's line under the first, broken at a " · "
where one leaves the first line within the room: cut on one line it lost what it said last,
"right-click to open the tra…", with 48 px empty after it (0.11.0's release check, P7). Broken
there, the second line is a phrase of its own and starts with a capital, "Right-click to open the
transcript" (the release review of 0.12.0, 64-transcript-tab-hover). While a
tip's box is its words' ink, ascenders, brackets and tails (`measures::TIP_INK`), with
`LINE_AIR` and its line over and under it and a pixel for the ink's half pixel under the row's
middle (`measures::tip_box`): 43 px of a row of 50, drawn exactly there (`Grid::exact_popup`),
where a panel shorter than its row is otherwise stood as a control, 39 px, which held the words 7
px under its line and 6 over its foot (the release review of 0.12.0, 64, 166, 13-quit-hover,
105). While a
tip covers the side pane's terminal's cursor, the cursor goes: a tip covers the row under its
line but the top 10 px of it, and a sliver of the cursor stood on the tip's edge (R4). Nothing
covers part of a row. A tip's corners are round over plain ground: where a letter of the cells
is under one and nothing painted covers it there, that corner of the square the tip stands in
is filled with the cell's ground first, since a pixel of the prompt's "$" stood at the corner
of the tip under a cut tab (166). A colour under a corner still shows past it. The side pane's
program starts on the row under its tabs, whose line is that row's top pixels, and a cell is a
whole row tall, so its cursor stood on the line (58, T8). Where a row has room, the first row's
top is painted the pane's ground `LINE_AIR` past the line, short of its words' capitals: 10 px
of a row of 50, so a cursor or a coloured cell there stands 8 px under the line, a little
shorter than on the rows under it. The cells don't move, so rows, presses and the cell tier
are as they were, and on the terminal's own line there's no air to give. A palette (Quick Open, the commands, and
every list that asks with a field) is whole rows too: the field's row, one row of air, and its
list. The field is a box, as the Find bar's and a prompt's are, nine tenths of its row as the
canvas draws a field, a column in from the panel's edges where the picked row's band stands
too. What's typed starts where a row's words start: in a list whose rows have icons (files,
symbols, folders) the field has the search icon over theirs and its words after it, and in a
list of plain rows (the commands, branches, tasks) it has no icon and its words stand over
theirs, as VS Code's do. The hint starts where typing will, with the caret just before it,
and the caret stands just after the last letter typed. A box is sunk into what holds it: where
the text box's colour is the panel's own, as both are white in the light theme, the box is a
step from the panel toward the words' colour (`Theme::popup_input`). It took the sheet's colour
until a light terminal's pictures showed the sheet moved to white as well. The row of air is shared out so that the box stands as far under the
panel's top as the first row's band stands under the box and the panel's foot under the last
row's band, 0.43 of a row each: the field is painted a third of a row down its own row and the
list as much up theirs, which only paint can show, and a press lands on the row painted there.
In cells the field has the first row, the list starts on the third, and the picked row's colour
is in its cells. It was a field with no box and a line under it, 18 px from the panel's top and
30 from the line, which read as off-centre (the user, 2026-11-14), with the list hanging from
the line and nothing under its last row. The list keeps a row when nothing matches, which says
so, so the field never moves as the list empties. A list longer than its twelve rows scrolls:
it follows the picked row, a group's name or rule coming with the first row under it, Page Up
and Page Down move a screen less a row, and the wheel moves it two rows a notch wherever the
pointer is, leaving the pick where it was. A thumb 4 px wide in the middle of the column between
the band and the panel's edge, lighter than the edge's line, shows how much there is and how far
down this is; in cells it's half blocks in the panel's last column. Rows that arrive while a big folder is still being walked don't move what's
being looked at. The field is a text box like the others, a `field::TextBox`, which a comment's box
is too, a press puts the caret at the nearer edge of the letter pressed, and a query longer than
the box shows the part the caret is in. A press anywhere in the panel that isn't on a row to pick
leaves it open.

Every box is one editing core, the file's own: a `field::TextBox` is a `cellix_core::Buffer` and
its `Selections`, so a box and the file agree on what a letter, a word, a line and a selection
are, and move through one table (`field::motion`, which `Editor::run` uses too). The comment
composer and a reply, Ask's field, the commit message, the palette's field, the emoji picker's,
a prompt's (Rename tab, Rename Symbol, Go to Line, a file's name, a stash's message, Save Review
and the rest), the Find bar's two, the Search sidebar's two, Settings' filter and the New
Worktree dialog's all are one. Until 23 November 2026 a box was a `String` and a caret, with no
selection "by design" (the user: "I cannot do shift scan with arrows … We need the same writing
capabilities everywhere in the app"). Now every key does in a box what it does in the file, in
each form a terminal sends it: Shift with each move selects (a letter, a word with Option or Ctrl
as `ESC b`/`ESC f` or `CSI 1;3D`, the line's ends with Home and End or Cmd+Left and Right as
Ghostty sends them, the text's ends with Ctrl+Home and End, a line up or down in a box of
several), Ctrl+A selects all the box's words (it went to the line's start, as a Mac field's
does), what's typed or pasted replaces what's selected and Backspace and Delete take it, Ctrl+Z
and Ctrl+Shift+Z or Ctrl+Y undo and redo as the file groups them, and Up and Down keep the
column they set out from. Copy, Cut and Paste are the app's, which has the clipboard
(`App::box_clipboard`): with something selected in the box that has the keyboard
(`App::focused_box`), Ctrl+C and Ctrl+Shift+C copy it and Ctrl+X cuts it as Delete would, so the
box does what it does after any edit; with nothing selected they do what they did. Enter, Esc
and Tab are still each box's own. The selection is drawn as the file draws its own, the
selection's colour behind the words (`palette::box_selection`), and the caret where it was made
to. A table test sends the same keys to a one-line file and to each kind of box and compares
words, caret and selection (`every_key_does_in_every_box_what_it_does_in_the_file`).

Desktop and terminals that report Command tell it apart from Control for
navigation. Cmd+Left goes to column zero, Cmd+Right to the line’s end and
Cmd+Up and Cmd+Down to the document’s ends. Shift extends the selection.
Home keeps its first stop at the indent. Option+Left and Option+Right move
by word. Cmd+Backspace deletes to column zero. An agent’s terminal gets Home
and End, or Ctrl+Home and Ctrl+End for the whole document, with Shift carried
through. At a shell prompt the plain line motions use Ctrl+A and Ctrl+E.

The mouse in a box is the file's too (`App::box_mouse`): a press puts the caret at the nearer
edge of the letter painted under the pointer, a drag selects from it, a second press selects the
word and a third the line, all of a box of one line, and Shift with a press selects from the
caret. Each box says which byte a place is (`App::box_place`: `palette::input_press` for the boxes
`palette::input` draws, and the palette's, Settings', the commit message's, the emoji picker's,
the comment's (`threads::input_place`) and Ask's own), and a drag that leaves the box goes to the
nearest place in it. Until 23 November 2026 the comment's box and Ask's took no press at all.
With something selected the caret stands on the selection's edge (`palette::caret_nudge_in`, with `selected`).

A box of one line gives its words afresh with its caret as far from their end as it stood
(`TextBox::set`), so one opened with words in it, Rename tab with the tab's name, has its caret
at their end; Up and Down aren't its own (`TextBox::line_key`), they step through matches or
move what it's over. What's pasted goes in at the caret, and a press puts the caret at the
nearer edge of the letter pressed
(`palette::input_press`). `palette::input` draws the caret where it stands, and a text longer
than its box shows the part the caret is in (`hidden_before`, shared with the palette's field),
its words cut a column short of the box's far edge. Painted, the caret keeps clear of the
letters either side of it (`palette::caret_nudge_in`, which the palette's field and Settings' filter
share): just past the ink of the letter it follows where a space or the end comes next, in the
middle of a space it follows, and centred on the edge between two letters, the only room there
is. Placed 0.1 of a column before the end of the letter it followed, it stood 1 px from a "p"
after it and ran into an "r"'s arm before it at the end ("orden", the ui-expert's review). In
cells the caret is in the cell typing goes into. A box being written in takes Ctrl+W, as a shell and the
comment composer do, for the word before the caret, and the tab under it stays: until 20
November 2026 Ctrl+W closed that tab from the palette, a prompt, Find and the Search box. Ctrl+Q
quits from anywhere. Settings' filter is the exception, since typing anywhere in Settings goes
there without its having the keyboard: the deletes edit it whatever has the keyboard, the arrows
and Home and End move along it only while no control has the keyboard, and Ctrl+W closes
Settings as it closes any tab (the user's word). The emoji picker's plain arrows move among
the emoji, so its field takes every other key a box takes (Shift and Option with the arrows,
Home and End, the deletes, undo). The commit message wraps in its box as a
comment does (`threads::wrap_spans`), spaces kept where they were typed, and shows the rows up to
the caret's.

Every row to pick is drawn one way (`palette::Parts`): an icon where its kind has one, its
words, something quieter after them at 85 percent, and something at its far end, which the
words stop two columns short of. What's set smaller is dropped a pixel to stand on the words'
baseline, and on the picked row's band it's halfway between the quiet colour and the words',
since the quiet colour is too faint there and the words' own made a folder as loud as its name. A file is its icon in the colour the tree gives its type, its
name, then the folder it's in, as VS Code lists one: the name is what's looked for and a long
path used to lose it. A path too long for its room keeps where it starts from, `~` or the
root, and its end, and loses whole folders after its start behind a "…", `~/…/parent/name`,
the cut always at its left, here, in the welcome page's Recent and in the list of workspaces
running here (`palette::path_cut`); past that its name loses its start. Cut by letters in its
middle, the "…" fell somewhere different in every row and through a folder's name. A symbol is its kind's
icon, its name, what it sits in, and its group or file; a command its name and its keys; a
task its name and what it runs. The row's icon and words stand under the field's own. The
letters that were typed are picked out in the accent and bold (`picked_out`): where they stand
together, at the start of a word for choice, there; otherwise in order, from the end of a path
so the name is tried before the folders. That's a second reading of the match, for the eye,
and the ranking is still `fuzzy_score`'s. The picked row of a file says the place typed after
its name ("line 120"), which is where Enter opens it.

Before anything is typed, Quick Open lists the files last looked at, up to eight, under
RECENTLY OPENED, and the folder's own under FILES: those brought to the front in this run, the
last first, then the ones the folder had open before (`recent.json`), without the file in view.
The one before this is the first row and so the picked one, which makes Ctrl+P and Enter the way
back and forth between two files, as it is in VS Code. The walk leaves those files out of what
it lists after, so each is there once. Typed, the groups go and the ranking is the match's, with
a recent file ahead of another that matches as well, being earlier in the list.

The command palette does the same with commands: the six last run from it under RECENTLY USED,
the last at the top, and every other command under OTHER COMMANDS by name, as VS Code has them.
Only a command picked in the palette counts, since one with keys that are used never needs
the list. They're kept in the folder's `state.json` with the tabs. With none run yet the list is
every command by name, with no groups. A command's title is its category and its name, `Git:
Stash Changes`, as VS Code's are, so by name a category's commands stand together: Agent,
Comments, Document, Edit, File, Format, Git, Help, Merge Conflict, Navigate, Notebook,
Preferences, Search, Tasks, Terminal, Track Changes, View, Workspace. The Keyboard page lists
them under the same categories, each a heading in small capitals with a rule after it, as a
group in the palette is headed, with its commands under it by name alone and an empty row
before the next: a title in every row left a fifth of them shortened in a 120-column window on
a terminal without pictures, and a name alone has the column to itself. Scrolled into a
category, its heading stays on the list's first row. In cells the rule is a run of dashes.
What the page's filter finds has no heading over it, so it keeps its whole title. What's typed is looked for in the name first and scored as it was before
there were categories, so the letters a category happens to share don't rank a command. A
category typed before a space narrows to it: `git st` is Git's commands with "st" in their
names and `git ` is all of them, in the list's order. Failing both, the letters anywhere in the
title. A command loses nothing for a long name, as a file does for a long path, so commands
that match alike stay in the list's order and a category's stay together. The name alone is what settings and a folder's state
knew a command by, and still means it (`palette::goes_by`); keys set on the Keyboard page are
written under the title and the old entry goes. The list holds the commands that have something to act on now (`App::can_run`, in
`app/available.rs`), as VS Code's does by its `when` clauses: each is the test the command's own
handler makes before it does anything, or the one a menu greys it by. A command is left out
only when what it needs is known to be missing. What can't be told without reading the disk
again stays and says what's missing when run: a project's tasks, the folders opened lately, an
agent's turns while Review is closed. Whether there's a repository, a merge under way and
anything stashed are asked of git with the rest of the look at the disk every couple of
seconds, and until the first answer the commands that turn on them are listed. Keys run a
command whether it's listed or not. `>` typed first in Quick Open is the same list, the
sign staying in the field as `@` and `#` do for symbols, and taking it away lists the files
again. The hint names all three and `:line`, in as few words as the field's cells need.

Quick Open reads a path the way it's copied, since the file a person wants is most often one
an agent or a compiler has just named. What's pasted is cleaned of what it was copied with
(`palette::pasted_path`: quotes, backticks, brackets, a `file://`, an agent's `@`, a full stop, a
compiler's message after the place, and the words round it when it's a sentence that names a
file). What's typed or pasted is then split into a path and a place (`path_and_place`: `:120`,
`:120:8`, `:120-140`, `#L120`, `(120,8)`), and the app reads the path from the workspace's
folder, from the top of the disk, from `~` or after a diff's `a/` and `b/` (`App::file_named`). The
list is matched against the path as the list writes paths, and a path that names a file that's
there puts that file first, whether the walk found it or not: the walk leaves out what
`.gitignore` names, can't reach outside the folder, and in a big tree may not have got there.
Enter opens the picked file at the place. VS Code does the same with `file:line` and with whole
paths. A list or box that's open has the keyboard, so it takes what's pasted, by the terminal
or by Ctrl+V, before anything written under it does. Ctrl+P is one of the few keys that leave
the side pane's program (with the commands, Find, the pane's own keys and Quit), as it's one
VS Code keeps from its terminal: the file an agent names is wanted while the keyboard is still
in its chat. A file picked from Quick Open takes the keyboard.

Open Recent shows the server machine’s other recent folders first, then its recent files.
Wire 1.94 gives each window its own list of display names. The window filters those names
locally and returns the list number and the chosen row. The server checks that the entry is
still a file or still a folder and sends the result to that window alone. A later change
in the order of the history leaves an open picker’s choices in place.

Run Project Command groups the workspace’s commands by source and puts recent runs first.
On wire 1.93 each window filters its own list. Picking a command sends the request and row
numbers back with the terminal size. The workspace checks the command and folder again,
so editing a task while the picker is open requires a fresh choice. Even a short command
starts at the pane’s width so the last words of its output wrap into view.

A running command can be stopped and run again only after confirmation in the requesting
window. Cancel is the default. The answer applies to that particular run. A restart waits
for the process to exit and rechecks the command. The new tab and the result message go
to the requesting state window. When the editor is visible it keeps the keyboard.

Git has two places. Source Control in the sidebar decides what goes in: a message, staged and
unstaged files, Commit, and Push or Pull, as in VS Code. Review reads what changed, hunk by hunk,
and takes over the explorer's width unless Source Control is showing, in which case it stands
beside the panel with no list of its own.

A hunk of the working tree has Keep, filled, and Discard, quiet (the person's tour of 13
December 2026: against the last commit Accept didn't say that it staged, and a rejected hunk
couldn't be brought back). Keep stages the hunk and says so, and its heading then says Staged.
Both routes wait until this window has shown the whole hunk at the current revision
before Keep or a proposed hunk’s Accept takes a press (#252). Scroll through a tall change
and return to its heading. Skipped frames and covered lines earn no credit. After a reflow
only complete rows carry over. The button stays muted while rows are missing. Discard,
Reject and the separate whole-file proposal controls keep their own rules.

Keep checks the exact file on disk and the index entry Review read (#270). A second press
can only keep the same span. A partial index must match the complete base with a known
combination of hunks. When a kept change is edited again, Review can still stage a separate
hunk using the spans it wrote, while the base and the staged contents remain identical.
Git compares the original blob under its index lock before writing the replacement.
A file git changes as it's staged, by a filter, `ident` or another encoding, isn't staged by Keep:
a hunk would go in unfiltered. Keep sends the person to stage the whole file in Source Control only
where the attributes on disk and those staged agree and the filter has a command here. Otherwise
that could store the file unfiltered too, so it says to check the attributes, or set the filter up.
Discard asks why, as Reject did, leaves the answer for the agent, and writes the file without
the hunk; a one-row card over the cards then says "Discarded “…” in <file>" with Undo at its
end, where a hunk's Keep stands, whatever file is shown, until it's undone or another discard
takes its place. Undo, or Ctrl+Z while Review is in front, writes the file back and takes the
note for the agent away, only while the file is still as the discard left it. The check
distinguishes an empty file from an absent or unreadable one. Discard, Undo and a line's
undo use the same checked replacement as Source Control. They refuse a substituted link
and protect unsaved edits. A reason is queued only after the write succeeds. An agent's
proposed edit keeps Accept and Reject, which it shares with the proposal's own title.

Cellix often lives in a pane beside an agent, so width decides the layout. Under 70
columns the activity bar goes, the sidebar becomes a drawer over the code, splits collapse
to the focused pane, the status bar keeps only what fits, and review stacks changes.
Under 80 columns, about what Claude Code leaves Cellix beside its chat, the layout is made
for that width rather than squeezed. Between 70 and 119 columns with the side pane open, the
sidebar stands aside so the file and the pane keep their room; a view opened from the
palette, the rail or the tabs' button comes as a drawer over the file, stopping at the pane's
edge. The drawer is a panel of the frame's own, from under its views row to its foot, with the
pane's edge and its own 2 px rule showing where it stops; it closes on a press elsewhere, when
the pane closes, or when the window has room again. The five panel icons lead the side pane's header, as
VS Code's panel shows its views, with the one showing named and no tab of its own. The top
right keeps one icon that shows or hides the pane. Tabs out of view are
counted at the ends of the strip ("‹ 2 more", "3 more ›"), and each count lists its tabs. A
count is a chip with 14 px of air either side of its words, and the one at the strip's start
stands 8 px in from the sheet's edge (it stood 3 px from it, with 24 px after its words). The wheel over the file's strip of tabs moves it sideways, a tab a notch, when they don't all
fit, as VS Code's does, with the counts at its ends following; the tab in front stays in
front and may go out of view, until another is chosen, which brings the strip to it. With
every tab in view the wheel there does nothing. The side pane keeps every tab in view, cut
short as it must, so there the wheel only steps from tab to tab where the tab in front shows
alone with its chevron, as moving the strip would bring the next into view.
Where there are pictures, every tab, a file's and the side pane's, has one anatomy, measured
to the ink (`measures::TAB_MARK` and its neighbours): about 17 px before its mark, 8 px from the
mark to its name, 12 px from its name, or from what its agent is doing, to its ×, and as much
after the × as before the mark, whatever the tab shows (0.11.0's final review, P12: a file's
tab was 21 | icon | name | 51 to its × | 13, and the air after a pane tab's × ran from 9 px on
a working tab to 25 on an idle one, since its slack was shared as the tab stood with nothing to
say). Each tab is as wide as what it paints: the lead, its mark, its name, how full its agent's
context is, what it's doing half a cell (8 px) after that, and 12 px, its × and its air; its
columns round away up to 5 px of that air, so a sliver doesn't cost a neighbour a column, and
what its whole columns hold past what it paints is shared in thirds, before the mark, before the
× and after it, so each is 17 to 21 px (halved at its ends, the air before a mark ran from 16 px
to 24 by tab); while it shows what its agent is doing it has two whole columns more for that,
so its share, and its name, don't move as its agent starts and stops. A file's tabs abut, as
the pane's do, where a column stood between them and an unselected tab's name stood 110 px
from the next one's icon. The Settings page's tab has the mark its button has on the bar at the foot. A tab
behind keeps its ×'s room, as VS Code's do, so a tab doesn't move as it's pointed at, and two
tabs behind the one in front, a file's or the pane's, whole or cut short, have a hairline
between them, so that room reads as the tab's own (the tab in front is its own shape). Between
two files' tabs the line stands in the middle of the air between what the first paints, its
name while its × shows only under the pointer, and the next one's mark, and not beside a tab
under the pointer, whose × and its chip stand there: at their edge it stood 55 px after a name
and 16 px before the next mark (0.11.0's release review, m4). It's measured to the name's last
letter's ink, which its measure runs about 3 px past (`measures::WORDS_RUN_ON`): from the
measure it stood 37 px after README.md and 32 before PLAN.md (0.11.0's release check). A tab
behind keeps its ×'s room, so the line stands about 34 px from either, and couldn't be nearer
without the tab growing under the pointer (decided with the user, 2026-11-19). A tab dragged
along the row has its bar where that line would stand, and before the first tab in the middle
of the air between the sheet's line and its mark: at the strip's start it stood on the sheet's
line, which read as the line lit (R5, 97). The chip under the pointer on a
file tab's × is about 30 by 28 px round the ×'s ink, kept at that height on a taller row, 8 px
and more over the line under the tab in front; grown to the row's chip it was 37 px, its foot 3
px over that line. Counted in letters, as cells count them, a tab
was nearly twice what it painted, and two tabs, an agent's and a terminal's, were enough to
cut the row short with 200 px to spare, which took the + away (found in 0.11.0's tour). So
the + stands a cell after the last tab whenever the tabs and it fit, and its menu is in reach;
it gives way only when the row truly overflows. With the button that maximizes the pane right
after it, the + stands in the middle of the air from the last tab's ink to the button's, by
what's drawn: the ×'s of the tab in front, and what a tab behind draws, whose × shows only
under the pointer: at the start of its columns it stood 39 px after a tab's × and 34 before the
button (0.11.0's release check, m1-agent-tabs), and by the room a tab behind keeps for its ×,
79 px after its spinner and 47 before the button (the release review of 0.12.0, 172). A name is never cut mid-letter: it's whole
while the tab has the width it paints, and only short of that ends in a "…" at its measured
width. A tab in front, or under the pointer, has its words in the text's own colour, whatever
its program is doing; one whose program ended says so by its mark, dimmed. Behind, they're the
tabs' quieter words; in the light theme a step quieter than its other quiet words, #686b81
against the front's #4c4f69, as VS Code's light theme has them, where they were 1.1 to 1 from
the front's and a tab behind read as the one in front (0.11.0's release check). The screen's text,
which the tour and the tests read, holds as much of a painted tab's name as its columns do: its
× in its last column, what it's doing and its context before that. On cells a tab is its
letters and the columns round them, as before.
A side pane whose tabs don't all fit before the icons at the top right keeps every tab in
the row. The one in front, a tab in the shape every tab has, hugs its measured name and its ×, with none
of the slack a tab has when there's room, since that slack is what would cut its neighbours.
Where the marks of those behind leave it too little room, its own name is cut short too, with a
"…" and its " (2)" kept, down to three letters, and its tip names it whole; what its columns
hold past the cut name is shared by its two ends, so they keep a whole tab's air. Kept whole, a name
taken from what was asked ("Fix the login redirect… (2)") sent both tabs behind it and the +
into the chevron's list with 141 px empty, and "Claude Code" beside a terminal left no room for
the button that maximizes the pane (the release review of 0.12.0, m1-agent-names, w0-infra).
Those behind it stand as names alone, half a column of air either side, whole while they
fit and then cut short with a "…", sharing the room evenly as VS Code's shrink mode does: each
shows the same number of letters, as many as fit; one whose whole name is shorter keeps it and
leaves the rest to the others; and what whole columns leave over goes a column at a time to the
tabs cut short, as air after their names where it would hold a letter one has and the others
haven't, so no room stands empty after the + while a name is cut. A name cut short keeps three
letters at the least, or two where the third is a space; one or two letters and a "…" ("p…",
"pr…") said nothing its mark doesn't (the release review of 0.12.0, 14-agents, m1-agent-tabs).
No tab is at its mark while another shows any of its name: where three letters each have no
room, they go to their marks together (the user's choice, 2026-11-19; the widest gave a column
at a time, and Gemini CLI went to its mark while Claude Code kept "pricing p…", 0.11.0's release
check, R3, and then, one going to its mark first, "pri…" with the room it freed after the +). Two of
them side by side have a hairline between them, in the middle of the air from the ink of one
to the ink of the next, as between two whole tabs behind, so what
one is doing at its end is never read as the next one's. Its mark and its name stand where
they do while it's in front, so neither moves as it's brought forward: cut short, the first
tab's mark stood 5 px nearer the pane's edge than in front (0.11.0's release check, A7). A
spinner stands about 16 px from its end: at 10 and 11 px either side of that line, two read
as one (0.11.0's release review, m1-agent-tabs). A dot follows the name as on a whole tab,
in the middle of the room a spinner would have there, about 14 px to its ink, and what the
tab's last column has to spare is after it: at the tab's end, the spare room stood
between the name and the dot, 33 px, and the dot read as the next tab's (0.11.0's release
check, m1-agent-tab-done). Short of three letters and the "…" each, the
tabs behind are cut to their marks, and what their programs are doing beside them: the mark in the tab's
middle with the same air either side, about 16 px to its ink, in three columns, or five with
its state, and under the pointer a chip that's exactly the mark and that air (it kept a chip
five columns wide with the mark at its left, 16 px before it and 47 after). Side by side, tabs
at their marks have the same air from one's ink to the next one's all along them, and half of
it at either end, so the line between two stands as far from both on every one: each centred in
its own whole columns, the air beside the lines ran 14 to 21 px, by how each one's columns
rounded (the release review of 0.12.0, m2-agents-urgency). The first tab in
the row has the sheet's line just before it, and takes what it needs, a column more, for its
mark to stand in the middle between that line and its end with its chip 8 px from the line
(the user's choice, 2026-11-19: in three columns it read 22 | mark | 14 from the line, and
centred its chip would have come 4 px from it; 0.11.0's release review, A4), where the row
has that column; where it hasn't, every tab staying in the row comes first, and the mark
stands in the middle of its three (three agents in the tour's narrow window). Every tab has a
mark, and marks tell tabs apart, as herdr's narrow tabs do; letters come back, to every name
alike, as room allows. On cells a view's tab, a name elsewhere, is cut to the
letter its icon has at the top right. The + keeps its place after the tabs while any tab is
cut rather than listed, and the button that maximizes the pane its three columns, a column
after the + and no further than the end of the pane's part of the row: the names behind are cut
to their marks, and the one in front to three letters, before either gives way. Where tabs at their marks leave room, it falls after the
button, so the + stays in the middle between the last tab's ink and the button's: kept at the
row's end, the button stood 70 px after the + against 39 before it (the release review of
0.12.0, m2-agents-urgency, 71-sample-changes-row-narrow). With
the button gone, the +'s own last column of air may be the column kept clear before the icons
at the top right, which is air too: three agents in a pane of 44 columns were a column short,
and showed the tab in front alone with 154 px empty (0.11.0's release review,
m1-agent-tabs-narrow). The
+ gave way whenever the names had less than three letters each, which left a row of agents
with nothing to start another from beside it (0.11.0's final review: 167, 131,
m1-agent-tabs-narrow, 173-peek-narrow), and the button with it, though inside Claude Code,
where Cellix has at most 45% of the window and its side pane opens 40 columns wide, the user
had no other way in sight to give the pane the window (decided on 2026-11-16). The button
goes in one case only, a row whose tabs fit, those behind at their marks and the one in front at
three letters, with the + only without it, since every tab staying in sight comes first; the
columns it leaves go back to the name in front, and a double click on a tab maximizes there as
anywhere.
A tab behind has no ×, so a click anywhere on it brings it forward, and a cut name is a hover
away. Only when even the marks, the name in front at three letters and the + don't fit does
the row show the tab in front alone,
with a chevron that lists every tab and what + would start. The icons stand three columns
apart on their row's own ground, and nothing runs under them.
A program's tab in the side pane has its mark before its name, where a file's tab has its icon
and at its size: Cellix's own marks, never a vendor's logo. Claude Code's is an eight-line
burst in a warm clay, Codex's a hexagon with a prompt inside it in the text's colour, Gemini
CLI's a filled star of four points in a blue of its own. OpenCode, Copilot CLI and Cursor's
agent, which have none of Cellix's, are a filled square in the quieter text colour with
their initial cut out of it, O and C, and Cursor's a pointer cut out of it (it shared Copilot
CLI's C, and the two read as one). Kiro CLI's is the same square with a K cut out of it, as
tall and wide as OpenCode's O, in a violet of its own (#b192f2 on dark, #7f55d6 on light, each
as strong against its ground as Claude Code's clay), not
Kiro's ghost; any other program, one that reports by OSC 7501 under a
name of its own, the same square with its own name's initial; a task's tab has a shell's
prompt, `>_`. One meaning to a mark: a hollow square stood for an agent not installed, a
running Copilot CLI and an ended task at once, and read as a box to tick (0.11.0's review).
On cells one letter each, `✻ ⬡ ✦`, the initial for the squares (Kiro CLI's `K`), `↖` for Cursor's and `>` for
a prompt. In the + menu, an agent that isn't installed keeps its own mark, dimmed; Review
with… lists only those installed. Every tab has a mark: a shell's has its prompt at its prompt as while a command runs
in it, the browser's its globe, and where there are pictures each view's the one its icon
has, the Agents list's, Comments' bubble, the Preview's picture, Problems' circled ×, the
Log's lines (a shell at its prompt and the inbox, when it had a tab here, were names alone
beside tabs with marks). A program that says what it is (OSC 7501's `app`) names its tab, as it
names its row in the Agents list and the inbox, until it takes that back: the tab said
"Terminal" beside a row that said "deploy". A shell running a command is named after the
command with a shell's mark before it (below). An agent's tab shows what its agent is doing half a cell after its name: the spinner in
the accent while it works, a dot in the attention colour while it asks, a green dot when it
finished a turn while its tab wasn't in front, until it is, and nothing while it's idle. A dot
stands in the middle of the room a spinner has, about 14 px after the name and 19 to 24 before
the ×: at the room's start, the needs-you dot stood 24 to 28 px from the × against a spinner's
19 (0.11.0's release check, m1-agent-tab-asking, 170). An
idle tab keeps no room for a state it isn't showing, so its × follows its name with nothing
idle before it, and the tab grows by the state's width when its agent starts (decided after
0.11.0's review, which measured 72 to 96 px of nothing before idle tabs' ×; the width had
been kept so a tab didn't move as its agent started and stopped). Behind the tab in front, in
a row too short for every tab
whole, a program's tab keeps its mark and what it's doing at either end, and its name between
them only where every tab behind has room for a letter and the "…"; with less, the mark and
the state stand side by side in its middle, on every tab behind alike: letters didn't tell
Comments from Codex, and the marks do. Where there are pictures the Agents tab has the mark its icon at the
top right has, and is cut short as an agent's tab is, its mark kept.
Where the pane has the window's top row its header is the same at every width: the tabs from
the pane's left inset, the + and the button that maximizes, then the five icons and the button
that hides the pane at the right end, on the row's own colour. That's the pane maximized, or in
a window with no room beside it and too short to stand it under the file. It's the same with
Side pane on Left, since a pane with the window to itself has no side. Under 80 columns only the
room shrinks, and it goes in this order: the tabs behind are cut, then stand at their marks, and
the maximize button and the +
give way as above, then the tab in front stands alone with its chevron; the icons stay until one tab
hasn't 14 columns beside them, in a window under 31, where the five go together and the button
that hides the pane stays: nothing that takes the five takes it. Under a file, under 80 columns, the five lead the pane's own header,
as in VS Code's panel, and the top right keeps one icon that shows or hides the pane. That
header was used maximized too up to 0.41.3, where the icons led the row in a dark box and the
corner's icon was drawn over the hide button (the person's Desktop, two workspaces side by
side, 2026-12-24). The icons' ground is the tab row's, never read off the cell beside them.
The page's menu folds formatting and inserting into Format › and Insert ›, and the agents
panel gives each agent one row under two lines of how-to. At every width a page keeps a
cell for a comment's ◆ and one for a change's bar, and a long page scrolls past its end
until its last row is a third of the way down. In code the ◆ of a commented line is in the
gutter's first column, which is against the sheet's edge: where there are pictures it's painted
half a column in, 8 px from the edge, and at the code's size, 16 px as a page's is, where the
line's number leaves the next column free; beside a number that starts there it's seven tenths
of that (it was seven tenths everywhere, 11 px with 34 px free after it). On cells it's that
column's letter.
The side pane or one editor can be maximized, from the pane's own tab row or a double-click on
a tab. The side pane takes the keyboard as it takes the window, as a click on it would, when it
shows a session or the Preview. The
icons at the top right never move for it. Whatever asks for a
hidden part, such as one of those icons or opening a file, restores first, so nothing opens
out of sight. A pane hidden while it has the window gives the window to the file, and takes
it again when it's shown, by its button in the corner or any other way: it comes back as it
was, as VS Code's maximized panel does. The pane opens at its share of the window, 46%, the
file keeping 44 columns and the pane 40; dragged, the line between them goes on until either
side has 24, which is what makes a drag worth anything in a window of 90 columns. The side pane stands under the file when it's dragged there, as well as when the
window is too narrow. Its width or height, whether it was dragged under the file, and whether it
had the window are kept in `state.json` with the tabs, so the next run puts it back as it was; it
takes the window again only once something is back in it. The session in front is kept too, by
its host's socket, so a run that ended on an agent's chat starts on it again. An editor's maximize lasts while
running. Panes split side by side only, so a tab
dropped on a file splits left or right, and there is no split below.

The side pane stands at the window's right unless Settings' Appearance says Left (`side_pane`,
`right` or `left`, kept machine-wide), asked for on 10 December 2026 by someone for whom agents
on the right and the editor on the left felt like "writing with the wrong hand": tools that
put the chat on the left had made that their habit. Right stays the default, the agents beside
the code and the folders. On Left the window reads pane, sidebar, file, as VS Code's secondary
side bar does on the side the primary isn't. The sidebar stays beside the file rather than
going to the window's right edge, because what it holds is what the file is opened from: the
Explorer, Search and Source Control's changes are pressed and the file answers, so they stay
next to it, and the person who wants agents on the left still has their files where every
editor has them. The rail on cells follows the pane, before the sidebar. What's placed by the
pane goes with it: its edge is its right one, dragged as far as the pointer is from the window's
left; the icons at the top right stay at the window's top right, over the file's tabs, since
nothing there moves for the pane, and the button that hides it stands after them in the corner,
where the one that brings it back stands, rather than at the end of its own row (there it stood
beside the sidebar's own button, a window with its left part filled as well, and the corner
had an icon's gap; the ui-expert's review). That one is Lucide's panel-left-close, its left part
filled with a chevron pointing at it, and panel-left-open once it's hidden, so neither reads as
the sidebar's plain panel-left, maximized too; a crowded window's
drawer runs from the pane's edge to the window's right; a stacked pane goes back beside the
file by being dropped on the window's left edge; and the first note says typing goes to the
agent "on the left". Inside, the pane is laid out as on the right, its first column the frame's,
so at the window's left half a column of the frame stands before its sheet, as the program in
it keeps its last column clear of the sheet's other edge; where nothing of the frame stands
between it and the file, the sidebar hidden or aside, a column of the frame parts the two
sheets. Under the file and maximized it stands as on the right: neither has a side.

### Code

Code is laid out as rows rather than lines (`rows.rs`): a line each, unless word wrap breaks a
long line at the pane's width or a fold hides some. Scrolling, clicks, the caret and Up and Down
all go by row, so a wrapped line reads as several and a fold as one. Wrapped rows after a line's
first have no number and keep its indent; wrapping is off by default, Alt+Z changes one file, and
Settings changes the default.

Folds come from the language server's `foldingRange` when it has one, and otherwise from the
indent, as VS Code's own fallback does; a line of closing brackets folds in with its block and
shows after the fold's ⋯ chip, so a folded function reads `fn a() { ⋯ }`. The gutter keeps two
cells for chevrons, shown while the pointer is over it, and a folded line always shows its ›. A
fold follows its header line through edits, found again by its text, and opens when a caret lands
inside, whether from a search, a jump or a click. The headers of the scopes scrolled into stay
pinned over the top rows, at most five, with a soft shadow under them on pixels and a line on
cells; in the dark theme a hairline as well, where the shadow starts, since on graphite's sheet
a shadow is 1.05 to 1 and the pinned lines ran into the code. A scope's header is pinned while
its body has a line below the header's own row; one whose last line would be under its own
header is pinned all the same when, left out, that line would be the first under the others, so
no line shows without the header of the scope it's in (a `match`'s last arm stood under the
`while` with no `match`). A line of only closing brackets says nothing of a scope, so a scope
with only its `}` left in view isn't pinned. A line that's revealed, by Go to Line, a search's
result, a problem, a symbol or a definition, stands under the pinned headers, never behind them,
as in VS Code. Brackets take one of three colours by depth, gold, orchid and sky as in VS Code, toned for
each theme, with a stray in the error colour and the caret's pair tinted. Pages are none of this:
they lay themselves out.

### Markdown

Markdown follows Xcode 27's rendered editor, as read from its `RenderedEditor` framework:
one editable surface, not a preview beside the source. Block markers stay hidden even on
the caret's line. Bullets and checkboxes are drawn, tables have real cells, and fences
become a language label. Enter, Backspace and Tab act on structure. The source remains the
document, and each visible character keeps its source position. Xcode's handling of inline
markers wasn't confirmed: Cellix hides them too.

On the pixel tiers the page is proportional text at a readable width, with large headings
spanning two rows, tables with borders and padding, and rounded code blocks with a language
label and syntax colours. Xcode's formatting toolbar isn't built.


### The Add Agent dialog (decided 6 December 2026)

The person found the dialog's "Works like" row poor: bare program names (`claude`,
`cursor-agent`) of uneven widths wrapping onto a ragged second line, with nothing saying what the
choice does. Of three boards (a list in two columns, a menu, even chips) they picked the list.
Each agent a runner can work like is a choice on a row of its own: a ring (Icon::Radio, filled as
Icon::RadioOn when picked, ○ and ● on the cell tier), the agent's own mark, its name, and its
program quiet and small at the right. The picked one is washed with the pick colour and outlined
in the accent; the rest have the popup's border. Two columns of one width where the dialog is
66 columns (as wide as it gets, a cell inside the window), one below that; a cell left over goes
to the gap, so the list ends where the fields do. "on PATH" is green, as the Settings page's
"found on the PATH" is, so it reads as a status and not a suggestion. A quiet line under the list says what the choice gives: the marks, hooks and how a session
resumes. The labels are small over their fields, the command field says "on PATH" at its end
when the command is found and the words leave room, and the foot is Cancel then Add (or Save),
as the To-do dialog's is: the one filled button last. The list ends with **ACP agent** (14 December
2026), any agent that speaks the Agent Client Protocol, marked with a link and nothing at its row's end; picked,
the quiet line says "Cellix speaks the Agent Client Protocol to it, in a tab of its own.", and the
command is a whole command line whose first word is what "on PATH" looks for (see Agents over the
Agent Client Protocol).

## Modes

A single input layer maps keys to editor commands.

- **Simple (default):** VS Code-style keys, mouse for everything, no modes to learn.
- **Vim:** built-in emulation, because Vim has no embedding interface. A subset: motions,
  counts, `d`, `c`, `y`, `p`, `x`, `u`, Visual and Insert. No `:` commands or registers.
- **Neovim:** drives `nvim --embed`, using the user's config. Requires `nvim` on the host.

With `vim` or `neovim`, the boxes written in, the comment and reply box, Ask's field and the
commit message, follow Vim too, through the built-in engine whichever of the two is picked:
Neovim has no box to embed in, so the user's own Neovim config doesn't reach them
(`App::box_vim_key`). A box opens in Insert; Esc goes to Normal, where motions, counts, operators
with motions and text objects, Visual, `u` and Ctrl+R, `y` and `p` with the clipboard work on it as
on the file. In Normal with nothing pending, Esc and Enter are the box's own, as in every keymap:
Esc closes it, Enter sends it. The box says its mode at its right, in its quiet words, as the
status bar says the file's. The caret stays a bar, as the file's Vim mode draws it. One-line boxes
and lists (the palette, Find, prompts, Go to Line, Settings' filter, Search's boxes, New
Worktree, the emoji picker) stay natural in every keymap, and Esc closes them at its first press,
as VSCodeVim leaves VS Code's input boxes alone. Settings' keymap row says so.

Order: Simple, then Vim, then Neovim.

## Scope: VS Code's built-in features

The baseline is VS Code without extensions, for what a developer does every day.

Already at that level: explorer with create, rename, delete and drag; tabs, splits, command
palette and quick open; project search and replace with expressions; multiple cursors and
tree-sitter highlighting; LSP definition, references, rename, completion, diagnostics, quick
fix and formatting; Source Control with staging and commit, blame, and side-by-side diffs;
the integrated terminal; notebooks; the minimap; settings and themes; Vim and Neovim modes.

Above 2 MiB a text file opens as source, with wrapping off. A reader builds the first
16 KiB, then the rest, away from the input thread. The tab says Loading until the file
is complete. Edits to the first part stay in place as the rest arrives. Saving waits for
a complete read. When restoring unsaved edits at startup, the editor needs the whole
disk version for Undo. The language server and the comparison against the last commit
stay off for large files. Highlighting works on windows around the visible rows, so a
construct that begins far above them can lose its colour. Conflict and suggestion
checks run in the background.

The gaps found in daily use as a standalone editor (2026-11-07), all closed in 0.6.0:

| Area | What was missing |
|---|---|
| Code intelligence | Go to Symbol in the file and in the workspace, signature help, inlay hints |
| Editor view | Code folding, sticky scroll, a word-wrap toggle, bracket pair colours |
| Git | Merge conflict resolution, file history and a commit list with a light graph, stash, compare with any commit |
| Workflow | Run tasks (scripts, cargo, make, tasks.json) with their errors in Problems, format on save, auto save, `.editorconfig`, a keyboard shortcuts page, Open Recent |

Out of scope, said plainly: VS Code's extensions and marketplace, and settings sync (the
settings file lives in dotfiles). What sets Cellix apart is kept measured, so features can't
wear it away quietly: start-up time and memory against VS Code, and running over SSH with
nothing to install.

### Languages

No editor supports literally every language. Support is data-driven: a registry maps
languages to a tree-sitter grammar, with a TextMate grammar as fallback, and to a
language server. Adding one needs no code change. Over SSH, servers run on the
remote host and must be installed there.

Installing a server (Settings' Editor page, or the card that offers a language's support) runs
the first of its ways this machine can run, never asking for a password: an install has no
terminal, so sudo couldn't ask (`install.rs`). Homebrew where it's on the PATH, as on a Mac or
with Linuxbrew. npm installs globally, into npm's own folder where the person can write it and
with `--prefix ~/.local` where it's the system's, as with Amazon Linux's nodejs; npm's folder is
worked out as npm does, from its variable, `~/.npmrc`, or the folder over node's, without
running npm. Where the project builds its server for each system (marksman, rust-analyzer,
taplo, texlab, zls, terraform-ls), that build is fetched for this system and processor into
`~/.local/bin`, with curl or wget. `rustup`, `go install`, `dotnet tool` and `gem install
--user-install` run as they are. Where only a system package can give it (clangd on Linux, as
`sudo dnf install clang-tools-extra`) or only Homebrew (jdtls), there's no Install that could
only fail: the row says what's needed and has Copy Command, as the agents' cards do (one name
for that button everywhere). A row keeps the server's program in its middle column, and before
its button says how it installs: at rest a word or two, muted, the tool ("npm", "brew", "go"),
where a build comes from ("GitHub") or what it needs ("needs .NET SDK"); pointed at, the whole
of it in the same place and the same muted colour, what it needs still in small letters, cut in
its middle where the row is too narrow, never over the program's name; after a failure, why, in
the error's colour. The list keeps one right-hand column: a column for what a press does as wide
as the widest button any row has, Copy Command, on an Install row too, and every row's words
ending at one edge a column before it; the program stops 24 px before those words and is cut
with a "…" where it's longer. Tags ended at their own buttons, 85 px apart down the list,
"…-wrapper" ran to 10 px from "needs Homebrew" in the same grey, and pointed at, a row's words
went to a capital in the words' own white (the release review of 0.12.0, 42-settings-needs).
The row pointed at is washed whole, which leaves its button 8 px and more over and under, its
chip in the middle of the wash, where gone down onto the words' baseline it stood 10 px under the
wash's top and 8 over its foot. A button's label stands where it stands at rest, `BUTTON_ROOM`
in from the page's end, and pointing only adds its chip behind it (`Grid::row_chip`), reaching
that far past the label either side to the page's end: centred in a chip of whole columns,
Install moved 26 px left when its row was pointed at and Copy Command 31. Found, what's being
installed and the list's count end on that line too (`words_end`; the release review of 0.12.0,
42-settings-needs). The offer card says what its Install runs after what the server adds, a
build by its program's name, each a sentence with its stop; where it can't install here, what
it needs, then what Copy Command copies and what to do with it: "Needs Homebrew. Copies `brew
install jdtls`. Run it in a terminal, then open Main.java again." The card never said what went
on the clipboard or where to run it (108-install-card-needs). Its words are one paragraph, each
sentence running on from the one before, where a sentence to a line left the wrapped end of one,
"into ~/.local/bin.", a row under it as one more sentence (108-install-card-pane). A command is
set in the code font on a pill of the code's ground, as a page sets inline code, with 8 px of
the pill either side of it and 4 px after it to the next word, and wraps as one word: as words of the sentence, "Copies brew install jdtls." read the command as part of
it. Opening a file again that's open
looks once more for its language's server where it was missing, and starts it once it's there;
the bar keeps the next step after the card goes. A path or a command on the card never stands
alone on a line: the word before it goes with it ("into ~/.local/bin", "Runs `npm install -g
pyright`"). What a row says pointed at: "Runs npm
install -g --prefix ~/.local pyright", "Fetches marksman-linux-musl-x64 from GitHub into
~/.local/bin", "needs Homebrew, or sudo dnf install clang-tools-extra".

Cellix looks for a server, and starts it, in `~/.local/bin`, `~/.cargo/bin`, Go's bin
(`$GOBIN`, `$GOPATH/bin` or `~/go/bin`) and `~/.dotnet/tools` after the PATH, and in Homebrew's
LLVM, which it keeps off the PATH on a Mac, so an install that worked reads Found though the
PATH Cellix was started with lacks them; an install runs with them on its PATH too. An install
that fails says why in words to act on ("it isn't allowed to write where it installs. Run it
in a terminal", "the download isn't there", "no connection to the internet") on its own row
in the error's colour, until it's tried again, and on the card, which stays until it's
answered: the bar's message alone went with the next key.

### No debugger, for now

Agents debug through tests, logs and print statements, so it was dropped for the companion.
Standalone use will ask for it again; if it comes, it comes through the Debug Adapter
Protocol for two or three languages, after the gaps above.

## Agent integration

Each program in the side pane runs under a small host of its own: Cellix re-run as
`cellix session-host`, which owns the PTY and a Unix socket and keeps recent output, in memory
and in a log beside the socket. So Cellix can quit, or an SSH connection drop, and the next Cellix
in that folder finds it with what it printed. With several windows on one program, whoever types
last sizes it, though its own later resize waits for its next input: the host can't tell a
person's keys from what a window sends by itself, as a focus report or a terminal's reply, so it
doesn't keep who typed last. A connection that has asked for no size, as a look at whether the host answers,
isn't counted, and a window left alone with it gives it its size at once. Quitting offers Keep Running. A dropped connection
keeps everything, since nobody can be asked. Closing or quitting a window lets its workspace go
on, asking nothing (#107): its server keeps the unsaved edits, writes them with their undo
beside the folder, and goes by itself once nothing runs in it, and the next window has them
back with Undo going on past them. Only the last window on a workspace with agents or jobs
running asks, Stop and Quit or Keep Running, and Stop asks about unsaved files too; with other
windows on it, a window only lets go. A shell tab in Desktop still asks, as it ends with its
window. What still runs is on Desktop's page for each machine, as `cellix server ls` lists it:
each workspace server with its windows, what runs in it, its memory and CPU, Restart and Stop.
Stop asks once, in its own row, where it would end an agent or close a window.

Unsaved edits a window lets go of are kept only once their write is on disk: written to a
fresh private file beside `state.json`, synced, renamed over it, the folder synced and the file
read back, under the folder's lock, in a folder of its own that's never a link. There is one
writer, `keep`: the tick writes what changed, by a mark that names each editor rather than its
path; a release (a window letting go, `Shutdown`, Restart, the end of a run) always writes, and
counts as kept only when what it read back holds every unsaved tab's whole text. A tab still
loading, or one with no file, can't be, so the window keeps its question and the server stays,
saying why, and a failed write is tried again each tick: a failure clears the mark, so a tick
with nothing new writes again rather than take the last failure for kept. A tick never waits for
the lock, as the thread it runs on reads the keys and draws: where another Cellix has it, the next
tick tries again, a server stays till one has written, and after five seconds of that unsaved edits
are said not to be on disk. A release waits for it, since it says they are. A tick that went
without the lock is no save under way: where the loop is then stuck before it claims the end, as in
a write to a terminal that isn't read, the stop's watch ends Cellix after two seconds with the last
copy that was written. Only a process that read the folder's
kept edits writes them: a `--wait` editor never does, and a `state.json` that can't be read is
never taken for none. One that's damaged, or was kept for another folder, is moved aside under
its own name first, and if that fails nothing is written over it, the read and the move under
the one lock a write takes. Each write carries an id of its own, random, and names its folder
and the folder's identity on disk as they were when the process opened it, not at write time; a
write goes only over the copy whose id it last read or wrote, or onto none where it found none,
under the lock. A copy with no id, as a Cellix before 0.40 writes, is known by its bytes: one
that came where there was none, or changed since it was read, is another's. Where
another wrote since, this one's copy is written beside it, `state.ours-*`, and said, so
neither is lost and a server holding edits can still go. A copy beside is said again each time
the folder's state is read, until it's moved, since the window that wrote it may go before
anything is drawn. One
that failed after its rename keeps its id as pending, so the copy is known as its own next time
whether or not it could be read back. Whose a copy is is read on its own: one that can't say is
no one's to open here. The kept state is read only from a plain file; a pipe there is never
waited on.

A copy names its folder by what lasts of it across a restart too, #163's identity, so a Mac
giving the disk another number after a restart doesn't make it another folder's. Between a copy
that is the folder's and one that's another's are those whose folder can't be proven the same:
kept by 0.39 or older, which didn't name it, or before a restart renumbered the disk with nothing
lasting recorded, or on a disk that can't be identified now. Such a copy opens without a word
where each unsaved file that isn't already marked changed is on disk, by its hash, what its
edits began from, and the next write names the folder. Otherwise it's moved aside first, as
`state.unproven-*`, by a rename, so nothing is lost if Cellix ends there, and then asked about:
the files with edits, what differs, then why the folder can't be proven the same. A file gone,
one that can't be read, and one never saved prove nothing, and are asked about. Put Back opens
the edits as a restore does, marked where the file changed under them, keeps them as this
folder's, and only then removes the copy: cut short between, the edits are offered again, and
any already open aren't opened twice. Keep Aside renames it `state.keptaside-*`. The status line
then says so as the folder opens, as its message, which goes with the next, and a press there
asks again, as does the palette's Put Back Kept Edits… while any copy waits. Esc, or a quit,
leaves the copy to be asked about at the next open. The question is never put over another one
already up as the folder opens: the copy waits, and the line says so.

Put Back lets a copy go only once what it put back is on disk, read back: every record with
edits is in the kept state written then, by its path and whole text, or kept aside there as it
was. Where this window can't write the kept state at all, nothing is put back. A copy part of
which can't be read is kept whole, as `state.unreadable-*`, whatever was put back from it, and
one that can't be read at all is moved there before anything is asked. A press acts on the copy
as it was asked about, in the folder it was asked in: one changed since is asked about again, and
one that's another folder's, or can't say whose it is, is never put back and goes aside as
`state.other-*`. Edits to a file open with edits of its own, or with another mark or Undo, are
left in the copy, which stays and says so; a tab open on the file, unedited, takes them. With
several copies aside, Keep Aside goes on to the next. Copies are read only as plain files in a
folder of its own, never through a link or from a pipe, and a project file that can't be read as
a plain file proves nothing. Every move of a copy takes a name nothing has, never over another.
Always Allow Here comes back only with a copy proven this folder's by what lasts of it: tabs may
come back from a copy proven only by its files, and the approval is asked for again.

The server ends one way, `Core::leave`, whatever asks: a stop, a step down, its route
letting go, its folder gone, the last client of a bridge. It ends only once what it holds is
kept, as this process wrote it now, and nothing of its own would end with sessions kept; it
says `Bye` only then. Otherwise it stays, says why once, and is asked again a second later; a
refusal is never turned into an end. A signal, SIGTERM or SIGINT, is the one exception
(`Core::leave_signalled`, 0.40): it is the system or the person ending the process, as at a
logout, and what follows a refusal there is SIGKILL, which loses more. So the server writes its
edits and state first, so that even an end cut short keeps them, then ends what runs in it
itself, an ACP agent's conversation or a terminal no host holds, each named with the time in
`server.log` and on the next open ("Claude Code's conversation ended when Cellix's server was
stopped at 07:12"), since its text isn't kept; hosted sessions run on; then it says `Bye` and
goes, within launchd's few seconds. Where the write fails it stays and tries again, and a second
signal ends it after the try. Nothing in Cellix sends a server SIGTERM with the person's agents
in it unasked: `server stop` and restart ask it in words and are refused as above, and only a
server that doesn't answer, once the person confirms, is signalled. Resuming such a
conversation, by ACP's `session/load` where the agent can, is #218. A folder gone ends what's idle in it, the server's own
agents too, and then the server, once its edits are kept. While unsaved edits aren't on disk it counts as running,
so its route doesn't idle it out. An upgrade's retire asks a server to step down and leaves one
that stays, or doesn't answer, running; only a broker from before servers, which its peer
check names, is signalled. One that said it would go is waited for and never signalled, since
by the time it's slow its process id may be another program's. Once a window has let go, or the workspace's last quit is decided,
nothing changes it, by keys or the state route alike: only a connection's own upkeep is taken. A window that let go stays let go until it's removed: it no longer counts
as staying, and what it sends after is dropped. Putting them back reads each file's record on
its own: a record whose bytes and name disagree, or whose path climbs out of the folder, or a
file that can't be opened in a tab of its own, gone, a picture, already open, is kept aside,
written again with the rest and put back when the file opens, whole. A record names the edits'
base as the file was read or last saved, and a change on disk under them stays a conflict across
restarts until a reload or save succeeds. Undo is checked both ways from the text before it's
put back, and one that branched past its save comes back too.

`cellix server ls`, `stop` and `restart` only look at a sessions folder (`hold::look_running`):
nothing there is put aside or taken away, as a host that doesn't answer may only be busy. What
they couldn't see is said, never "nothing runs": `ls` lists, after the servers, each folder with
no server where something runs, didn't answer, or couldn't be read whole, and a server's socket
that didn't answer; a stop names what still runs in its folder that its server didn't hold, and
a stop of a folder with no server names what runs there. Making a host whose folder was removed
reachable again is 0.41's (#211).

Stop ends only what was shown. The server tells its route what a stop ends, every program in
its pane by an identity of its own and each window by its own, and `cellix server ls` gives a
token for that; every stop carries one, the one the CLI's question showed or `--expect`'s, and
the server checks it against what it holds as it's asked, answering `NotStopped`, staying, when
it no longer matches or its unsaved edits couldn't be kept. A `Shutdown` that would stop work
and names no token is refused; only a step down, which ends nothing, needs none. The CLI's
question names the windows it closes too, and asks for those alone. Each window is told what
Stop would end and its token (`QuitState.ends`, `stop`); Desktop's question lists it for each
workspace, and its Stop sends that token back (`StopShown`), ended only if it still names what
runs and which windows show it. The token is of that server alone, by a value each App
makes as it starts, and names the windows elsewhere by their broker and ids, not only their
count, so a server started again with the same jobs, or a window replaced by another, never
takes a token shown for the one before. A Stop with no token, Desktop's chord included, asks in the
workspace unless nothing would end. A quit from the system never stops what can't be kept: it
asks a person and tells the system no. That holds for whatever a workspace names for Stop to
end, a prompt shell with no host as much as a job; a workspace naming nothing, as a terminal
beside it, ends unasked, so logout never waits on a dialog. A press in Desktop's question answers the question as it
was drawn before the press: one changed in the update that takes the press is drawn again and
the press dropped, so a token never goes for a list the person hadn't seen. A stop with a token is sent only to
a server whose welcome says it checks one (wire 1.34), and only its `Bye` says it went: one that
took it and said nothing more is never reported stopped. Never a dead end, though: a server that
can't count what it would end (one no window has opened yet, one in a window's own process) is
stopped with whatever runs in it on the person's word, `--yes` or a yes to the CLI's question,
by a one-time key the CLI leaves beside the folder's socket (and in its own cache folder, where
Cellix up to 0.41.1 looks). With `--yes` that covers everything, also what couldn't be listed, and
the CLI says so; only `--expect=TOKEN` never ends what wasn't listed. What was agreed to is never dropped:
a server too old to check an expectation, one given or one shown and answered with a yes, isn't
stopped, as another server runs there now than the one that listed it. The unchecked way for such
a server stays only for a yes to whatever runs: `--yes` without `--expect`, or a yes to a question
that said it couldn't list. The key is proof that
something running as this user asked, not that a person did. Its gate is write access to the
sockets folder: a client with the socket alone can't name one, but a process of this user's that
can write there can, also one sandboxed away from `~/.cache`, which before 0.41.4 was the gate. It
names the server it's for and when it was made, is good for one try within a minute, and is read
only from a plain file that's this user's alone, in a folder that is. The CLI and the server share
the socket, not always a cache: `XDG_CACHE_HOME` or `HOME` can differ between them (#285). So the
CLI asks the server itself what a stop would end and where it keeps its sessions
(`ServerFacts::kept`), and looks there for what runs on: reading, and connecting to each host's
socket, on which it sends nothing. Only a real folder that's this user's and closed to others is
looked in, or printed; else, as for a server from before 0.41.4, what it left couldn't be seen from
here, and what runs in it is unknown, never none. What's said to run on after a stop comes from
the look after it alone, with hosts told apart by their sockets, not their names. Whose cache a
server is in is its own word alone, compared by what the folder is, not how it's spelled: a project
marker only says where to ask. `server ls` and both `--all` take this command's cache's servers,
and those its markers lead to that don't say; the rest are left out and named on standard error, or
counted where they don't say their folder. A project is named only where that server's socket is
the project's. `server ls FOLDER` asks that folder's. Options end at `--`, for each command alike.
A server that answers and, asked twice, doesn't say whose it is may be another cache's: both `--all`
leave it out. One that's there and doesn't answer is named, and `--all` isn't done then (exit 5, or 1
where it couldn't be told). Only a socket that's gone, or refuses with no process holding it, is no
server's: any process the system names as holding it counts, and a look that fails says it can't be
told. macOS refuses a full queue as it does a dead socket, so all of the user's sockets are listed
and compared as files, as `lsof` asked for a path finds only one bound by that spelling. The server a
stop or a restart is about is chosen once, by its runtime and the process at the other end of the
connection that said it, read as that's made. It says its runtime again in its welcome on the very
connection that asks it to end; one of another major, which says none, has to be that process.
Another there, or none, is asked nothing and never ended in its place. A server the list never asked,
as the sessions folder is reached through a link or its project moved, is said to be that, and to be
asked by its name only where that still names it. A folder's name is shown to a person with its control characters
replaced, so a line break in it makes no line of its own; JSON holds it as it is.
The server says
what it ended before its goodbye (`Ended`, 1.34) and the CLI repeats it. A server from before 1.34, which can't check a token, is asked naming none
only on that yes to whatever runs, and is otherwise left running, to be asked about again. A step-down that keeps sessions refuses,
naming them, while something runs in the server itself, which would end with it; Restart says
the refusal's reason, and only a server that doesn't answer is ended by force. Desktop offers
Stop only on a row with a token, and its second press holds only while the token is the same,
showing everything it ends, wrapped, with the folder whole. A Stop agreed to in a quit's question
holds for what the question showed when it was drawn, shells at their prompt named with it: a
Cancel, a failed save, anything started or come since, and Quit asks again. A Stop let go is
never let go unsaid: the window says why and asks again, a terminal by putting its question
again, Desktop by its dialog coming back with the reason its server gave (`QuitState.refused`,
1.34); a plain Cancelled, from a server before that, closes the dialog as before. Only a look
that tells and differs is a change. A server reads the windows showing it in its own process,
never over its own socket, which a busy server can't answer in time; a Cellix with no server
asks the folder's broker, twice within the limit, and a broker there that still doesn't say is
"can't tell", never "none": the question says so, from the one look it agrees by, and Desktop's
list names them as unchecked, so a Stop chosen from either was chosen knowing; one that saw
them and now can't is asked again. A change in what runs is a change whatever couldn't be told.
A Stop agreed to is looked at once for each step of a quit, and a Keep Running never lapses. A
server's last look before it stops is at all that was agreed, windows too. A Stop that another
window came before is told it runs on there, never taken for a close here. The reason is the
asking window's own, of its last request. A server checks a stop it listed by reading its route
in its own process too; one that can't tell stays, and says so.
A server stops what runs for a quit itself, once: after the workspace is on disk, and only if
what runs is still what ran when the quit was asked. An agent the route joined in between, or
a write that failed, stops nothing; the quit is let go, the windows are told it was cancelled,
and it isn't tried again unasked. A server's window whose Quit can't put what it leaves on disk
stays and says so, stopping nothing; unsaved files are asked about first, as with no server.

What a server tells an agent's host is queued and written off its main loop. So as it ends it
waits for its last words to be written, at the one place every end goes through (`Core::end`,
`last_words`): the word to stop, and that a program was seen to end. Two seconds at most for all
hosts together, one where a signal ends it, as launchd gives it five in all. Each word is judged by
its own write, for the host it was meant for, never by what's queued before or behind it. An agent
it isn't known to have reached, and that wasn't heard to end, is named as maybe still running, in
the log and as the workspace opens again (#347).

A host serves every Cellix that connects, as two
computers on one machine; all see its output, and the program takes the size of whichever typed
into it last, as tmux does. The program is told its socket (`CELLIX_HELD`), and an agent's hooks
leave its own session id beside it.

In tests only: a host started under a test keeps the test's name beside its socket
(`CELLIX_TEST_NAME`, which Desktop's tests set to the running test's name on what they start), so
one a test leaves running is named in the guard's log (`harness/reap.py`); it changes nothing
else a host does. And a Local workspace a Desktop test opens keeps its sessions in a cache of the
test's own, beside its project and gone when the test's thread ends (removed until it's gone,
as what the test started may still be writing in it), unless the test chose a
cache: in the run's shared cache, a host a test left outlived the test. As the test's own goes,
what it still holds is stopped first through each host's own connection, since a host outlives
its socket's folder (Cellix ends no session by itself). The guard ends nothing a
job left: it lists each, with the command that ends it while it's the process that started then,
and fails the job (exit 70), since a
process can be told apart from another given its number only up to the moment before a signal,
and three rounds of review found ways a guard that signalled leftovers ended one not the job's.
A leak is the test's bug, fixed where it starts. The budgets count all a job started, the cellix
a PTY test drives in a session of its own too; a stop for a timeout or a budget ends the job's
process group, which can't reach that, so what survives the stop is listed with what it holds.
The job's output, where the guard's isn't a terminal, goes through pipes of the guard's own, let
go once the guard has looked, so a leftover writing on is told its reader has gone.
That cache's test name is kept beside the folder (`<folder>.test`, in the run's cache), so a host
that ran on all the same is still named once the folder has gone; the reaper reads only the
`.test` beside the socket and the one beside the test's cache folder, each only if it's a plain
file, and no more than its first line of 512 bytes. People's Cellix keeps their own cache, and
nothing reads the name.

Builds go through one compile cache (to-do #140). The guard points a job's rustc at sccache when it
is installed, with the cache beside `guard.log` in the common git dir (3 GB, `CELLIX_SCCACHE_SIZE`),
so eleven worktrees build a crate once. Each cargo job has an sccache server of its own (`harness/sccache-job.sh`), on a port of its own, in the job's
process group, so the memory budget counts what it compiles, a stop ends it and nothing outlives the job. Cargo's incremental builds stay on and
local: sccache skips them, and they make an edit's rebuild about 10 s of CPU where without them it is
about 65. `CELLIX_SCCACHE=off`, or a `RUSTC_WRAPPER` of the person's own, leaves a job as it was;
without sccache the guard says so once. `harness/test_guard_sccache.py` holds it. The check runs its tests with cargo-nextest when it is installed (`harness/nextest-run.py`): each test in
a process of its own, the same results, and libtest's `test X ... ok` printed beside nextest's lines so
`harness/x verify` proves a feature's test the same way; `CELLIX_SHARDS=N` splits a part into guarded jobs.
The Linux check's image has the same two tools, at the Mac's versions, and keeps its compile cache in its volume.

`harness/x check` runs its guarded parts in one slot, held from the first part to the last (`guard.sh --hold`
for the check's own shell, lent through `CELLIX_GUARD_HELD` to what runs under it). Each part keeps its own
time limit, budgets and memory and disk checks; the slot goes when check ends, passed, failed or killed.
`guard.log` names who holds it, and a job waiting on it says so. The parts run quickest and most often failing
first: lint, doc tests, air, the workspace without cellix, then Desktop's when verify asks
(`CELLIX_CHECK_DESKTOP=1`), cellix's integration tests and last its own. Verify reads one log, as before.

A target is mostly what only its worktree can hold: of 22 GB, sccache gives back about 3, the third-party
builds, and the rest is the workspace's incremental and linked builds. So while the disk is under a mark
(40 GB, `CELLIX_GUARD_TARGETS_GB`), the guard removes other worktrees' whole targets left alone for three hours,
the oldest first, until it is back over (`harness/prune_targets.py`): only Cargo's (`CACHEDIR.TAG`), never the main
checkout's or the job's own, none a process runs from or a cargo or rustc works in, and none whose worktree has a
guarded job running or queued. Each is named in `guard.log`. A worktree that comes back rebuilds in about 400 s of
CPU. Every job also keeps only the newest build of each example, and any used within the hour.

Hosts and the folder's broker start apart from the terminal or app that started Cellix
(`apart.rs`), since a session of their own (setsid) stops a hang-up but not what the system does
when that terminal goes. On macOS every process an app starts stays in the app's launchd job and
resource coalition, setsid or not (`launchctl print pid/<pid>` names it), and quitting Ghostty,
normally or by Force Quit, ended agents in detached hosts and Codex's own detached daemon in the
same millisecond as LaunchServices' "exited including subordinate processes" for Ghostty. No
stand-in reproduced it (a Cocoa app quit or killed, its job booted out, a login session ended),
so the coalition is the remaining link rather than a proven cause. So each host and broker is a
launchd job of its own in the person's GUI domain: a property list made for it, loaded with
`launchctl bootstrap gui/<uid>` and deleted at once, running the program once
(`AbandonProcessGroup`, `ProcessType` Interactive, the starter's environment and open-file
limits). `launchctl submit` is deprecated and keeps a job alive, restarting it when it ends; a
spawn attribute that sets the coalition needs a private entitlement. The job's label reaches the
process in `CELLIX_APART_LABEL`, which it clears at once, and it unloads its own job
(`launchctl remove`) as it ends, which leaves what its program started running. One killed
before it could is swept by the next start, a minute after it was named. With no GUI domain, as
over SSH with nobody at the screen, it falls back to a session of its own. A job is responsible
for itself in macOS's privacy checks, so an agent working in Documents, Desktop or Downloads may
be asked about `cellix` where it was the terminal's grant before. Stop, Stop and Quit and Stop
Everywhere still end hosts through their sockets, and a host that ends takes its job with it.

On Linux, logind can end everything in a login session at logout (`KillUserProcesses`), setsid
or not. With lingering on, the person's own systemd runs past their logins, so a host or broker
starts in a transient scope under it (`systemd-run --user --scope --collect`), which logind leaves
alone and which goes when its process does. With lingering off that systemd stops at the last
logout and takes its scopes with it, so a session of its own is kept: it survives a logout unless
logind kills at logout, and then nothing a person starts survives, which is why Cellix offers to
turn lingering on over SSH. A container or a machine without a reachable user systemd also keeps a
session of its own. `CELLIX_APART=launchd|scope|session` forces the way, as a test does. Windows
has no host yet (`apart::start` is Unix only, and the rest compiles there); one would need
`DETACHED_PROCESS` and `CREATE_BREAKAWAY_FROM_JOB`, since a terminal or app that runs what it
starts in a job object set to kill on close ends it with the job, and a console window's close
ends what is attached to it.

Nothing written to a program waits for it. Keys, pastes and a terminal's replies go into a
queue a thread of its own sends from, in order (`outbox.rs`), so a paste larger than the
terminal's buffer into a program that isn't reading no longer freezes every frame and key
until it reads; past 16 MB unread, a write is refused and the status bar says so. A host
does the same both ways. What a program prints goes to each viewer through a queue of its
own; a viewer 4 MB behind holds the program until it catches up, as a terminal holds a
program printing faster than it shows, but one that reads nothing for two seconds (a laptop
asleep with Cellix open) is let go, and the program and the other viewers carry on; it can
join again. What a viewer types goes to the program through one queue, so the host keeps
reading frames, a resize or the word to stop, while the program doesn't read.

A host that dies without finishing, as when the machine restarts, leaves its job, log and session
id; the next Cellix puts them aside and shows the tab as it was, with Resume (Claude Code's
`--resume`, Codex's `resume`, and the others' as below), Start Fresh or Start Again, and Close, and with others stopped too,
Resume All. It says "restarted" only when the machine booted after the log was last written.
A Codex whose hooks never said its session (Cellix's Codex plugin not installed) is matched to
Codex's own record of its conversations (`transcript::codex_conversations`): the person's latest
in that folder, not a helper's thread, written to after the tab started and begun before it
stopped, one per stopped tab. The match is kept beside the record as the hooks' word would be,
so Resume starts `codex resume <id>` rather than a blank Codex. Two Codex tabs in one folder
can still be matched the wrong way round; the plugin's word is exact.

Every move keeps the conversation (to-do #33, 14 December 2026). Claude Code says of each of
its processes which conversation it holds (`~/.claude/sessions/<pid>.json`), which Cellix read
only to name and follow the tab; it now keeps that word beside the host too, as the hooks'
would be, so a Claude Code without Cellix's plugin is resumed after Stop and Quit, a restart,
or in another window (Ghostty's Cellix to Desktop's and back: both are windows on the same
hosts). Where even that wasn't read before the host went, its latest conversation in the
project's own folder of transcripts, written while the tab ran, is matched as Codex's is
(`transcript::claude_conversations`). Gemini CLI resumes as `gemini --resume <id>`, the id its
hooks give. Where nothing can bring the conversation back the card says why in plain words
("Cellix never learned which conversation Gemini CLI held, so Start Again begins a new one. To resume it next time, run
cellix setup gemini in a terminal."), where it said only "can't be resumed from here". Move to Machine is
greyed for an agent whose conversation Cellix doesn't know.

Moving to another machine (a tab's Move to Machine) asks that machine first, as a plan sent there
is (folder, branch, agent), and stops nothing until it says yes. The agent then stops here, kept
to resume as Stop and Quit keeps it, so a move that fails after leaves Resume here. Its host is
reached first, as the one its notes name, before anything is kept aside, and the move goes on
only once that connection is seen to close: one that can't be reached, or doesn't end, runs on
here with everything put back, and the move says why and doesn't start. What an earlier Cellix
left running doesn't move at all. Its
transcript, and for Claude Code the folder beside it with its helpers' transcripts and long tool
output, goes after the work's header in the same SSH crossing, to where that agent keeps
conversations there: under its own folder (`CLAUDE_CONFIG_DIR`, `CODEX_HOME`, `~/.gemini`) at
the same path, the folder Claude Code names after the project and the one Gemini CLI names by the
project's hash renamed for the project's folder there, and the project's path inside the
transcript rewritten to the one there. The agent starts there resumed, and the tab here shows it.
Move to This Machine is the same the other way: the far Cellix stops it (keeping nothing there to
resume), writes its conversation to SSH's output after a header, and the window here writes it
under its own agent's folder and starts the agent resumed in the tab's place. The agent's changes
stay in that machine's copy of the project, which Review Changes from the machine reads.
Stop and Quit keeps the same for each agent whose hooks left its session id, before it stops it
(`hold::keep_to_resume`), marked as stopped by quitting: the next Cellix in that folder shows it
"Stopped when you quit" with Resume, as after a restart. Keeping on working and being
remembered are two things, and a user who stopped to restart his machine read Stop as
forgetting his agents, so the dialog keeps the two apart: Keep Running lets them go on working
while Cellix is closed; Stop and Quit stops them now; either way they're here next time, with
their conversations. "Stops", not "ends", which read as ending the conversation.

A stop that was asked isn't an agent that ended, so that record is marked first as what may still
run here (`Held::keep_to_quit`), by the launch's own token, and is offered to resume with the rest
only once the mark is gone. The agent's host takes it away as its program ends, so also for an end
that comes late, with no server there. A word that was written may never have been read, so the
next open tells that very launch to stop again, off its loop, until its end is heard or nothing is
there to tell (`hold::stop_again`): only where the record, its mark and the host all name it, and
never a live tab. It gets no tab meanwhile, and its card says "May still be running", and why. An
end proven after that is said in Notifications, whose row leads to the card that resumes it; a row
that says one may still run is tied to its launch, and goes only at that launch's end.
Nobody takes away a move's mark for a quit, another launch's, or one that can't
be read. A quit keeps only notes proven to be its own and writes over no other record at that
name; where it can't tell, that agent isn't stopped, and is named. A host from before says it
can't take the mark away, and the server waits for that agent's end instead, within the time its
last words have; one from before tokens is joined again by its notes (#360).

What a server starts is known from its first moment (`ledger.rs`, #347): one entry a host, shared by
the folder's broker and its workspace, from before its program can run until its end is proven, by
the token its start made and its socket. Connections are made off the loop and handed over, and one
taker has each; as a workspace opens, all are asked at once, for two seconds together, and one that
answers later takes the place of its own card. A start that failed though its program may run, and a
host whose connection went without its end said, are tried again; a tab closed on purpose isn't.
A stop, from `cellix server stop` or a window's Stop and Quit, shuts the ledger first: nothing starts
while it's decided. It waits two seconds at most for what was just started to get its tab, off
nobody's typing; what still has none it goes through without only if that was named to whoever agreed,
who is told it may run on. After the workspace is on disk, what would end is compared with what was
agreed to and decided in one step under the ledger's lock. A start let in before looks once more just
before its spawn, in that same step, so it's either in the stop's look or never runs.
What a question, Desktop or a listing names and what is agreed to by it come from one look at the
ledger, and a quit nobody was asked about ends no launch without a tab: it asks.
One that answers just as a stop is decided gets its tab first and is told to stop. A stop agreed to
for a window or a command goes with it, and one that waits is over at a Cancel, a Keep Running or
another quit. What a stop may not reach is named apart wherever a person is asked, never promised to
end, and that is no part of the token: it changes while the agent stays the same. An agent whose host
was killed stays named so, as its end isn't proven. One that runs in the server itself, over the Agent
Client Protocol, starts no more than the others do while a stop is decided, and started again in its
tab is another to a stop.
As the system goes down, Desktop asks every workspace to keep, also one with nothing known to run,
since an agent may have started that it hasn't heard of. Keeping waits for nothing. Only a workspace
that then says it holds something opens again by itself.
No connection is made before a workspace is there to read it, as a host holds its program back for
one that falls behind. One from before tokens is asked once, and never had at a path another took.
Whatever isn't settled keeps the server alive, but for one: where a host was killed outright and a
look that held its lock put that very launch's record aside, the server ends as before. That
doesn't prove its program ended, so a stop still names it.

While
another window shows the same workspace (the broker counts its attached windows, and Desktop's
says it is Desktop's as it attaches), quitting says so instead, "Cellix Desktop is also showing
this workspace", with Close Here Only first and Stop Everywhere as the explicit choice: a stop
from one window ended agents another was showing. Each window also says, quietly in its
status bar when nothing else is said, which others have the workspace open, "Also open in
Desktop on studio", by kind and machine as each says it attaches (wire 1.25, #108), so an
edit arriving from another window isn't a surprise; Desktop's summary carries the same list
for its chrome. A machine is named only by a label, one short line as a host's name or an
alias is (`cellix_wire::machine_label`), checked where it's said and again by the server:
never a path, an account or a socket, which would show one person's files to another's
window. Each window sends an id it keeps through its reconnects, and one that attaches again
replaces its earlier link, so a window is never counted twice nor seen among its own others.
The note takes the longest wording that fits by the cells the grid gives it, so a name in
wide letters isn't cut. A terminal, even with an agent in it, isn't kept, nor what a workspace closed from its
tile or a closed tab stops: those were closed on purpose.

### Work on another machine

Plan locally, execute remotely, as Anthropic advises for Claude Code: an approved plan can be
carried out on another of the person's machines (to-do #32, decided 14 December 2026). The
machines are those Cellix Desktop saves as SSH, with the account a saved login uses, and the
hosts `~/.ssh/config` names; or anything SSH takes, typed. Vitrine consoles and Desktop's
password logins aren't offered: every crossing is SSH in batch mode with the person's keys, never
a password Cellix holds (`handoff.rs`).

A crossing is one SSH connection that runs the other machine's own Cellix, found on its PATH or
where installs put it (Desktop's own among them), new enough to take work (127 and 126 say
"isn't installed" and "is older"): `cellix handoff receive`. One line of JSON goes first, the
work: the folder as `~/…` where it's under home, the branch and commit, the agent, the plan, a
session to resume and the files that follow. The other side checks the folder, the branch
(checked out, or it says to switch, or that it hasn't the branch) and the agent before it reads
any file, and says when it lacks the commit, which doesn't stop it. It then writes the plan into
`.cellix/plans` there, takes a checkpoint, and starts the agent under a host of its own in that
folder's sessions, exactly as a side pane would, so a Cellix opened there (Desktop's channel, or a
terminal over SSH) shows the same agent. It answers with one line marked `cellix-handoff ` and
JSON, so a login's banner is never read as the answer, and every refusal is words to show as
they are.

Approve on… stands between Send back and Approve on the plan's button row, one press, under the Run as
row where a harness gives the steps out, and lists the
machines over the bar. Only once the agent has started there is the plan answered: approved in
the task log and kept in `.cellix/plans` here, and the agent here told, as a plan sent back is,
that it went elsewhere and not to do it (`Decision::Elsewhere`, `elsewhere` on the socket, which
the hooks log as approved and answer as `send-back`). Refused, the plan still waits. `cellix plan
send <machine> [--agent …] [file]` does the same from a terminal for the plan approved last. A
plan sent elsewhere runs there whole, by the one agent started there: its steps go to no role
here, whatever Run as says, since Run as gives steps to the roles of the harness here.

The agent there has a tab here whose program is `ssh -tt … cellix attach <socket>`, in a loop that
tries again five seconds after SSH's own failure (255) and stops on the viewer's answer: a viewer
of the host as a Cellix there would be, the terminal raw, its size followed, what's typed sent
through. The tab's member carries `away` (machine, SSH destination, folder, socket, the checkpoint
before it began), so it's named machine first ("build-box · Claude Code"), which a tab cut short
keeps; Stop and Quit, or a restart here, stops only the viewer, and the tab comes back as "Not
connected to build-box" with Reconnect and Close Tab, not counted among what stopped (no Resume at the foot, no "stopped" on the tile): what it shows never stopped. Review Changes from the machine has the far Cellix commit
the folder as it stands with the checkpoint as its parent (`refs/cellix/away/latest`), fetches it
with git over the same SSH, and opens it in Review as a commit, read only: the agent's changes as
any agent's, without touching the working tree here.

### Where the keys are

A program in the side pane that asks to hear of focus (DECSET 1004) is told as the person's keys
come and go, as VS Code's terminal tells it of its window: `CSI I` as they come to it, `CSI O`
as they go. Claude Code asks as it starts, takes it that it has the keys until told otherwise,
and draws its prompt's block cursor only while it has them; Cellix never told it, so its cursor
showed with the keys in the file, which read as a place to type that wasn't one (the user, 22
November 2026). The keys are a session's while the pane is open with its tab in front and the
keyboard (`Dock::focused`), or a helper's while peek shows it, and nothing else has them: no
palette, menu, dialog or Find over everything, no comment, Ask question or commit message being
written, another workspace not in front, and Cellix's window not behind another. That's worked
out from where things stand each time the app settles, after an event or a poll
(`App::session_with_keys`), rather than at each of the sixty places the keyboard moves, and a
program is sent only a change from what it was last told. One that has just asked is told at
once only if it hasn't the keys; one joined again from its host is told either way, since an
earlier Cellix may have told it otherwise. The host follows whether its program asked and, when
the asking has gone from the 4 MB it keeps, asks again ahead of what it shows a viewer joining,
or the program would never hear again. A program that never asked is sent nothing. The same goes
for every mode a viewer needs to show the program as it is (`KEPT_MODES`: the alternate screen,
cursor keys, the mouse's reporting and its encoding, the wheel's arrows, bracketed paste): the
host follows what drops out of what it keeps, so it knows the modes in force where that begins,
and sets them again ahead of it, the alternate screen first. Codex runs on the alternate screen
with the mouse its own; joined again after a long session, as after an SSH link dropped, it was
shown on the main screen with the mouse Cellix's, and the wheel scrolled nothing. What the host
kept is the program's past, and the questions it asked its terminal there (the device's
attributes, the cursor's place, colours, modes) were answered when it asked: a joining Cellix
takes them in for what they change and answers none of them. The host sends what it kept, then
whether a shell is at its prompt, then anything new, under one lock, so the first word of the
prompt is where the past ends (`Held::replayed`); only what comes after is answered. Peek has the
keys while it's open, as it had the pastes: keys went to the tab under its card while the pane
had the keyboard.

A terminal pane's own cursor, the blinking block a shell shows, follows the same: it shows only
in the session with the keys, so it's gone with the window behind another, as Claude Code's is.
VS Code draws an unfocused terminal's cursor as an outline; Cellix hides it, as it did whenever
the pane hadn't the keyboard, which also keeps the cell tier, with one cursor, the same. The
file's caret and its line's band go the other way: none while the pane or peek has the keys
(`App::pane_has_keyboard`), as an unfocused editor has none in VS Code, so only one place on
screen says it's where typing goes, and with the window behind another none does (the review of
this change found the file's caret standing alone there, with the keys in the agent). With the
keys in the file, its caret stays behind another window as before. The hint the first start
gives says so too: "Ctrl+` back to the file · typing goes to Claude Code", where it said to click
the pane, which had the keys already. It was "Typing goes to Claude Code, on the right. Click the
file or press Ctrl+` to switch", which the bar cut at "press Ctr…" beside a file's details: a hint
says its key first, so a short bar cuts the name and never the key (to-do 64).

Where the keyboard starts: a workspace in front for the first time in this run, whether Cellix
started in its folder, it was opened, or it was restored and comes forward, has it in the agent
whose tab is in front of an open pane, so the cursor its prompt draws is where typing goes
(`App::place_keys`). Not over a dialog or Settings, nor where a file named at the command line
(`cellix file.rs`, and `--wait`) has it, nor for a shell's tab. A workspace already used keeps it
where the person left it. Inside Claude Code's pane Cellix restores no tabs, so nothing starts
there to take it.

### How the agent got there

Reviewing a result isn't only its diff: the steps, commands and reasoning that led to it can be
wrong too. An agent's hooks leave its transcript's path beside its socket with its session id, and
send it with every report, so Cellix knows each tab's transcript: Claude Code's
`~/.claude/projects/<project>/<session>.jsonl`, or Codex's rollout log, found by the session id when
a hook didn't say. Right-click an agent's tab, or run Open Agent Transcript, and it opens as a page
beside the code, made by Cellix into `.cellix/transcripts` (ignored by git) and read only: each turn
under a heading with how its context grew, the prompt in a callout, the replies as written, and
each tool call on one line with its input and a word on the result; one that failed says
`==failed==`, which a page shows as a chip in the failed colour's tint, the word in that colour
12 px from its ends (it was a highlighter's amber 2 px past the word). A command's output, and any
that failed, follows in a code block, cut to its last 12 lines; a file read whole isn't repeated.
What the transcript holds is data: tool output stays in code blocks, and nothing in it is run. A
selection on it gets Comment and Ask Agent as on any page, and the comment carries the step it's
on (`turn 1, step 3 (Bash cargo test orders)`), which is what the agent is told rather than a line
of Cellix's copy. The page is rewritten while it's open, as the transcript grows.

A chat bigger than 16 MB is read by its last bytes and shown as text, where laying it all out froze
the window; its page says what it leaves out and names Show All Turns and Find in All Turns. Show
All Turns reads every turn on a thread in bounded takes, writes `<page>-all.md` as text and opens
it; Find in All Turns searches the chat's own JSONL file directly, in bounded reads that ask before
each whether Esc has stopped them, and keeps a bounded window of at most 50 matches with a bounded
snippet each. A stopped search says how far it read and opens nothing. Picking a match writes a
bounded page of the turns from 256 KiB of source either side, noted as a stretch of a longer chat,
so a hit before the tail can be read without loading the whole file. The chat's own file is kept
beside the page as `.source`, so both work after a restart too.

The same lines say how many tokens each reply took in, so each agent's tab shows how full its
context is, as a percent after its name: grey, orange from 80%, red from 95%, with the numbers and
the session's totals on hover, and the workspace's tile shows its fullest agent's. Context is the
last reply's input with cache, cleared at a compaction until the next reply; the window is what
Codex logs, and for Claude the model's: 1M for every model since Opus and Sonnet 4.6 and for ids
not known, 200k for 4.5 and older unless named `[1m]` or used past it. Transcripts are followed a few times a second, away
from the screen, reading only what was added.
### Agents over the Agent Client Protocol (decided 14 December 2026, to-do #34)

Zed's and JetBrains' Agent Client Protocol (agentclientprotocol.com, version 1) has a registry of
forty-odd agents (`cdn.agentclientprotocol.com/registry/v1/latest/registry.json`: Gemini CLI's
`--acp`, the Claude and Codex adapters, goose, OpenCode, Qwen Code, Copilot, Cline and more), each
a command line, most an `npx` package. Speaking it hosts any of them without a plugin each. It's
JSON-RPC 2.0, one message to a line, on the agent's standard input and output; Cellix is the
client. The crate `agent-client-protocol` (5.9, Apache-2.0, Rust 1.88) is async on futures and
brings a runtime's worth of crates where Cellix's loop is threads and a wake pipe, and a client's
part is a few hundred lines of serde_json, so `acp.rs` speaks it directly.

An ACP agent is one of the person's own agents (the `agents` setting) whose `like` is `acp`: the
Add Agent dialog's works-like list ends with **ACP agent**, its command a whole command line split
as a shell splits plain words and quotes (`npx -y @agentclientprotocol/claude-agent-acp`), and
"on PATH" is its first word. It's offered where every agent is, the + menu and the Agents tab's
START, and Start puts it in a tab of the side pane like the others, but the tab isn't a terminal:
`dock::Session` carries an `acp::Tab` with no PTY behind it (`Session::acp`), and the pane draws
its conversation on the Grid (`app/acp_tab.rs`), so it works on the cell tier too. Keys, pastes,
`send_line` and `deliver` go to its box, so Send's comments and `cellix agent send` reach it as
prompts, and `cellix agent read` reads the conversation as words.

The protocol, as Cellix speaks it: `initialize` offering reading and writing text files and
terminals; `session/new` in the project's folder with no MCP servers; `authenticate` with the way
the person picks when `session/new` answers that sign-in is needed (`-32000`); each message sent
as `session/prompt`; `session/cancel` for Stop. What the agent streams as `session/update` is the
conversation: reply and thought chunks joined, tool calls and their updates by id (a diff counted
as lines added and taken), the plan replaced whole each time. `session/request_permission` is a
card; `fs/read_text_file` reads what the editor has, unsaved words too; `fs/write_text_file`
writes the file, which the editor takes in as any agent's edit; `terminal/*` runs the command in
its own process group in the folder, keeping its output to the agent's byte limit and showing its
last lines under its tool call. Anything else is answered "method not found".

On screen, from the top: before anything is said, the agent's name and where it works, that it
asks before it changes files and that Review shows what it changed. Then what the person sent,
raised as a card is, the accent's bar its left edge (a bar alone, the words the reply's colour,
didn't tell the turns apart: the ui-expert); the reply laid out as a page lays Markdown out
(`card_page`); thoughts in the quiet colour, in italics; each tool call on a line with its mark,
its output's last three lines under it, quietly, a press on it opening the file it's about; the
plan under PLAN; Cellix's own notes ("Stopped.", why it ended) quiet or in red. The marks have one
meaning each and stand centred on one line down their column: turning in the accent while under
way, the accent's dot for the plan's step under way, ✓ in green, ✗ in red, a quiet dot for what
hasn't begun or was left when the turn ended, and the attention colour's dot on the tool call the
card asks about. A permission is a card over the status line, as the consent card is. Every
card that can allow something names, from the call and never the agent's title, what it acts
on and where, in one place in the code (`will_run`), so no kind goes without (claude-1, #185).
An edit, a deletion or a move whose call holds nothing but its places and diffs has the compact
card: its heading by kind ("Codex asks to edit a file"), each file whole as "file:", the
workspace's rows below, and "change: +12 −3", or "change: the change isn't given" where it sent
no diff. A press on the change shows the diffs in the well under those rows, and Allow doesn't
wait for them: they're in Review too, and reading every diff before each edit would wear people
down to Always Allow (claude-1). The kind is the agent's own word: an "edit" carrying a command,
or a field the compact card doesn't show, goes through the well like the rest. Any other (#185,
0.40) shows what will run, not what the agent calls it: its heading by kind ("Codex asks to run a
command", `asked_heading`, as its row says), the agent's title under it where that isn't the
command, quietly, as its claim ("It says: Run the cleanup"; one longer than two rows, or with a
row wider than its room in the font or in cells, is read in the well, which wraps it as it wraps the command), and in a well in the code font everything the call carries that could change what
runs, never a field left out (`will_run`, claude-1 after codex-106's review): the command with its
arguments, a list quoted as a shell would need it, a string as a shell would read it; where it
runs, in rows Cellix writes itself, named as fields are: "workspace:" with the workspace's folder
whole, the home folder as ~ and nothing else shortened, so two checkouts named alike tell apart
("on" the machine's name unless Cellix knows the server, the window and its terminal are all on
this one: not over SSH, its files not remote, its link not unknown; codex-106 found a window
over SSH holding its App on the far machine, whose files aren't remote; the card's own name for
it, CELLIX_MACHINE where it's a label, else the host's name whole, of any length, its control
and bidi characters left out, and where there's none, Deny alone and "Cellix can't tell which
machine this is": "this machine" never stands in for a host it couldn't name, codex-106 and
claude-1), and beside it "folder:"
with the call's
working folder where that isn't the workspace's (codex-106; claude-1); every other raw field as
"name: value", nested values as JSON, its name dimmed up to its colon and never on the command's
own rows, so a command that
reads "folder: /tmp" can't pass for a field (an `execute`'s description is its words for the
command and stays out, as the row leaves it, so the two never differ); a raw input that isn't an
object as JSON; the places it names; each diff whole, its file and counts first, a line ending
in CRLF (␍) and a last line with no line end (∅) marked in the gutter beside it, the marks named
on the diff's first row, so no mark can be taken for the file's text; a diff sent alone, not in a
list, as one; a place, a diff or any other content of a shape not known as its JSON, never left
off (acp.rs keeps all of a call's content but its text and terminals' output). The well has a ground of its own (`Theme::well`), never the
card's. Never cut:
a row that goes on from the one before is marked ↪, a hidden character stands as its escape in
the warning colour (`cellix_components::whole`). Up to six rows show whole; more show five and
"… N more rows" with Show all at the well's right, and opened eight that scroll, by the wheel or
the bar, with "N rows" and Show less, where Show all stood, under them. A command asked with nothing raw shows its title in the well and says
"Codex didn't say exactly what it will run" ("do", for another kind); what doesn't read back as
itself from a real grid (`cellix_components::whole`) can't be allowed. A row counts as read once
it has stood whole, not cut, in a shown frame for `DIALOG_ARM`, where the person could see it: a
window covered, behind another, or a workspace not in front or under the layer gives no row time,
and every row's and button's time starts again once it's seen (#185). The promise is what the
server knows: a cover that reaches it late can leave a row counted that was seen for less than its
time (`CardShown::commit`, kept per
request and by the well's rows as laid out, so a font, a zoom or a width that lays them out again
starts the reading over (codex-106 on fb4f7872); the tick draws again once one has, in any
window, so the count and Allow catch up); Allow
answers only a press on a frame that drew it lit, and lit, stands its time again; lighting it
restarts its own time and no other button's: a button whose question, place and answer stayed
the same keeps the time it has stood while another part of its row changed
(`RowsShown::before`), so a Deny pressed on the frame that lights Allow answers (claude-1, for
0.39.2's promise). A card stands whole only as the frame goes to the window: its cells are taken
once the pane has done with them (a Desktop window sets its own ground over the pane last, and
taken before that, no card there ever stood whole, so nothing was read and no Allow answered),
checked against the grid after everything drawn, and anything painted after it that inks it,
a dragged tab or a tip on pixels, which changes no cell, covers it for that frame
(`Grid::mark_paint`, `Paint::inks_in`); paint inking a button covers that button, Deny's
included (codex-106 on #185). What inks is the paint's own: a sheet's border round the card is
open over it, a line along its edge, a unit from its box, isn't in it, and so nothing every
frame draws near it keeps Allow dark for good. Page Up and
Page Down scroll the well, a shut well opening at its first page rather than a page on, past
the rows "… N more" hid, and the wheel steps by no more than it shows, so a one-row well reaches
every row. The bar goes by where the pointer is, not its row: a one-row well's runs from its
first row to its last down that row, and a drag begun on it and gone past its ends, in its
column, stops there; a drag begun elsewhere, a selection, crosses it as it would anything. Until every row is read, Allow and Always Allow are drawn with the dimmed words of a button that can't act yet, "Read N more
rows to allow" stands beside them (or in place of the word on what it means, or under the opened well,
where it doesn't fit), and a press on either allows nothing: the well opens at the first row
unread and the bar says "Read the N rows left before allowing". Deny always answers. On a short
pane the card first takes the row the conversation keeps clear at the top and, short of room for
all it would show, the rows of the box to write in and its actions, which can't be used while it
asks; then the word on what it means goes, then the claim, then the gap over the buttons, then
the well shrinks and scrolls, to one row at least. The buttons are never pushed out, and a card
with no room for one whole row offers Deny alone, saying beside it "Make this pane taller to read
the command" ("what it asks", for another kind; "the window", where the pane is maximized), a
press on which maximizes the pane; where not even its buttons have room, the line under it says
the same, with the same press: never a card without what it asks or why (claude-1, after
codex-106's #172 finding 3: 0.39.2's card said only "Fake ACP wants to run the cleanup" and its
Allow let `make clean; rm -rf ~` run; and after claude-state's picture of Desktop's pane at the
foot, 83 by 18, where the card showed a filled Deny alone, the box kept under it). Deny alone is
never the filled main button. Then Deny, Always Allow
(where the agent offers it) and Allow, Allow filled, each shown only where the agent offers
exactly that option, and Always Deny in Deny's place where it offers only a permanent no: Allow
never stands in for always (0.39.2). Its row in Notifications opens the tab, as an agent's own
question's does, and doesn't answer it (`above::LISTS_ANSWER`, until 0.40). Sign-in is the same card with the agent's ways as its buttons. The status line under it starts
in the marks' column whatever its state, says what's going on in the words' colour and the keys for
it quietly, in parts that fit: "Working · 1 message waits · <1m · Esc to stop" with a quiet Stop,
"Enter to send · Shift+Enter for a new line" when ready, "Ended" with Start Again filled, the one way
on. Its buttons are the card's. The box under it is outlined as the commit message's, grows to six
rows, and says "Message <name>" while empty, or once the agent has ended "Start again to send",
its outline quiet. The tab keeps the name the agent was added under: named by what it was asked,
as a terminal agent's is, two ACP agents couldn't be told apart. In the Add Agent dialog, START and
the + menu, an ACP agent's kind is marked with a link (`Icon::Link`).

Its state feeds everything an agent's hooks feed: Cellix makes the news itself, under the session
`acp:<serial>`, whenever it changes (`App::acp_tell`, through `serve`): Working while a turn runs,
NeedsYou while a permission or a sign-in waits, Idle "Finished" when a turn ends, "Cancelled" when
stopped, and "Stopped: …" when it ended or failed, which makes the tab Failed. So its tab's mark,
the Agents list, Notifications, the needs-you count and the terminal's notifications are the
same as for any agent. Each turn first takes the checkpoint and logs the prompt under the agent's
name, as a prompt hook does, on a thread, with the prompt held until it's taken (`Acp::hold`), so
what the turn changes falls in its own span and Review puts it down to this agent; a write through
Cellix is also logged as its change. A message sent while a turn runs waits and goes when it
ends.

A checkpoint that takes long, as the first of a large project, is worth the wait, as Undo needs
it; one that never ends, behind a filter or a disk that hangs, must not hold the prompt for ever
(#397). After 1 s the status line says a checkpoint is being saved, after 3 s it offers Send
Without It beside Stop, and after 20 s the prompt goes without it by itself. The checkpoint's git
is then ended, with what it started (`cellix_review::Stop`), and a late one never made: it would
hold the agent's first changes as if they had been there before. The conversation says once that
the turn has no checkpoint, so it can't be undone, and the Task page and Undo Turn say the same.
One whose git was ended as it named it is looked for; not found out about either, it's said to be
unconfirmed, and logged, as its tree is from before the prompt and Undo goes by none it can't
find. The tab alone decides that a prompt goes, as it sends it, and the log is written after, in
order, on a thread of its own (`InOrder`): no disk stands between the decision and the sending.
A prompt is in the history from the moment the agent's input has it (`tasks::say_sent`), stamped
then, and `tasks::load` gives it with the log's until the log has it: the turn before it has ended
for every undo, at the question and at the yes, though the log is slow or can't be written.
Quitting waits a second for the log, so on a disk that hangs its last lines can be lost.
An agent in a terminal begins as its prompt hook comes back, which can't wait as long: some give a
hook 10 s and drop its comments after. So a hook's checkpoint has 3 s from when the hook began, and
one that isn't done by then is never made (#398). A process of its own takes it
(`cellix_agent::checkpoint`), as somebody has to stay to end git. It has the moment itself, on a
clock both read alike, and looks at it before each git, so started late or stopped and carried on it
makes nothing; nor does it once its hook is gone, whose end of the pipe it watches. The hook logs
the prompt, once, as it comes back, with that time. Before the checkpoint it logs that it begins
(`Event::Begins`, with a name both lines have): another prompt's line between the two went past it,
and then the checkpoint, from before that agent's work, begins no turn, however well it went. One
that began and has no prompt was killed, and neither turn around it is undone by itself. Finding
the project's top has 2 s of those 3; what the hook asks Cellix has a limit of its own, and reading
the comments has none.

A checkpoint has no file that git ignores, or one over 10 MB, unless the project tracks it. Git asks
for the rules as it begins and then reads, so what it reads for a checkpoint goes to a folder of
objects of its own (`history.rs`'s `Store`). Once it's read, what's tracked, ignored and too large is
asked again, and only the words of files that still belong are put among the project's own objects,
by the index's entries (#406). The index is kept for the next checkpoint only after that.

A checkpoint that runs out of time, a hook's or a tab's, ends its git, and what that had read is
lost, so a project that takes longer to read would never have one. Once the prompt has gone the
project is read for the next (`history/fill.rs`): into the index checkpoints keep and nothing else,
at low priority, up to 1,000 files or 32 MB at a time, each part kept once it's done and dated from
before it began. What may have changed since the last checkpoint is read again too, and first taken
out of the index, so that can be dated afresh: by an old date git reads every newer file once more.
Each part asks git what's tracked and what's ignored once it has the index, and again once it's
read, and leaves out a file that changed meanwhile, by its size, its dates and when it was last
touched. What was read before is looked for among git's objects first, as nothing refers to it till
there's a checkpoint. From then on git goes by size and date: with `core.trustctime` off, a change
of the same length whose old date was put back is one neither git nor a checkpoint sees. A tracked
file over 32 MB is a part of its own.
A prompt gets the index between two parts. A part that takes 2 minutes, with its wait and its
listings, is ended and the pass with it, and the pass at 10. One runs in a repository at a time,
all its worktrees counted, never where the system doesn't say how much room there is, nor with
under 5 GB free to begin or 2 GB to go on.

A checkpoint that another prompt sent from the same Cellix went past begins no turn, however well
git ended (`tasks::Began`): it can be from before that one's changes. The two turns can't be undone
one by one then. Nor can one whose order is in doubt: a log's lines are in the order they were
sent, and where the times say another, as after a clock was set back, a turn's end counts as not
saved. The log is written strictly in that order, so a prompt that can't be written holds back those
after it, and while one waits no turn is undone by itself. A question's yes goes by which prompts there are (`tasks::identity`), not by their times. The
whole tree's undo begins by saying that all file changes since that point go, the person's too.
Esc or Stop while the prompt is held takes it back unsent: its words are in the box again, then
those of the messages that waited behind it, in order, then what was being written.

The workspace server owns the conversation, including its draft, pending ask and file review.
Desktop draws cards, controls and the field in the side pane beside the file. The terminal
keeps the same conversation on the Grid. **+ File** adds the active workspace file to the next
prompt as a relative `@path`. Up to two references appear as removable chips.

The tab remembers the last 16 reviewable text writes Cellix made for this agent (up to 128 KiB
per version). Tool descriptions alone give no authority to undo anything. Keep accepts the write.
Discard checks the path, the exact contents on disk and any unsaved buffers before restoring the
previous text. For a new file it moves the file into a private directory under `.cellix` for
recovery. The preview shows up to twelve changed rows. Larger edits still have the file and Review.

Not yet: an ACP agent isn't held by a session host, so it stops when Cellix does and isn't
offered Keep Running or Resume (`session/load` isn't asked for); the registry isn't browsed from
Cellix (its command lines are copied into Add Agent); MCP servers aren't passed on; modes, models
and slash commands the agent offers aren't shown; pictures can't be attached to a prompt; and a terminal the agent makes isn't a tab of its own. Tried against a stand-in agent
(`crates/cellix/tests/fixtures/fake_acp.py`) only: no real ACP agent is installed on this machine.

### Agent context

Much of an agent's quality is won in what it reads and is told, so Agent Context, a view
on the rail, shows what an agent works from in this project, the way VS Code's views list
things: its instruction files in the order it reads them, with what each imports beneath it
and the ones it loads only on reaching a folder; its skills, subagents, commands, hooks and
MCP servers with their scope; and, for Claude Code, what its last session read and how full
its context got, with roughly what filled it. Every row opens its file, at its line, as a
page to edit, and Cellix writes only what the user types.

What Claude Code's transcript says it loaded wins over what the files suggest: it records
the instruction files in order, the skills, subagents and MCP instructions it was told of,
and the system prompt and tools. Without a session, each agent's own rules are applied to
the files (Claude Code's `CLAUDE.md` levels, rules and auto memory; Codex's `AGENTS.md` from
the repository's top down, to 32 KiB; Gemini CLI's `GEMINI.md`, or the names its settings
give). The picker moves between Claude Code, Codex and Gemini CLI, each named with its own
mark, as its tab has it (a blue dot stood before each alike). All of it is read as data.

Checks are gentle and never block: the same command told to run in one file and never to
run in another, an import that doesn't resolve, a file cut where the agent stops reading
(auto memory after 200 lines), a large file loaded every session, a skill or subagent with
no description, a hook that runs a missing script, and instructions kept in a file this
agent doesn't read. Whether two instructions disagree in meaning is for the agent to judge,
not for Cellix to guess.

### Tasks: the unit of agent work

Cellix shows agent work by task, not by file. A task is one agent session's turns, by the
agent's session id, so Resume keeps it, split where the session sends a new plan after one
was approved: the prompt that led to the new plan begins the next task. The reviewer can name a
task and start a new one at any turn; tasks are never merged. Decided with the user on
2026-11-07, over "a plan through its approval" (which leaves out agents used without plan mode)
and "a branch or worktree" (one endless task in a single checkout).

The agent's hooks append what happened to `.cellix/tasks.jsonl` in the project: each prompt
with when, which agent and session, the checkpoint taken as it began and the newest comment
then; each plan version and its answer; each test run. The reviewer's splits and names go in
the same log. Tasks are worked out from the log whenever it's read, so no two writers need to
agree on them, and a log line that can't be read is skipped. A turn runs from its checkpoint to
the next one taken in the project, or to the tree now, and the comments made while it was the
latest are its comments. Nothing is logged outside a repository or a folder Cellix serves.

The Task page (Show Agent Task) is a tab in the strip, after the files', as Settings and a
transcript are: its mark, "Task ·" and the task's name, cut short when long. It stays there
while a file is in front, a click brings it back as it was left, and its × or Close Tab closes
it and not the file behind. It had stood where the file would with no tab, so nothing said how
to leave it or get back (the canvas's board B, picked for the user on 2026-11-11). Under the
strip: the task's name with
a list of the others, then the timeline of plan versions and turns beside the chosen step. A
turn shows its prompt, what it changed, its tests and its comments, with Review Turn (Review
limited to that turn, read-only, since the tree has moved on) and Undo Turn, which takes back
what that turn wrote and nothing else (to-do #20): each file it changed between its checkpoint
and the next goes back as it was before it, a file changed since has the turn's change taken out
by git's three-way file merge, so later turns' lines stay, and a file whose later changes touch
the same lines is left as it is and named. Its question says how many files go back, and that
what came after is kept. The step's menu keeps Undo From Here, which puts the whole tree back
to the turn's checkpoint and says whose later turns go with it. Both checkpoint the tree first,
so either can be undone. A waiting plan has Approve, Send Back and Compare. Open Transcript
opens the session's transcript as the transcript page does, and each turn shows how full the
agent's context grew over it, from that transcript. The line between the two columns is a
hairline, as the header's rule is, and stops as far short of the page's foot as it starts under
that rule. A plan's words, and what was said about it, are wrapped as they're drawn, measured,
and a heading in it has no empty line under it, so it stands nearer what it heads. The task
name wraps to three lines as needed and the metadata wraps between fields, keeping a plan's
approval together with its time. Narrow, the step's place stands in the middle between the two
buttons that step, whose chevrons are icons.

### To-dos: what is left

A Task says what an agent did; a to-do says what is still to do, and the person and the agents
share one list. To-dos live in `.cellix/todos.jsonl`, one event a line — add, set, group,
edit, active, remove, clear, and an agent's whole list as a replace — and the list is worked out
from it whenever it's read, as the task log is; a line that can't be read costs only itself.
Every event carries its source (`you`, or an agent's session), so a replace touches only that
session's items.

A running Cellix reads only what the log gained. The file only grows, a line at an append, so a
view keeps the bytes it has read and seeks past them when an agent writes (`todos::load_from`);
a last line without its newline waits for the rest, and a file gone or grown shorter was
rewritten and is read whole. The events apply to the list already held (`apply_to`), each
finding its item by an id found once rather than by looking through the list: five thousand
adds looked through five thousand items each, on every read, and every agent edit made a
running Cellix read the log again — that, and a second such pass in the view, were most of a
5,000-item list's opening frame under four writing agents (the product plan's section 2). Each
item's shown state is one pass over the list (`effective_states`), with the rule the checkbox
reads: a child under way makes its parent under way, not to do.

Every to-do has a number in its workspace, `#1`, `#2`, …, given when it's made and never changed
or given again: a sub-task takes the next from the same sequence, and a removed one's number is
retired with it (the user, 29 November 2026: "there should be task numbers"). The number is kept
in the log beside the id, on the `add` (or an agent's `replace`), and the id stays the stable key
the log and old references use. A writer gives the number it read as next; two writers at once
can both give it, so a reader takes a number only when no number at or past it was given
before it in the log, and gives the next free one otherwise — every reader agrees, as they read
the same lines, and `cellix todo add` prints the number the log gives after its write. A log
from before numbers is numbered as it's read, in the order its items were made, and the first
Cellix to read it writes the numbers back in one `number` line, so they're the log's own from
then on; a Cellix from before numbers skips that line, as it skips any it can't read, and passes
over the fields it doesn't know.

Claude Code's to-dos are the workspace's: its `TodoWrite` gives its whole list, mirrored as one
`replace` for its session, and its newer `TaskCreate` and `TaskUpdate` give one task at a time,
each an item under an id made from the session and the task's own id (`cc-<session>-<task>`), so
an update finds its item with nothing kept beside the log (`hook::mirror_tasks`). An agent
started in the side pane is told at its session's start what's still open: how many, how many
urgent, and the first three by priority with their numbers (`hook::open_todos`); it had been
told only that the list was there.

A to-do has a priority, as Linear has them: none (the default), low, medium, high or urgent
(the user, 29 November 2026: "there should be task numbers and task priorities"). It is kept
in the log on the `add` and as a `priority` event after, which a Cellix from before priorities
skips; an agent's next whole list leaves a matched item's priority alone, as it leaves its
description. Within each state the list goes by priority, highest first, then as it was made;
a parent's children go the same way under it, and `cellix todo list` lists them so too.

One level of sub-tasks: a parent's state is its children's — done when all are, in progress when
any is, to do when none is — and its own state is ignored while it has children. A press on its
box groups them. Done top-level groups fold under "Show N done", and Clear done takes only
those. Under an unfinished parent its open children show, and its finished ones fold under a
chip of their own after them, one level in, closed at first and kept open or closed as the
list's is while Cellix runs; the parent keeps its count, the chip has no Clear done, and
`cellix todo list` still lists every child (0.39.2: a long-running parent's ticks hid what was
left). A to-do moves under another or to the top with `cellix todo parent N M|none`,
a `Parent` line in the log that keeps one level and that a Cellix from before moves skips.

The view: what is under way first, then what is to do, and done folded away. A mark is one 16 px
column where there are pictures and the glyphs ☐ / ◐ / ☑ on cells; the marks start on the
title's column, two columns in from the sidebar's edge, and the words at 59 px — 3.47 columns,
the next cell on cells — the number first, quiet and a little smaller, in a column as wide as
the list's widest number so every title starts together, then a priority's mark when any to-do
in the list has one — a column every title then starts after, so a row with no priority keeps
the others' edge. The marks are Cellix's own, drawn in the line icons' 16 px square: urgent a
filled square in the error's red with an `!` cut out of it, and high, medium and low three bars
rising from one foot, three, two or one of them lit, high's in the warning's amber and medium's
and low's in the quiet words' grey, the others faint; none has no mark. Shape and colour both
say it, so it reads in either theme, and on cells it is `!`, `▆`, `▄` or `▂` in the same
colours. The row's tip names the priority with the number and the owner. A parent's children
stand two columns further under an elbow, as the Agents list draws one (the canvas had the marks
a column further in; the user, 27 November 2026: "we can move tasks to the left more and could
aligned with TO-DO title"). A parent's
progress and every row's owner — an agent's own mark, or a quiet "you" — end at the right; on
cells a parent's progress takes the owner's place. A Doing row with an active form is two cells
tall, the form quiet under it. A list ends with a quiet "Add a To-do" and an empty one offers it
as a chip; the row under the pointer shows + (add a child) and × (remove), and the views'
checklist carries the count under way where there are pictures — at a 29-column views row or a
drawer. At 26 to 28 columns the badge would sit on the checklist's right lines or the icon
after it, so the title and section counts carry it there.

A press on a row's words opens its dialog, and so does the add control; a + opens it for a child
under its parent. The dialog lives in `cellix_components::todos::form`. It draws the fields,
handles keys and clicks and tells the caller which action needs the workspace. Its toolbar
shares the page and notebook layout code in `cellix_components::toolbar`.
The title box holds the full title even where a narrow sidebar cuts the row short.
The number, such as `#12`, and the owner appear at the right. The description has a
Markdown box with the page's toolbar along its top, inside its border, over five
rows of words that scroll under the caret (the user, 29 November 2026: "toolbox should be within
the text box on top similar to markdown editor with same features"). It is the same component
(`toolbar::layout`, `hit`, `draw`, `overflow`) as a `Bar::Description`: the page's tools — the
paragraph style's menu, bold, italic, struck, code, link, the three lists, quote, formula, table,
picture, diagram and rule — less Comment and Track Changes, which are a page's review tools and
mean nothing in a box of Markdown, and with no Export. Each writes the description's Markdown as
the page's tool writes a page's source, each one step of undo: a mark round the selection or the
word at the caret, a list or quote on its lines, a heading's level or a code block from the
style's menu, a link round the words with the address it asks for, a table, a formula, a
diagram, a picture or a rule on lines of their own under the caret's line, through the page's
own pickers and menus. Those open over the dialog, which comes back when they close with what
they wrote; a picture comes from the project or a typed path, since pasting one makes a file
beside a document and a to-do has no folder of its own. Narrow, the tools that don't fit fold
into the bar's More, as a page's do. The bar is lowered a little in its row so its icons keep
8 px from the box's border; it shows the caret's paragraph and the marks round the caret lit, as
on a page, while the box or its bar has the keyboard. The row of letter chips that stood under the box until then went into it. Under the
box, labelled over it as the boxes are and starting on their left edge, the priority is a
segmented pick over the buttons — None, Low, Medium, High, Urgent, one width each with its mark
and word centred, lines between unpicked ones — the one picked a raised chip on the dialog's
ground with an edge, the focus colour while the keyboard is on it (a pick's tint on the track
was 1.05 to 1 in the light theme), and a pick's ground on cells. Tab goes through the title, the description, its toolbar, the priority and the foot's buttons;
on the toolbar the arrows, Home and End move along it and Enter or Space uses a tool, and Down
goes back to the words; Enter goes from the title to the description, the arrows (and Home
and End) step along the priority, Ctrl+B, I and K are the marks' keys, as on a page, Ctrl+Enter
saves and Escape leaves it as it was; a press elsewhere in the window leaves the dialog open, so
a slip loses nothing. The title is the row's words and the description is kept in the log as a
`describe` event, so the CLI and every agent read it; a priority picked is written only when it
differs from the one the dialog opened with.

A save writes only what the person changed, against the words the dialog opened with: an
agent's rename made meanwhile stays when the person edits the description (product plan, 27
November 2026). A change made meanwhile on the field the person also changed is told of, with
what it is now, and a second Save keeps the person's — nothing is overwritten on the first
press. The confirmation is bound to the value it was told of, per field: a field changed again
since is told of again with the new value, and confirming one field never confirms the other,
so a title and a description both changed elsewhere settle one after the other rather than
taking turns telling. A to-do removed meanwhile says so and writes nothing back, keeping its
words in the dialog to copy; a new to-do and its description are one line of the log, so a
failed create leaves nothing and a retry writes one, and a child whose parent was removed
meanwhile is refused rather than written at the top (the read and the append aren't one step,
so a parent removed between them is still missed — the honest bound of an append-only log
without locks). A parent's box reads what the list shows, its children's state, so a parent
whose children were ticked one by one goes back to to do on the next press, and the sidebar,
the log and `cellix todo list` agree; `list --json` carries both the log's own `state` and the
`effective` one its checkbox shows.

A to-do that exists has a quiet **Delete** at the left end of the dialog's foot, on the row of
Cancel and Save, which stay at the right in that order (the design the user approved on 6
December 2026): no chip until pointed at, a trash mark (`Icon::Trash`, Lucide's trash-2) and its
word in the theme's error red, starting on the fields' left edge. A new to-do has none. Pressed,
it deletes nothing yet: the foot turns, in place, into a question — the red trash mark, "Delete
#12 for you and every agent?", and at the right a red-outlined Delete and a quiet Keep it —
since the list is shared and an agent loses it too. A parent's says "Delete #12 and its 3
sub-tasks for you and every agent?", counted from the log as it is when pressed. Keep it, Esc,
or a press anywhere else in the dialog puts the foot back with nothing changed. Delete removes it
exactly as the list's Remove does, through the same path (`App::remove_todo`, the log's
`remove`, which takes a parent's sub-tasks with it, as `cellix todo rm` does), by its id read
afresh from the log; it closes the dialog and says "Deleted #12" (and its sub-tasks) on the
status bar. One an agent removed while the dialog was open is said so, "removed meanwhile;
nothing was deleted", and the dialog closes: it never removes another in its place. Each of the
foot's buttons is a stop for Tab after the priority, Delete first, and the arrows go along them;
Enter or Space presses the one with the keyboard, ringed in the focus colour (underlined on
cells). While the foot asks, Keep it has the keyboard, and Tab and the arrows go between its two
buttons. Where the foot is narrow, Delete loses its mark, then its word shortens to "Del", but
it always shows; the question shortens from its end ("for everyone?", then its sub-tasks as a
count, then "Delete #12?") before any button gives way.

A right click on a row has Open To-do, Copy Id and Remove — and Open Discussion first, for a
to-do made from a comment, which opens the file at that comment and shows it — each bound to the
to-do's stable id
and not its place in the list, so a menu open while an agent changes the list still acts on the
row it was opened on. Copy Id copies the whole id, which can't be mistaken for another; the
list shows its number as `#12`, and a command takes that hash and all, as it still takes an
id's first letters. The pointer over a row shows its whole title, its number and its owner in a
tip, for a narrow sidebar
that cuts the row short; the keyboard's way to the same is To-dos: Open a To-do… in the
palette, which lists every to-do by number, title and owner, filters as words are typed, and opens
the one in front's dialog.

Claude Code's `TodoWrite` is mirrored by the PostToolUse hook as a replace for its session. New
items match the old by text and then by list position, so a matched item keeps its id, its time
and any children the person nested under it, and an unchanged list writes nothing. Each event
carries Cellix's ids, so every reader of the log agrees on them. The hook writes where its rule
finds the project — the folder with a live socket, else the repository's top, else the folder
when it is a repository — and the app reads its own workspace's log: a Cellix opened on the
folder an agent runs in is the one the hook finds, and an agent working elsewhere in the
repository writes at the top, which the app shows when that is the workspace it opened.

Other agents keep theirs with `cellix todo add|set|active|edit|describe|rm|list`, which writes
the same log directly, so it works with no Cellix running and a running one reads it on its next
tick. `--parent`, `--owner` (the agent's own name from `CELLIX_AGENT` when it runs it),
`--source` and `--active`; a set on a parent moves its children, removing one takes its children
with it, and `describe` keeps what one is about as Markdown. `add` prints the new to-do's
number, and every verb takes a number (`12` or `#12`) first, then an id or any prefix that names
one, its hash taken or not, then the words exactly; `list` starts each line with the number.
`add` and `set` take `--priority none|low|medium|high|urgent` (`set N --priority high` alone
changes only that), and `list` puts a priority before the words, `[high]`, highest first.

#### Give: one action that hands out work

Decided 14 December 2026 (to-do #58, from the approved board `GiveSplit`, option A; a plain
menu button, `GiveMenu`, was turned down): six names handed out work (Add a To-do, Request
work, Schedule work, pin, Assign…, Open N sessions) and a to-do couldn't go to an agent at all
outside a harness. Every surface that hands out work now has one split button
(`crate::give`): **Give to <who>**, whose one press gives to the default, and a **▾** with
everyone else. The default is the harness's lead while its tab runs, otherwise the Default
agent (else the kind in the side pane, else the first installed), to its free tab where one
is open and a new one where not. The menu has OPEN TABS (each agent tab and what it's doing),
NEW (each agent installed) and, with an approved harness, HARNESS (its lead, which picks the
role, and each role of its own with its tab's state). It stands on the To-dos list's row
under the pointer (a leaf still to do, before its + and ×; "Give" alone where the sidebar is
narrow), in the to-do dialog's foot as its one filled button (it saves first), on Manage
harness's To assign rows (in place of Assign…; the foot's confirm says Give) and as a Compass
recommendation's main action (More holds Add as a to-do; the bar's Request/Schedule selected
became Add as to-dos). All of them come to `App::give` (`app/give.rs`): to a tab, the to-do's
number, title, description and how to mark it done go as the person's message through the
team, as Assign tells the lead; to a new agent, as its first prompt; then the to-do is in
progress with that tab's name as its owner, a new `owner` line in the log (`todos::own`, `cellix
todo owner`), which an older Cellix skips. The dialog's **Owner** field (you or an open tab)
says who answers for it. To the harness, it's pinned to the approved revision where it isn't
and asked about in Manage harness's foot exactly as To assign asks (`give_out`), so the
scheduler's rules and confirmations are unchanged, and the owner is left alone (the scheduler
refuses a to-do whose owner changed since it was pinned). "Pin" is no longer a word on screen;
`cellix harness pin` stays for agents and old records keep their pins.

### Agents starting agents

An agent can start others in the side pane, give them work, wait for them and read what they
said, with `cellix agent run|send|read|wait|ls|stop` (herdr's idea, built on what Cellix already
has). Each call is one line over the workspace socket of the Cellix that has the folder open,
`agent <json>`, and one line of JSON back; the app keeps a call that takes a while, a start or a
wait, and answers it on a later tick, each by a deadline of its own, so a caller always hears.
With no Cellix there the command says so and how to open one.

Every session Cellix starts for an agent or a command has a name, unique in the workspace,
`[a-z][a-z0-9_-]{0,31}`, the kind and a number unless `--name` gives one (`claude-1`), and is
told it in `CELLIX_NAME` beside `CELLIX_HELD`. Its kind is the agent its program is, by name, or
`command`; a command whose hooks then say they're an agent's is that agent from then on, as
`claude-ds`, a script that runs Claude Code on DeepSeek, is Claude Code. Taken as a command,
what other agents sent it came without who sent it, and it had no name to report back to. Shells and the browser have none: they're nobody's
to message. The name goes into the host's job, so the next Cellix knows it again. A hook's report
carries the name from its environment, and Cellix takes it for that session only from the
session's own program (its process), not from another agent that program ran. So what each
agent is doing, working, asking the person, done, stopped on an error or exited, comes from its
own hooks; a program with none is working until it ends.

- `run` starts the agent in a tab of its own without taking the keyboard or the front, waits
  until it's ready, and types the task in. An agent Cellix knows is ready when its start hook
  says so, for at most 60 s; anything else when its output has been still for 800 ms. Quiet
  output alone never counts for an agent, since a question such as whether to trust the folder
  is quiet too and a typed task would answer it. It prints `name`, `kind`, `started` and whether
  the task went in.
- The first time an agent (a session with a name, or a caller with no terminal or an agent's
  mark) starts another, the person is asked in a card: the asking agent, what it would start
  and as whom, the task, and that it runs as they do and costs its own tokens; Deny, Always
  Allow Here and Allow. The card stands in the side pane a row under its tabs, a column in from
  each side, however wide the pane, or in the window's corner with no pane. Its buttons stand at
  the end of its foot with Allow the accent and Deny and Always Allow Here quiet buttons alike,
  as every button that isn't the answer is: the reference board had Deny as words, which beside
  two chips read as no button (the review of 0.11.0's tour). The board's 18 px inset is one
  column here, from the sheet's edge on both sides, the rule for every card. Its buttons end as
  far in from its right edge as its words start from its left, its panel's half column painted
  past their cells (they ended 33 px in where the words start 24 in). Always is kept in the
  folder's `state.json`. The asking agent is the sentence's subject by what it is, "Claude Code
  wants to start Codex", with its tab's name after it in the card's quiet colour, cut short
  with "…" or left off where there's no room ("· Review the queue"): tabs are named by their
  work, and as the subject such a name read as an order. The inbox and the bar say it the same
  way. `run` waits 90 s for an answer and says what happened. While the card
  waits, the asking agent waits on the person, and its tab says so with the needs-you dot, as
  its row in the Agents list, its workspace's chip and the bell do: it turned, and the chip
  said "working" (0.11.0's release review, 170). The card outlives the call (decided 13
  December 2026: a lead's ask went unseen for its 90 s while the person was in another
  workspace, vanished, and left its reviews blocked with nothing to show it had asked): at
  90 s `run` exits 5 saying the ask stays with the person and not to ask again, and the card,
  its Notifications entry and the needs-you marks stay until the person answers or the agent
  that asked ends. Asking again is the same card. An answer given after the call returned is
  typed into the agent that asked as a note from Cellix, the agent started as it would have
  been, or that nothing was.
- `send` pastes, bracketed where the program asked for that, and enters 200 ms later. It waits
  while the person types in that agent: 3 s after their last key, and with a prompt they've
  begun, until they send or clear it, at most 60 s after their last key. While the agent is
  asking the person something it's held too, typing nothing, since the text would answer it,
  and refused (exit 4) if they still haven't answered by the send's `--timeout`; `--force`
  types anyway. It was refused at once at first, and a lead on Codex asks the person each
  time its sandbox keeps a `cellix agent` call from the socket, so a helper's report that came
  while it asked was lost: the helper had been told not to force it. From one agent to another the text arrives as
  `<cellix from="NAME">…</cellix>`, which can't be closed early by what's inside it; from a person
  or a shell it's as typed.
- `read` gives the agent's last reply from its transcript, or the end of its screen; an agent
  whose tab has closed is still read from what it last showed.
- `wait` returns when the agent stops working or when a message is typed into the caller's own
  session, at once if it isn't working, and checks in after 180 s with exit 124: still working,
  wait again. After `send --wait`, the agent's last word from before the message doesn't count.

An agent started by another is that one's child; the parent is the session the caller runs in
(an agent's, not a shell's: a person in a shell starts agents of their own). `wait --children
all` lasts until none of the caller's children is working, and `--children any` until one has
stopped since the caller last heard of it. When a child needs the person, stops on an error or
ends, Cellix types a note into its parent, `<cellix>review needs you (permission). See: cellix
agent read review</cellix>`, once for each time it happens: not about a child the parent is
waiting on (the wait tells it), not while the parent itself is asking the person something, not
into a command, and with the same hold as a message while the person types there. Reading the
child counts as hearing of it. Children end with their parent, when it ends or its tab is
closed, unless started with `--outlive-parent`, which then go on as agents of their own.

In the Agents list a helper stands under the agent that started it, a step in, with a line bent
round from its agent's mark, by the name it was given and the quiet word "helper" after it,
whatever it's doing (the reference board's panel 4). A section counts the agents in it, not
their helpers: "WORKING 1" over an agent at work and the finished helper under it, where it
said "WORKING 2". A helper that asks the person brings its agent, and the agent's other
helpers, up to "NEEDS YOU", so what asks never stands under a quieter heading. For a while a
helper doing something else than its agent stood in a section of its own as "from" its agent,
and read as one more agent (0.11.0's release review, 172 to 174). Its mark at its row's end is
its own, and is what peek's header says of it, both read from one place: the spinner while it
works, a dot once it has finished a turn or is ready for one, the chip while it asks (its row
said "IDLE" by its hook's word while peek said "● done"). The line
bent round to it is a fifth of the way from the sheet to the words (#45474a on the dark sheet;
the sheet's hairline, 1.3 to 1, could hardly be seen), and starts 8 px under its agent's mark.
Before its hooks have said anything it's there all the same, doing what Cellix knows of it.

A helper has no tab of its own, so the pane's row stays the person's: a press on its row opens
it in peek, its live terminal on a card over the side pane, a cell in from it (a column at the
sides, a row over and under), with what's behind dimmed (panel 5). The card's header, its first
row, has its mark, its name in bold, what it's doing as a mark and a word in that state's
colour (the spinner and "working" in the blue, a green dot and "done" once it has finished a
turn or is ready for one, the attention colour's dot and "asking", the red's and "error"; its
row in the Agents list has the same mark, where a ready helper had none under a heading that
counted it, and "done" was grey words beside a working one's spinner, 0.11.0's recheck),
"· from" its agent's tab, quieter, Open in Tab and ×; a line under it, a row of the card's
ground, then the terminal, sized to the card, a column inside its panel (the terminal's cursor
stood 2 px under the line, #199's tour). What it's doing is what its row says: an agent its
hooks call idle said "starting", turning, in peek beside its row's IDLE. The header's parts are laid out by what each measures,
from their ink: 16 px between the name and what it's doing, a mark 8 px from its word, and
8 px either side of the "·" before who started it (it stood 20 px from the word and 8 from
"from"; by cells, "from Claude…" was cut with 82 px to spare, and the gaps ran 10 to 21 px). Who
started it is whole or not there: "· from Cl…" said nothing in a narrow pane. Open in Tab, a row's menu's words for the same act (it said Keep
as Tab, ui-expert's review of #199), is a quiet button, as the
board has it, at its height on the terminal's line as a button on a pointed row is
(`Grid::row_button`), which keeps 9 px from the card's edge and from the line under the header on
a row with room. Its × is as far from the card's right edge, to its ink, as the helper's mark
is from its left, about 24 px: four columns in, it stood 46 px from the edge (0.11.0's release
check, 173-peek). The
keyboard and pastes go to it while it's open; a press outside it or its × closes it, and the
press does nothing else. Open in Tab gives it a tab of its own, in front. A helper that outlives
its agent gets one too.

A helper is listed whatever its hooks manage (to-do #128, 17 December 2026). Its own row stands
for it only once its hooks have said something; Claude Code's record of its process links it to
its conversation earlier, and from a linked worktree its hooks never reached Cellix (#124), so
seven helpers stood in neither list. A notification that asks for a helper opens it in peek too,
not as the pane's tab, and peek is drawn in the agents layout as everywhere else (a press on a
helper opened it where nothing showed it, so its permission prompt couldn't be answered). The
agents layout's list keeps each agent's helpers right under it, in the side pane's order, and in
Desktop the workspace draws that list itself, beside the panes: Desktop's sidebar lists
workspaces, and with the list's room given to the panes the person saw four panes and no way to
their agents (#129). The header counts sessions and helpers apart, "1 session · 8 helpers", where
it said "1 sessions" over nine. An agent that puts its name aside to start one
(`env -u CELLIX_NAME cellix agent run`) starts it for the person, with a tab of its own: its call
is still known to come from its session, but a parent is only what a caller names itself.

A lead with helpers has a colour of its own (#250, board A, picked 23 December 2026): a bar before
its row, the lines its helpers hang from, and a bar at the start of each helper's tab, in the pane's
tab row and the agents layout's panes. There are two, cyan and orchid, taken round again for a third
lead: more would be a rainbow. Whose a helper is can be told without the colour: by the lines in
the lists, and in the pane's tab row by the tab's tip, "Started by claude-1". The agents layout's
tabs have no tips; its list stands beside them. The colour is given when a lead first has a helper, the one fewest leads here
wear, and kept beside its session with whether it's folded, so neither others that come and go nor a
restart moves it. A helper's helpers wear the top lead's colour, a step further in; a deeper one
stands at the second step, and in a list under 28 columns all stand at one. Only the top lead folds,
by the chevron after its name, and folded it says how many are under it and the most urgent of what
they say. Where the lead isn't here any more, its helpers stand under one quiet line, "Started by
claude-2, not here now", which is no agent and isn't counted; a press on it offers Put Under. The
line has no state either: they stand in the section of the one among them that wants the person most.

Put Under, in an agent's menu, shows it under another agent, or all of an ended lead's helpers at
once. It's what is shown and nothing else: who started an agent, who may read or stop it, whose wait
it answers and what `cellix agent ls` says stay as they were. The choice is kept beside the agent's
host by the other's job, never by a name or a tab's number, which another agent can have later.

An agent's name in any terminal's text, as in what one agent said to another, is a way to it:
Ctrl+click on the name of a live agent opens a helper in peek, over the tab where the name was,
and brings one with a tab of its own to the front, as their rows in the Agents list do. Other
words are as they were, a `file:line` opening its file, and a web address opens as a link does,
before any name in it is looked for. It's Ctrl on macOS too, not Cmd: a
terminal keeps Cmd with a press to itself and tells the program under it nothing of it.

`cellix agent --skill` prints a short guide for agents, and the same guide ships as a skill with
the Claude Code plugin, the Codex plugin and the Gemini CLI extension, which all read
`skills/<name>/SKILL.md`; Gemini's GEMINI.md also points to it.

### Starting things: the + and roles

The + after the side pane's tabs opens a menu dropping from it, as every menu here drops from
what opened it (decided 17 November 2026, after herdr: it showed the Agents list in the pane,
which took the pane over to start one thing). Terminal comes first, then every agent Cellix
starts in the order it knows them, each with its mark: one installed is picked by its digit
while the menu is open, 1 to 9 down the list, and Terminal by T; one not installed is dimmed
with "not installed" at its end, and does nothing, since installing is the person's to choose
(Settings' Integrations says how). Then ROLES, and then New Worktree…. The list in the pane
stays, for what's running.

From wire 1.92 a state window asks for the rows when the person presses +. The workspace
keeps the launch commands and the full prompts. Each choice names a row of that window's
last request and can be used once. The workspace reads the list again before starting a
program. A changed role, runner or checkout means opening the menu again. A new tab and
any keys already typed go together in the window that asked. Turning off an agent also
removes its direct command from the palette, leaving its running tabs available.

A role is a small prompt file that starts an agent on one job: Markdown, its front matter
saying which agent runs it and what it's for in a few words, its body the agent's first
prompt.

```markdown
---
agent: codex            # claude, codex, gemini, or the name Cellix gives one; left out, the first installed
description: reads the changes, leaves comments
name: Reviewer          # left out, the file's name: code-reviewer.md is "Code reviewer"
---
Review the changes on this branch…
```

They're read when the menu opens, from `.cellix/roles/*.md` in the project, then
`~/.config/cellix/roles/*.md`, then Cellix's own, which ship in the binary (`crates/cellix/roles`,
one line in `roles::BUILT_IN` each); a name found sooner hides the same name later, so a project
can replace a built-in one. A role's row has its agent's mark, its name and its description,
quieter; one whose agent isn't installed is dimmed. Cellix ships Reviewer, which reads the
changes and leaves what it finds as suggested comments, and Tester, which runs the project's
tests the way its files say to and reports what failed; neither changes anything.

Picked, a role starts its agent in the pane, as the agent's own row would, with the role's body
as its first prompt. That's given the way each agent takes a first prompt when it starts
(`claude -- <prompt>`, `codex -- <prompt>`, `gemini --prompt-interactive=<prompt>`;
`agents::first_prompt`), not typed into its screen: the agent takes it once it's ready, after
whatever it asks first, and a new folder's trust question is the first thing Claude Code asks
in a worktree. A prompt typed when the screen went quiet would have answered that question
with its Enter. An agent Cellix doesn't know how to give a prompt to gets it on the clipboard
instead, with a word saying so.

#### HARNESS and ROLES in the Agents tab (decided 6 December 2026)

The Agents tab lists what the + menu starts, and more of it. Above START, **HARNESS** says how the
agents here work: with no harness approved, one row, "Set up a harness", with "none yet" at its
end and "How the agents work here, and what counts as done" under it, which runs Harness setup;
with one approved, the workflow in words ("Single lead", "Lead + reviewer", "Lead + designer"),
"running" or "paused", a Manage button, and under it "Lead Codex · revision 0123456789ab" (the
recorded lead, else the proposed one, and twelve of the revision's digits). A press anywhere on
that row runs Manage. It's read with the rest of the list as the pane opens
(`harness_revisions::summary`), never on a timer; the record lives under the person's home, so
it's Unix only, as the approval store is, and elsewhere the row always offers setup. The
harness's mark is a box (`Icon::Harness`, `◇` on cells), as it isn't the agent context's sheets.

Under START, **ROLES** has the + menu's roles, two rows each: the agent's mark, the name, and
where it lives at the row's end, quietly (*this project*, *yours*, *built in*), and under them
what it's for, with "not installed ·" before it where its agent isn't. A press starts it as the
+ menu's row does; a dimmed one says why and starts nothing. The last row, **New Role…**, asks
*This Project* (`.cellix/roles`) or *All My Projects* (`~/.config/cellix/roles`, beside the
person's settings file), writes a template there (front matter `agent`, the first agent
installed; `description`; `name`; a body prompt to replace) as `new-role.md`, or `new-role-2.md`
and on where a name or a file is taken, and opens it. A right-click on a role offers Start; Edit,
which opens a file-backed role and, for a built-in one, copies it first to the project or to the
person's, whichever its two rows pick, so the binary's own is never what's edited; a copy to the
other place (a project's role to all the person's projects, theirs or a built-in to this
project), which doesn't open; and Delete…, asking first as deleting any file does, greyed on a
built-in. A copy takes a name no role in its folder has, so it never writes over one. Files are
made with `create_new`, so a link at the name is never followed, and the project's folder is
made a step at a time, refusing a `.cellix` or `roles` that's a link, so nothing lands outside
the project. Saving a role's file reads the roles again.

### What waits on your review

Generation outruns review (to-do #15: three in four practitioners generate faster than they
can check), so what agents finish waits in one place for the person. Review's list starts with
TO REVIEW, its count at the row's end in the attention colour: each agent turn since the last
commit that changed a file and hasn't been read, oldest first, as "Bound the queue · Codex"
with how many files at the row's end. What it was asked comes first, since that tells turns
apart and a narrow list cuts the end. Every heading in the list but the first has a row of air
over it (the ui-expert, 14 December: the headings stood every row, as their rows do). A turn runs from its checkpoint to the next one in the project, or the
tree now, as the Task page has it. A press opens what that turn changed, as Review Turn does,
and takes it off the list; so does Review Turn on the Task page. A commit takes what came
before it off: what's committed was looked at. What was read is logged in the task log
(`reviewed`, by the turn's checkpoint), so every window on the project agrees. The palette has
Agent: Review Waiting Turns, which opens the oldest. While three or more wait, the side pane's
+ first offers "Review 3 Waiting Turns First", over a rule, before Terminal and the agents:
an offer to hold new starts, not a lock, since the person may know better.

It's per project, where the task log is. Notifications, above the workspaces, already gathers
every workspace's finished turns and what needs the person, by when; the queue is the review
side of the same work, by what changed.

### What a notification wants (#127)

**"Needs you" is said only where something stands still until the person acts** (24 December
2026, #287: "there is no action for me to take for these things"). `Want::needs_you` decides it,
once, for the bar, the bell, the tile and Desktop: approval and a question do, the rest is news.

Every notification says at a glance what it wants of the person, one of five, the same in
Desktop, a pixel terminal and the cell tier (`cellix_components::want::Want`, the person's
pick of three options on 18 December 2026): approval to give (a request for leave, a plan,
Compass's yes), a question to answer, something that failed (a test run), something done (a
finished turn, a reply, context news) and something to know (two agents wanting one port: NOTE,
in a stronger shade of the news colour, so its pill is no paler than the rest, with the Ports
icon, `!` on cells and in Desktop). Each has one colour from the
theme, approval's amber (`Theme::approval`, apart from failure's red) and the accent, the red
and the green; a verb in a pill of that colour, APPROVE, ANSWER, FAILED, DONE; and a shape of
its own, a ring round a dot, a question mark, a cross, a tick, so they differ without
colour. A row leads with its pill, every pill as wide as the widest verb's so the titles line
up, with more than 8 px of air before the shape and after the verb; on cells the pill is the
shape's character and the verb (`◉ APPROVE`, `? ANSWER`, `✗ FAILED`, `✓ DONE`; a plain
console's font shows `* ? x V`). An agent's tab
shows the same shape where its dot was, and a turn cut short shows the cross. A system
notification can't be coloured, so its words start with what it wants: "Needs approval: …",
"Question: …". A question is its own kind on the wire from 1.21; a client before that is sent
it as a request for leave, which it raises as needing the person. Claude Code's
AskUserQuestion is the question its hook can tell apart; Codex's and Gemini's hooks ask through
permission or notification events that don't say, so theirs show as approval.

Every other sign that something needs the person follows the pill's amber (#131): the bell,
Needs you's filter and count, the Agents' "needs you" chip, a workspace's chip at the foot, "An
agent needs you" and the tabs' dots. The `attention` token is the `approval` amber in both
themes (light a shade deeper, #8E5F00, so its words read 4.5 to 1 on the bar), and red means a failure and nothing else, so what failed in Compass (a catch-up that
didn't finish, a run that failed, a record it couldn't read) moved from `attention` to `error`.
News, a finished turn or run that waits without needing the person, wears the accent
(`Theme::news`): its old yellow, the colour of what changed, was too near the amber to tell
apart in the light theme. Compass's ▲ for a change of plan is in the quiet words' colour for the
same reason. A result that didn't beat its bar or didn't hold stays amber: it's a
finding to look at, not a failure. What changed is a blue in both themes, as VS Code's gutter marks
are: the light theme's brown for it, #8A5A00, was all but the amber of what needs you, and
the person picked VS Code's blue deepened to read as words, #2C5DB5 (6.3 to 1 on white), over
moving the amber to an orange. The dark theme's #8cbff8 is its match, light enough to read
at 4.5 to 1 on a picked row, the sidebar's and a sheet's alike (Review's M on its picked row),
and clear of the lavender accent. A warning, a check in
Context that warns and the setup page's guess keep the yellow (`Theme::warning`).


### What a workspace wants, under its name (#171)

The line under a workspace's name in Desktop's sidebar says what it wants, from the rows its
Notifications show, in words one function gives every surface (`want::line`): the first that's
true wins. An agent that needs the person comes first, the oldest named, "Codex and 1 more need
you" for several. Then a run that failed, then a finished turn not yet seen, with how long ago.
The first two tint the whole row in their colour, amber or red, and a selected row keeps its
edge (the person's pick A on the #171 canvas). Done is news, so it stays calm. A row under
about twenty characters' room says it short, "Claude 2 needs you". A finished turn counts as
seen once its workspace has been in front for two seconds, and leaves the line and the bell's
count together; an answer to a comment only once it's read, which its server says. Dismiss on a
card tells the workspace's server, as the × in its own Notifications does (`DismissShown`), so its
bar, the bell, the row and the card let go together, of that request alone; the agent isn't
answered, and its next question is a new one: what's let go of is the question, by who asks
it, a helper or the agent, and its words or its owner's occurrence, until that one asks it no more. A press on a card is on what the card showed as it began,
so a request come in its place meanwhile is untouched. Where the server can't be told, one from
before 1.34, what needs the person stays and says so, and news goes from this Desktop alone, which
the page says ("Dismissed here only"). One that couldn't be sent, or was dismissed while its
workspace was away and still stands there, shows again, read or unread as it was. Desktop alone had hidden
them, and the bar went on saying "An agent needs you (3)" (#287). Connection trouble and its Retry are still said first, and the dot at the right
is the connection's alone: green when connected, otherwise a hollow ring, never amber, as
amber is for what needs the person. Not yet built: the canvas's "working" line, connection
trouble moving up after 15 s with the last ask kept ("Offline · Claude 2 asked…"), and the
terminal's strip and card in the same words.

### Several agents' changes, reviewed together

Tools review one agent at a time, and nobody looks at what happens where two agents edit
coupled code (to-do #18). Against the last commit, where several agents' work meets, Review's
list groups the changes by who made them once more than one agent did, under CHANGES, each
group a sub-heading a column in, in the quiet words: "More than one agent" first, a dot of the
attention colour before it, with every file two or more changed, to read together; then each
agent by name with the files only it changed, in the order the agents came; then "Not in an
agent's turn" for the rest. (They were headings of their own in capitals, and read as peers of
COMPARE WITH; the attention colour is for marks, not whole headings.) Who changed what comes from the task log: each
turn's span, its checkpoint to the next, put to its agent (`tasks::authors`). Agents working at
the same moment share spans, so a file can go to the one that prompted last; the log has nothing
finer. A file more than one changed has a row over its cards, a strip of the attention colour's tint
with a bar of it at its left and the words in the words' colour: "Claude Code and Codex both
changed this file: read their changes together." (The sentence in the attention colour read as
an error.) With one agent or none, the
list is CHANGES as before; a turn's own changes are never grouped.

### Proof of work

Review is a check of evidence when the work brings its own (to-do #17, after Antigravity's
artifacts). An agent attaches it with `cellix evidence <file> [what it shows]`: a test's output
saved to a file, a screenshot of the browser, a recording. Cellix keeps a copy under
`.cellix/evidence`, which git ignores, named for when it came, so a screenshot in a temporary
folder is still there to review, and logs it in the task log under the agent's name
(`CELLIX_AGENT`) with no Cellix running. It belongs to the turn under way when it came. Review's
list has EVIDENCE after TESTS: a turn's own evidence beside that turn's changes, or everything
since the last commit, each row its note (else its file's name) with who attached it at the end,
and a press opens it, a picture as a picture. The cellix-agents skill tells agents to attach
what proves their work before they hand it back. The test runs the hooks already log stay in
TESTS.

### Review with an agent

Review's list ends, a row under its files, with its buttons: Commit with how many files it
takes, "Commit · 1 staged", where any are staged, filled, and Review with…, a quiet button, each
as wide as its words. They stand side by side where both fit, and one under the other in a list
too narrow for both, as Review's own 24 columns is (Commit filled the list's width and said
"Commit" alone, under the last file with no row of air). The palette has Agent: Review Changes
with… for where there's no list. Both drop a menu of the agents installed here, each with its
own mark, and after a rule, Set up more agents…, which opens Settings at Integrations: a list
shows what a press on it acts on, and four of its six rows were agents not installed, dimmed,
doing nothing (0.11.0's review of `next`, 175). From the button it stands 8 px under
it, hung as a menu under a line is (`Menu::hang`), where it stood 3 px under the button's foot. The one picked starts in the pane as the Reviewer role does,
called reviewer while that name is free, its first prompt the role's with its first line saying
which changes Review compares and the git command that shows them: since the last commit (`git
diff HEAD`), since a turn's checkpoint, or one turn's own (`git diff <before> <after>`). A
project's own Reviewer role is used in place of Cellix's; one whose first line doesn't name the
changes is told them before the rest.

The role tells it to change nothing and to leave each finding with `cellix suggest`, which makes
a comment suggested by that agent. Review shows each under its line in the cards, after the
person's own: "Suggested by Codex · Clarity" in the accent, as the Comments list says it, its
words cut with an ellipsis, and Keep and Dismiss at the row's end: quiet buttons at their height on the
terminal's line (`Grid::row_button`), which on a one-row note keep 9 px from its edges, and the same two
quiet buttons on the suggestion's card in the Comments list, where Keep had been filled and
Dismiss words, and under the line both had been words in the accent.
Kept, it's the person's comment, and goes to the agent as theirs do, one on code with the review
and one on a document as a thread (a kept one on a document was left as told, so it never went); dismissed,
it's resolved and gone. The Comments list's Keep and Dismiss do the same.

A pass before a commit or a push is one press (to-do #19, after Cursor's /review before a
push): Source Control's row of buttons has Review, quiet, after Commit, wherever there's
something Commit or Push would take and no merge or rebase is under way, and the palette has
Git: Review Before Commit or Push. It starts the reviewer as Review with… does, on what's staged
where anything is (`git diff --cached`), else every change since the last commit, else the
commits not pushed yet (`git diff @{upstream}...HEAD`), and says which on the bar. The agent is
the one last picked in Review with…, kept machine-wide as `review_agent`, else the first
installed; with none installed it drops Review with…'s menu, whose last row sets one up. What
it finds lands as suggestions, in Review under their lines and in Comments.

### Workspaces, in place of tmux

Cellix keeps the open tabs, cursors and unsaved edits of each folder in `state.json` beside its
sessions, written on the tick when they change and on exit, and opens them again on start, so a
dropped connection or a restart loses no typing; edits made before the file changed on disk come
back marked as a conflict. Answering Don't Save on Quit keeps the tabs but not the edits it
asked about: an edit made after the answer, in any file, before the workspace has gone, is kept.
As Cellix ends, each workspace keeps what it must before the terminal is written to or its
modes changed: a terminal that's gone or not read, or another job in front, whose mode change
stops Cellix, can't come between the edits and the disk. A stop's watch, which ends a Cellix
whose loop doesn't, waits up to 3 s for a save under way, and as long again for that keeping,
before it touches the terminal or ends it. Which of the two ends Cellix is claimed once: the loop claims it as soon
as it has seen the stop, and the watch only once no save is under way, so the loop never begins
to keep what the watch then cuts short;
until 0.40 it ended Cellix 2 s after the stop, during a save if one was under way. A window
that holds its workspace itself (`--wait`, no server) kept nothing then; a server's workspace
keeps its own.

Save never writes over a change it hasn't asked about (#138). A buffer keeps the file on disk as
it last read, wrote or was told of it (`OnDisk`): its modified time, length, inode and change
time, and a hash of its bytes. Save writes the new text beside the file and, as the last step
before the rename, looks again: the same stat, or another stat with the same bytes, is the same
file; anything else, a deletion too, refuses (`ChangedOnDisk`), and the window asks as the disk
look asks: Cancel, Reload Theirs or Overwrite, and for a deleted file Save Again. Overwrite
answers for the file as the question found it, so one changed since is asked about again. Save
on close or quit stops the close or quit and asks; auto save marks the file changed and stops
saving it, with no question under the typing; a state window's Save is Save. The gap is not
zero: a write between that last look and the rename is still lost, as no rename can be made
conditional on what it replaces; it is as short as a look and a rename. That file as last known
isn't the base kept unsaved edits name (#107): a change seen and let be moves the one, never the
other, and both come from one read with its stat, by the same hash. Writes that go to the
file and not through a buffer check against what was shown: Review's Discard and a line's undo
write only over the file the review showed, Undo Discard only over the file as the discard left
it, and an ACP agent's edit only where the very text it was given still stands, in the tab with unsaved
words, else on disk, and was given to it whole, never over a file made since it was told of none, and never while those words
and a changed file, or two tabs of the file, wait for the person to settle them; a paper's package line reads and writes the file at once.

One Cellix holds several folders, each a whole app with its own socket, IDE port and sessions.
A bar on the bottom row, shown even with one folder so opening another is always in reach, is
the terminal's own colour like the status bar, so the window padding shows no seam. It has a tile
per folder that says what its agent is doing, a labelled New Workspace button to open
a folder, Resume for everything that stopped, and the machine's name. Each folder's sessions folder
names its project, so a new Cellix opens every folder on the machine with something running in
it, or marked open (below), that no other Cellix has open, and Cellix started at home with nothing
named offers them first. A folder where something only stopped (the machine restarted under it) is
offered to resume, in the folder picker and `cellix ls`, but not opened by itself: until 0.15.1 it
was, so a workspace closed from its tile came back at every start. A session stopped on purpose,
as Quit or closing a tile stops it, leaves nothing: its host lets go once the program ends, with
nobody left to tell, and ends one that ignores the hang-up three seconds later. It used to wait
for a viewer to hear that the program had exited, and the next Cellix took it for one running. That first screen can be left as any other: Quit beside Open, the button at the end of its foot, or the key
that quits, and every folder stays as it is for next time, with nothing asked. Every folder is marked `open` there too from when it's opened as a workspace, so it comes
back with nothing running in it, as an editor brings back its windows, however the Cellix that
had it ended; closing its tile lets it go. Until 0.10.1 the mark was made as Cellix quit or
hung up, and a Cellix that never got that far (killed, or cut off with its connection before
it had finished leaving) left the next one only what had something running: the first screen
offered one workspace of several. Closing a tile asks as Quit does; Quit asks each folder in turn. The bar is drawn on the
same grid as everything else, so it works on the cell tier too.

A worktree gives an agent a checkout of its own, so two can work at once without writing over
each other. Cellix listed them (the Agents list's WORKTREES) and from 0.11.0 makes them: New
Worktree… on the + and in the palette (`Git: New Worktree…`) asks for a branch's name, says
where the folder goes as it's typed, and offers the installed agents and Nothing to start in it,
the first agent picked. Create runs `git worktree add` from the HEAD in view: a new branch, or the
branch where one by that name is already there, checked out. The folder opens as a workspace of its
own, beside this one in the bar, with the agent picked started in its side pane. What git
refuses, a name that can't be a branch's or a folder that's there, is said under the box, which
stays.

Where it goes, decided 17 November 2026: `<project>.worktrees/<branch>`, a folder beside the
project's own checkout, `queue.worktrees/fix-pop-order` beside `queue`, a `/` in the branch's name
a `-` in the folder's. herdr keeps them under `~/.herdr/worktrees/<repo>/<branch>`, out of sight.
Cellix puts them where the person keeps the project: a worktree is work to review and open
again by its path, which is plainer beside the project than in a tool's folder in the home
folder (Cellix has none there; its own files are a cache it may clear). Beside it rather than
inside, so the project's explorer, search and `git status` never see a second copy of the tree.
And one folder holds them all, which is one thing to look at or remove. From a worktree, a new
one goes beside the project's own checkout, not beside that worktree.

A worktree's row in the Agents list has Remove Worktree… on a right click (and Review Changes, as
a left click does), greyed for the project's own checkout and for the folder open here. It asks
first; a checkout with changes not committed is refused unless asked a second time, and then
removed with `--force`. The branch is never deleted, whatever is answered: its commits are still
there to merge or to check out again.

#### An agent in a worktree of its own, merged back through Review (to-do #22, 14 December 2026)

New Worktree… opens a second workspace; running two agents at once wanted less (Conductor goes
from an isolated branch to a reviewed merge in one place). Under START in the Agents tab, a box,
**Each in its own worktree**, with "A branch of its own, merged back after review" under it, off
until ticked and then kept for the project in `.cellix/worktrees.json` (which git ignores), as are
the agents started that way. Ticked, an agent started from START or the + (never the terminal)
gets a branch `agent/<its name>` (`agent/codex`, then `agent/codex-2`, whichever neither git nor
the disk has) checked out from HEAD in `<project>.worktrees/agent-codex`, where New Worktree…
puts them, and runs there in this window's pane. Its tab says the branch after its name, "Codex ·
agent/codex", and so does its row in the list. The project's own checkout isn't touched.

Its hooks run in the worktree, where no Cellix serves, so they log its turns and checkpoints
there, where its files are, and what they tell Cellix (working, asking, done) goes to the window
that started it: that window starts it with `CELLIX_WORKSPACE` set to its own folder, which the
hooks try after the folders they're in (`hook::WORKSPACE_VAR`). Its asks count with the others'.

Review, against the last commit, lists each such agent's work after the project's own changes:
a group a column in, "Codex · agent/codex", with the files its branch changed since it left the
project's (`git merge-base HEAD <branch>`, committed or not, new files too); the project's own
changes are then a group of their own, "In the project". A press on one of its files opens its
whole branch, "Codex's work on agent/codex", under IN ITS WORKTREE. Merge waits for a reading:
"2 to read before merging" until every file of it has been on screen, then **Merge into main**
(the branch the project is on), filled, beside a quiet **Discard…**. Merge takes only what was
read: the worktree's tree is named when the review opens (`git write-tree` of a snapshot), and if
the agent has changed anything since, the review reads it again and says so. Merging commits what
the agent left uncommitted on its branch, asks git whether the two branches merge cleanly without
touching the checkout (`git merge-tree --write-tree`), and only then runs `git merge --no-ff`.
Where they conflict, a dialog names the files ("Both changed cart.rs") with Cancel and **Merge
and Resolve**, which merges leaving the conflicts marked in the project's files, Source Control
open on them; the worktree and branch stay, so nothing is lost. Git's refusal to overwrite the
person's own uncommitted changes is said as "Your own changes to cart.rs would be overwritten:
commit them or put them aside first". After a merge the worktree stays: the agent can go on,
and its next work is read from the merge. **Discard…** asks ("Its folder and its branch
agent/codex go, with all the work in them. The project stays as it is."), stops the agent if it
still runs there, and removes the worktree (`--force`) and its branch (`-D`). In a window too
narrow for Review's list, the palette has Agent: Merge Agent's Work and Agent: Discard Agent's
Worktree…, and a press on the agent's row under WORKTREES opens its branch to read.

#### When two agents meet on a port or a file (to-do #23, 14 December 2026)

A worktree keeps two agents' files apart, not their ports, caches or databases: two dev servers
on one port, or two test runs on one SQLite file, fail in ways that read as bugs in the code.
While two or more tabs of the pane run, Cellix looks every three seconds, off the main thread
(`clash.rs`): each tab's process tree from `ps`, what each process listens on and has open to
write (`lsof -F` on macOS, `/proc/<pid>/fd`, `fdinfo` and `/proc/net/tcp` on Linux), and the
ports each command line names for itself (`--port 3000`, `--port=3000`, `-p 3000` with a
number, `PORT=3000`, `localhost:3000`, `http.server 8000`). Three things are said:

- two tabs' processes both listen on one port ("Codex and Claude Code both listen on port 3000");
- one's command names a port the other's process holds ("Codex and Claude Code both want
  port 3000", both named first, where a full bar cuts the rest), before its server fails or
  talks to the other's;
- two tabs' processes have one file open to write, and not the agent program itself, whose logs
  two of one agent share by design ("Claude Code and Codex both write dev.sqlite").

Some files are written together by design (`clash::Around::said`, #287). Whether a file is
the project's comes first: its repository's checkout or a worktree, whole, though the workspace
is a folder in it. There a file is said, unless git ignores it and its name ends as what a
running program leaves does: a log, turned over too, a `.pid`, a database's journal, cargo's
`.package-cache` and `.cargo-lock`, or a `.lock` that isn't a package manager's list of versions,
as `Cargo.lock` is; or unless git ignores it and it's a database (`*.db`, `*.sqlite`,
`*.sqlite3`) every writer of which is one tool, as there's nothing for the person to do about it.
Outside the project those names are let pass, though not a database's, and so is a tool's own
state, where every writer is that one tool and the file is where tools keep it: the agents' own folders, `~/.cargo`, `~/.npm`,
`~/.cache`, macOS's Caches, Application Support and Logs, XDG's, or `~/.<the tool's name>`;
never `~/.config` or `~/.ssh`. One tool is one program file, by its path; an agent's own is itself
in any version and any of the layouts its installers use, each named in full (`clash::AGENTS`), as
an update leaves two running at once. One unlike pair among the writers keeps it. Where git can't say
which folders are the project's, the file is said.

A file is said only on both agents' rows, in the quiet colour, as there's nothing for the person
to do about it (24 December 2026, #287: three of them had read "An agent needs you (3)"). A port
is news, said once: on the bar, in the inbox as its own kind (`Kind::Clash`, NOTE in the news
colour, never counted with what needs the person, a notification when Cellix isn't in
front, Go to Tab bringing the newcomer's tab forward), with the commands, cut to the program and
its first words, and what goes wrong under it ("Codex's npm run dev will fail to start or reach
Claude Code's node: give it another port"), and on each agent's row in the Agents list, under its
name, in one shape, naming the other ("Wants port 3000, which Claude Code holds", "Holds port
3000, which Codex wants"; an ask outranks it there). A row in several says the first, a port
before a file, "and 1 more". It leaves the inbox once the look no longer finds it. Elsewhere than macOS and Linux nothing is looked at.

The Agents and Comments toolbar icons use the alert colour themselves when attention is due.
A separate dot above the icon crowded the header rule and covered the robot's antenna. The tab
mark, the status bar's words and the count remain visible cues.

**One count of what needs the person** (to-do 65). Each workspace's inbox is the one list every
count reads: the status bar's "An agent needs you (n)", the Agents icon's alert, the workspace's
tile, the bell and the Notifications tab. The bell said 2 beside a bar that said 1 and a tab that
said 3, each having worked out its own. An agent's ask is in the inbox for as long as its news
says it asks and it has a tab here: `App::square_asks`, on every poll, notes one for each agent or
tab asking that the inbox lacks and drops those whose agent went on, ended or closed, and what was
heard since is counted as it will be noted (`App::needing_you`). The bell and the Notifications
tab show `inbox::count`: how many things need the person while any does, in the attention colour,
else how much news there is. Compass's NEEDS YOU in the sidebar says the bar's number, every
tracked project's, and what waits in other projects is one row, "Other projects · 1 needs you",
which opens All projects; an agent's note whose event wasn't read counts nowhere, since it has
nothing to show (`Project::needs_shown`).

What needs the person is one set: what the agents ask and what Compass has in every tracked
project (an open decision, a note to confirm, a catch-up's notes to review). The bell and the
Notifications tab count and list both, Compass's from `Compass::listed`, read once from the
workspace in front, since each window's Compass reads every project; Compass's rows aren't put
in any workspace's own list, so nothing tells them twice or lets them go but answering them.
The bar's two items each count a part and say whose it is: "An agent needs you (1)" and
"Compass · 3 need you", the bell their sum. The workspace's tile and the Agents icon's alert stay
the agents' and tabs' there, as they say what a workspace is doing rather than count. Beside the
bar's "3 need you" the bell had said nothing while Notifications claimed "what needs you first"
(the release review of 0.36.0); having the bar count only the agents' would have taken "needs
you" out of Compass, whose open decisions are the person's to settle as much as an agent's
question. A heading's count is what sits under it, up to the next heading: the sidebar's NEEDS
YOU holds this project's rows and cards, then the other projects' row, and the offer to catch up
went under This project, where a card just below the section had read as one of what it
counted. The Brief, where the sidebar isn't beside it to say so, says how many are this
project's of that count: "1 thing here needs you, of 3 across tracked projects"
(`compass::needs_said`).

What an agent asks is said. Claude Code's notification says only "Claude needs your permission to
use Bash"; where that's all a notification says, the hook reads the call the transcript ends on
that no result follows and says it, "Claude Code asks to run cargo publish" (`hook::pending_call`).
A burst of the terminal's notifications leads with the newest ask and counts the rest
("… · 2 more in infra and paper"). Cellix Desktop's notification says a workspace on the Mac's ask
the same way; a remote one's words stay off it, as before, since a peer's text shouldn't reach the
lock screen.

What waits for the person, in any workspace, is kept as it happens: an agent asking leave to
run something, a plan to review, a finished turn, an agent's answer to a comment, a failed test
run. Each workspace keeps its own list and drops what's dealt with (answered, approved, resolved,
a passing run, or opened when it only wanted seeing; an answer to a comment also once its
own last words, or its picture where it's nothing else (not its name before it's been looked for, which
is done as the answer comes and never by a draw; nor its author's name alone),
have been in view in Comments,
uncovered, in a frame the window in front has shown, or it's answered; another answer on the
same comment never reads it, and deleting it settles it; opening its thread brings it into view
and reads nothing by itself. Inside Claude Code's side pane only an answer or a dismissal reads
one: Cellix is drawn there while the pane is put away too, and isn't told whether it's in view). Notifications, a tab of the layer above
the workspaces (below), behind a bell at the right end of the status bar as in VS Code, lists
them all, and a press goes to the workspace and opens the thing. Only an agent asking and a plan
stand under NEEDS YOU, with what Compass has; the rest is news, listed
under FINISHED, and Clear finished lets both go. A test run is a part of a command (between
`;`, `&&`, `||`, `|` and new lines) that starts with a test program, past its `VAR=value`
settings and an `env`, `time` or `exec` (`hook::test_part`): until then any command holding one
of their words anywhere counted, and an agent's paper build ending in a `grep` that found nothing
was a failed test run. A run is said by its program, "cargo test failed", with its own part of
the command, at most 60 letters, as the detail; the bar says the same. While the terminal says Cellix isn't in front (focus events), new ones become the
terminal's own notification, so they reach the person over SSH with nothing installed: OSC 777
where the terminal is known to read it (Ghostty, WezTerm, foot), OSC 99 for Kitty, OSC 9
elsewhere, wrapped for tmux's passthrough inside tmux. One goes at most every 10 seconds, a
burst becoming one, and Settings turns them off. A terminal that sends no focus events never
gets one; nor does tmux without `focus-events` and `allow-passthrough`.

On Linux over SSH, where logind ends a user's programs at logout and lingering is off, a card
says so the first time a session starts and offers `loginctl enable-linger`.
Claude Code is told the IDE port when it starts, so Cellix keeps its port and token per folder, and
the next Cellix takes the same ones for an agent that outlived the last.

Find follows the keyboard. In a terminal's tab it looks through all the terminal holds, the
scrollback too, with the file's own Find bar standing on the terminal's first row: what it finds is
marked, Enter and Shift+Enter step through it from the newest, the view scrolls to the one it's on,
and what the terminal prints meanwhile is looked through as it comes. There's nothing to replace
there, so that row can't be opened. An agent that keeps a screen of its own, as Claude Code does,
leaves the terminal no scrollback: Find in its tab opens its transcript, which holds the whole chat,
and looks there. As in VS Code, this takes Ctrl+F from the program in the terminal. A chat can run
to hundreds of megabytes, so a page is made from its last 16 MB and says what it leaves out; over
2 MB it opens as text, where laying it out whole took seconds, and over 8 MB it isn't followed as
the agent works but is a snapshot. Find looks through what the page holds, which stays quick at
any size; before, a big chat's page was read and laid out whole, and the window froze for seconds.

Find follows where the last press landed. On a file it's the file's. In a terminal's tab it
looks through the terminal's scrollback, and in the tab of an agent that keeps its own screen
through the agent's transcript. After a press on the side pane with a list in front of it,
Comments, Problems, Agents or a build's log, it looks through everything that list
holds, not only what's in view: the list is drawn once more from its top into a grid tall
enough for all of it (600 rows) and its rows are what's searched, so every list is covered by
the one way and a new one needs nothing. The matches in view are marked as they're drawn, in
cells or behind the painted letters, and which of the list's matches they are is told from
their order, since each list scrolls in its own rows. Review and the Task page are looked
through the same way when one of them is what's showing (`find::Looked`): Review's changes,
and the Task page's timeline and the step beside it, which are two parts that each scroll on
their own. Where a part scrolls a row at a time the match's own row says how far to scroll;
only a part that scrolls by items is tried a position at a time. Ctrl+F in Review opened the
project's Search before; that's still Ctrl+Shift+F.

The side pane's terminal also reads the Kitty graphics protocol, so a program in it can draw
pictures. That is how `terminal-browser` shows a real browser inside Cellix, and how a plot from a
training run shows in a shell. Frames become bitmaps on the `Grid`'s paint list like any other
image, so a terminal without pictures falls back to the system browser.

The browser button starts a fresh terminal. It drops a parent pane’s Pixel address
and requests a separate page through the environment. A tab is the browser only by how it was
started, never by its name: a task the person called "Browser" is a task, listed by that name
among what Stop and Quit end, opened beside the browser, and run again in its own tab. The browser tab stays
open if the launcher is missing, fails to start or reports an error.
An immediate exit before interaction also stays visible,
even if the launcher drew a splash and reported success. The card shows the
reason, falling back to the exit status if there is no output. Retry and the
globe reopen the original target. Install tries it again when the installer
succeeds, unless the person closed the tab.

Open in Desktop sends a web address or a blank page to a native window attached
to the same workspace, including over SSH. On a local Mac without one it opens
the folder and page in a new Desktop window. That window leaves the main
window's saved tabs and Keep Running state alone. A path to a local preview
file stays on the machine that created it.

The terminal-browser installer can be cancelled from its card or from Settings
and stops after three minutes.
The card keeps the reason if it fails.

terminal-browser opens its own panes by asking the terminal it runs in, and a terminal can
answer it on a socket named in `TERMINAL_BROWSER_TERMINAL_SOCKET` (one line of JSON each way:
hello, getCurrentPane, split, listPanes, focusPane). Each window answers one for its folder, set
for every program in the side pane, so `terminal-browser open --split` from an agent there opens
the page in the browser tab, as `cellix open <url>` does, rather than in a pane of the terminal
outside Cellix. Every pane is in one tab, the side pane. It runs only terminal-browser opening a
page, and offers nothing that types into a pane.

### One workspace, several windows (0.38, to-do #78)

An `App` owns the workspace. Its windows share files, tabs, carets, scroll positions, comments,
Review and the tabs of the side pane. Each window has its own `View` in `app/view.rs`. It keeps
the window's size, text measurements, theme, pointer, gestures, overlays, sidebar arrangement,
keyboard focus and clipboard requests. A newly shown workspace puts the keys in its front
agent when the pane is open, unless the window opened a named file. Each window then
keeps the keys where the person put them. Two windows can show the same file at the same
line and lay it out at different widths.

The terminal window owns the workspace bar and the layer across all workspaces. It
holds each workspace as a `Space`. A local space calls its `App` directly. A remote
space draws the grid it receives, uses the server's view data to position the bar and
reads the workspace summary for cards and notifications. Both paths use the same
layout for the cards.

A wheel burst already read by a terminal can travel together. From wire 1.4
a mouse message can count up to 64 identical steps. A change of direction,
position or modifiers starts another message. Any other input and the next
poll flush the count. Desktop uses the same count for each axis of a wheel
gesture. Older servers still receive one message per step. The server applies
each step in order before drawing, so the first frame shows the whole burst.

On a remote link, a client can opt in to sharing compression history across
grid frames from wire 1.5. Each connection has its own zlib stream. The server
flushes it at every frame so a keystroke can appear before the next one.
The reader checks the expanded length, limited to 1 MiB. Larger frames,
other messages and traffic to older clients keep their independent encoding.
A reconnect starts a fresh stream.

With `CELLIX_SERVER=inproc` each terminal workspace runs a server in the window's
process. The two sides exchange encoded messages through a pipe and share the wake
for each half-second tick. When the workspace bar takes or gives a row, the window
waits for a frame at the new size before showing the new layout. When a layer covers
the workspace, the server draws just the status bar on a clear background. The server goes
with the window: told to keep its sessions, it may refuse, for a program of its own or a write
that failed, and still goes, so the window then has it write what it holds and says a failure.

The App tests run on the state route too (#115 step 5). With
`CELLIX_APP_ROUTE=state`, which `harness/x test-state` and CI's `app-state` job set,
a test's App is the server's: its draws are what a state client's window draws
from the server's batches, over an in-memory connection that encodes every message,
and its keys, pastes and presses reach the App only as that window's actions. The
same assertions then read what a state window shows. The window draws into the App's
rows of the grid it's given and leaves the rest, as the workspaces draw their bar under the
App. Its window attaches as one of this version (`Link::for_minor`, as
at a client's hello). A test's `app.run` is done by the window, as a person's command is, and
fails where the window has no way to do it; a test reads the window's selection and copies.
Nothing else crosses, since a real state client has no such crossing. An App held by a `Core` still
draws frames. Until step 6 the tests that fail there are the state route's to-do
list (`target/test-state/gaps.md`), and the CI job may fail without failing the run.

On Unix a terminal joins the folder's server or starts one by default. Windows,
`--wait` and `CELLIX_NO_BROKER=1` keep a local workspace. `CELLIX_SERVER=local`
selects the previous terminal path for this release. If a server can't be
reached, the window opens locally and says why.

One server answers terminal-browser for both windows. An agent opening a file
changes the shared tab in both. The first window back after a disconnect sees
what stayed running, what edits or comments are waiting and which lost hosts
left conversations to resume. Live terminals keep their connections.

The window reports a compatible version difference once in the status bar.
An incompatible major shows the workspace and window versions and waits for
Restart Workspace. The status text offers the same action. Only a restart asks the server
to write its state and step down with hosted sessions running. Files requested at
launch open when the replacement accepts the window.

If the connection drops unexpectedly, the window tries once to reconnect, then
offers Restart on another failure. Show Log on Unix reads up to five recent lines
from this workspace’s server.log on demand. A panic on the server’s main thread
records the version and source location without the panic text. The window keeps
the last view still, replaces its
status with the connection state and discards typing until a whole frame arrives.
A separate thread handles the connection attempt so other workspaces stay usable.

`App::with_view` puts the chosen view in `App::view` for the duration of a call. That lets one
window and several windows use the same code for input and drawing.

- `App::asking` holds a question that affects the workspace, such as whether to save changes
  or stop a running job. Every window shows it and the first answer closes it everywhere.
  The window that raised the question closes its overlay. Other windows keep theirs underneath
  the question and resume taking input when it closes.
- A terminal has one size. The window that last typed, pasted or pressed a mouse button
  determines the size of the programs in the side pane. Other windows clip the output or
  fill the extra space with the sheet colour.
- A client gets a steady frame with the caret visible and spinners at their first step.
  Its own clock animates them so an idle workspace can stay silent.
- Pages, comment lists and minimaps keep their two most recent layouts. Two windows with
  different widths can take turns drawing without laying out the same content again. Changes
  to page measurements or appearance still invalidate the affected layouts.

The workspace and its clients exchange versioned messages through `cellix-wire`. A checked-in
sample records the bytes of a session for each protocol version. A client keeps its current
grid and sequence number until it can apply a complete frame. A scroll can discard paint,
so the client checks retained ranges against the paint left after the scroll. The server
learns the link type from the greeting and can then compress large messages on remote links.
The terminal reads kitty file transfer replies only while its view has a transfer in progress.

Desktop asks for control regions in its greeting. A region identifies a control,
its bounds, its state and the range of paint that draws it. The server sends the
list when it changes, including an empty list when the last control goes away.
The ranges follow insertions, scrolling and covering paint. A client can draw
the original ink for an unfamiliar control. Terminal clients receive no list,
and the cells and tile keys are independent of regions.

The server sends a transfer's state before its first packet. Pointer changes, clipboard
copies and transfer packets can reach the terminal on their own, even when the grid
stays still. A clipboard read needs a recent press in the active view. Only a picture
can answer it, and the server matches that answer to a single request in that view.

The broker counts the server's attached views alongside legacy windows. The server's
own connection stays out of that count. This lets a terminal reopen the workspaces
left running when the last window went away. A request to open a file needs a window.

`server::Core` polls the workspace once and draws each attached view separately. Each client
has its own acknowledgement count and picture cache. A client acknowledges a frame once it has
presented it, not when it takes it in, and after the input that came before it: the terminal
client after writing a screen where no layer covers the workspace, once any keys already waiting
have gone; Desktop as the update after the paint starts, once the paint's own update has sent
its input. So a question or a dialog's buttons count as shown only when they are on the screen,
and a key decided under the picture before never counts against the new one. Desktop polls
every tab each update, so a view not painted since its last poll is behind, or its window
minimised: it takes no keys, acknowledges frames as they come, and is current the moment it's
shown. Where a dialog is up, the update it comes back in drops its input, sent before anyone
saw the dialog; with none, a letter typed at that moment goes to the editor. A frame taken
in at a size the window no longer has, in front or behind, is acknowledged after the resize,
which leaves it nothing to answer, so its credit comes back. At three outstanding frames the server
waits for that client to acknowledge one, then draws the latest state. Keys, clicks and
wheel input can echo inside the usual 16 ms interval. A program visible in any window wakes
the server when it prints. Output hidden from every window waits for the half-second tick
to draw. The broker drains its own copy independently. Changes to the window's layout and
transfer state go ahead of the frame.
Ordinary summaries go at most twice a second. Entering or leaving Needs You
updates the workspace tile before the corresponding frame, so the Agents
list and the tile agree. Elapsed time alone sends no update.

For a named workspace the terminal can connect to the folder while it learns its cell size.
The route greeting lets the server start loading files. The client sends Hello once it knows
the display and presents only a received frame that fits. Forwarded input waits for its
answer to draw. The window still draws its own controls immediately.

Quit in one of several windows lets that window go and keeps the sessions and unsaved edits
for the others. The last window still asks about saving and stopping work. A lost connection
leaves the workspace available for the next window.

On Unix the headless loop waits on a pipe. Input, agent requests, language server replies
and termination signals wake it. SIGTERM and SIGINT let the loop write the workspace state,
end what runs in the server itself, keep hosted sessions alive and tell each client why it is
leaving. The loop ignores a hang-up.
After ten minutes with no client the workspace releases its language servers. The next
connection starts them again for open files.

### Above the workspaces

What covers many workspaces belongs to none of them, so it isn't opened inside one. The inbox
was a tab of the side pane and All projects a tab in whichever workspace was in front, and the
person found that confusing: a list of every workspace's news stood in one workspace's pane,
and moved with it. Both now live in a layer over the window's whole work area, above every
workspace, with the bar at the foot still under it (approved in Claude Design, boards 8 to 10,
2 December). It's `above.rs`, kept by the workspaces (`Workspaces::layer`), not by an `App`.

- **Its top**: a tab row, Workspaces (with how many), All projects (with what needs the person,
  in the attention colour) and Notifications (with how many wait: the attention colour while
  anything needs the person, else the news colour, the accent), and at the right "Back to
  <workspace> Esc", which Escape is too. No left pane: each tab is its list. The tabs switch by
  a press, Tab and the arrows across; the arrows down and the page keys scroll.
- **The bar under it**: the workspace it was opened from is outlined and the others dimmed. The
  bar's right end opens it: a workspaces button (`Icon::Workspaces`, four squares, the bell's
  size) on Workspaces, Compass's item on All projects, the bell on Notifications; pressing the
  item of the tab in front puts it away. That item stands lit on `Theme::status_lit`: the tint,
  deepened toward the accent to 1.35 to 1 on the bar (`STATUS_LIT`), since the light theme's
  tint was 1.14, no more than the hover's. Where there are pixels, the bar's items at its
  right end are placed from the power mark leftward (`App::end_items`), whose ink ends where the
  bar's words end at its end, a column in, as the first item's starts a column in at its left
  (in the middle of its cell it ended 42 px in, the ui-expert's review of 0.39): Settings, the bell,
  Compass's item and the Workspaces button, each chip fitted to its ink with 8 px either side
  (`LINE_AIR`) and all one height, the height Compass's count needs for the tail of "you"
  (`item_chip`), and one gap between each one's ink and the next's, `STATUS_ITEM_GAP`, 40 px;
  the line before the power mark stands that gap from the ink either side, and the words
  before the items (the machine's name, or the file's details) end that gap before the first.
  By their cells they stood 38 to 58 px apart, with chips of 39 and 42 px and 8 to 14 px of
  air. A press finds each by the cells its chip covers, the power mark's too (`App::on_quit`).
  While a server's workspace says it stopped, or anything else in place of its bar, its items
  aren't drawn and take no room. On the cell tier they keep their cells. The button counts in the room the status bar keeps
  where it shares the workspaces' row (`status_full_room`), as Compass's item does. A press on
  anything else at the foot puts the layer away first, since what it does is in a workspace; so
  does any command's key but the layer's own, which then runs. The palette has View: Show
  Workspaces, View: Show All Projects and View: Show Notifications.
- **Under it** the workspace in front draws only its status bar (`App::draw_foot`): nothing of
  it shows through, no caret or terminal cursor, and it doesn't lay out what it can't show.
- **Workspaces**: a card for each workspace Cellix keeps on the machine, those open in this
  window first and then the folders `hold::projects_with_activity` finds that aren't (stopped
  with the machine, open in another Cellix, or open when the last one ended), read again every
  5 s while the layer is up. A card has its state's dot and name, "you are here" on the one the
  layer came from, Compass's status chip or a dashed "Not in Compass", its folder from home and
  branch, its agents (as the Agents list has them: the person's own, not their helpers, three
  and a count) each with its dot and what it's doing, what it last did, and its buttons. Open
  goes there; Resume, where sessions stopped with the machine, goes there and resumes them; a
  folder not open here opens. Stop closes an open one as its tile's × does, asking first about
  what's unsaved or running (the question puts the layer away so it can be answered); Close on
  one not open here forgets it was open, as a tile's × does. A card of its own at the end opens
  the New Workspace picker. Three cards to a row from 120 columns, two from 70, else one.
- **All projects**: Compass's (below), moved here whole.
- **Machine** (#381): how busy this machine is and whose work it is, from readings taken while
  the page is up. A headline says whether memory is short and which job holds the most; a
  picture gives the machine's memory, or its cores, an area each to every workspace (past six,
  the small ones are one "N more"), to each Linux box here, to what's in no workspace, to
  everything else, and to what's free, the workspace with the largest job showing what it's made of,
  each piece by name and two or more too small for one together as "N more"; then the totals, and a list
  of workspaces, their agents and jobs, and of all the rest, so that nothing that runs is left out
  (#390). Of what's held, no piece is drawn wider than one that holds more: each is as wide as its share,
  and words stand where they fit: its name and size, else its name, else its size, which keeps its
  "at least" or "about". What's free or idle keeps its true share, so where the sizes add up
  to more than there is, a held piece can be narrower than it. Inside a workspace the job the headline is about stays out of "N more" while
  its name fits, and is widened for it only where no part there holds more. An area too small for its
  name says it under the pointer, and a press picks its row. While the pointer is on the list or a row is picked, its rows stand: an ended one stays,
  greyed, nothing opens by itself and what's new waits, and a press acts only on what the window
  showed at that place. What the system doesn't say is
  "not known", a part is "at least", the CPU of everything else is "about", and none of them is 0. The
  free area keeps its true share while the rest share what's left, and where they come to more than
  what's in use, as compressed and swapped memory can, a line says these sizes add up to more than what's in use, and what can make them: the two are read apart, so no reason is stated as found. A narrow page says the first half alone. A charge more
  than twice what's in memory at the moment says that too, on its row and in the headline. Colour
  says only what's short. A session's row, and the headline where memory is short, has Go to Tab, which goes
  to its workspace and brings its tab forward, by the message the Agents list sends. A job Cellix may stop has Stop…,
  which asks first, naming the job, who started it and what it holds: While memory is short
  the status bar says so before its icons, whatever is on the screen; a press opens the page.
  The bar is the workspace's server's to draw, from the totals of the machine it runs on, which
  over SSH it names. The whole machine is read only while the page is up. Desktop's
  sidebar says so at its foot, from what its workspaces' servers say. Its Machine page, in the
  sidebar, is of the machine Desktop runs on: the CLI's `--desktop-sessions machine` reads it while the page is
  up, a line of JSON each two seconds, and ends as its input closes. A press on the sign opens
  that page. For a workspace on another machine the sign names both and the press goes to the
  workspace. That machine has no page yet.
  Keep Running has the
  keyboard, and Stop takes no key or press before the window has shown that question, with Stop
  where it is, as long as other dangerous questions stand; another tab takes it down; where the
  window has no room for all of its words there is no Stop; and a job that has ended, changed its
  workspace or session, or can no longer be stopped, is left alone and the status bar says which. A job with no
  Stop says why on its row while picked or pointed at; where that doesn't fit, as on a narrow page,
  it's a line of its own under the row, there all the time, so it covers no row and moves none. While rows are held, a new reason too long for the room that's
  held waits for the next laying out, also on a picked job that had none. Up and Down pick a row,
  Enter opens or shuts a workspace,
  goes to a session's tab or asks about a job, m and c draw by memory or cores, and Escape lets
  the row go before it goes back. Terminal only so far.
- **Notifications**: what needs the person (permission, a question, a plan, and what Compass
  has in a tracked project, grouped under the project's name, "Open in Compass" and no ×) under
  NEEDS YOU, finished turns under FINISHED, each grouped under its workspace's name in the order
  its newest came. Chips show All, Needs you or Finished with their counts, and "Every workspace
  ▾" opens a list to show one workspace's. Clear finished lets every finished turn go,
  everywhere. A row's mark is on its colour's wash; under the pointer it shows its action (Go to
  Tab, Open Plan, Show Session, Open Thread, See Failures) and an × to let it go. An agent's own
  question is answered in its own dialog, so its row goes to the very tab that asked, found by the
  session its news came from (two Claude Code tabs went to the first of that name). The inbox keeps
  the tab each row came from as it's noted; a name proves none, so where that tab has closed or was
  never known the row lists the agents, and never brings another agent's tab forward (#365). Cellix's own
  question, one agent's leave to start another, goes to its card the same way. In 0.39.2 no row
  answered a request (`above::LISTS_ANSWER`): a list couldn't prove on the wire which request
  the person saw. From 0.40 (#172, wire 1.43) the terminal's layer answers an ACP agent's ask and
  a consent card this workspace owns with Allow and Deny beside Go to Tab, each only where the
  request offers it once; Desktop's page, an older window and a remote team's card (whose broker
  could hear two windows each pass their own check) stay Go to Tab. A row's one id is its
  occurrence, which the owner renews at every change to what an answer would allow (an ACP tool
  call's title, kind, raw input, locations or diff, counted as each update comes, even one put
  back), and never for a status, a progress line or time. The window sends back the occurrence,
  `shown` (a length-prefixed hash of the words and offers it drew, made from the same source at
  both ends), how long that button stood in a presented frame, in front and quiet, and whether
  the row as painted showed every word; the owner checks and answers in one call, and tells that
  window alone what came of it (`ListAnswered`), which the layer it was pressed in says in
  Notifications' title, the layer's fixed part there, which never scrolls, in place of what it
  says, in the warning colour, while it's up: never on the bar of the
  workspace that answered, which another may be in front of. A link lost with an answer unheard
  of says at once that it couldn't be confirmed, whether or not a link comes back, and drops every
  row's offer with it: no button stands again until a summary on a new link offers it. A row's words are the request word for word or
  there are none: its card's heading ("Claude Code asks to run a command", `asked_heading`,
  shared with #185's card) and under it, in the code font, an ACP agent's command as it gave it,
  where that's all it asks (`listed_command`: an `execute` whose raw input is the command and at
  most its description; no paths, no diff); any
  other request, a title alone, other arguments, a diff, or a start's card with its task and
  place, has none, and takes Deny and Go to Tab from a list, never Allow (codex-106's review of
  6aaa16f3, 3; claude-1). Allow needs every word shown, nothing cut, folded or drawn as other
  than itself, a hidden character drawn as its escape (`cellix_components::whole`), no line
  break in the words, both of the row's lines in view, and nothing over it: while Notifications'
  list of workspaces is open no row answers, and a press anywhere but on it only shuts it.
  The server takes a row's answer, and sends a request's words, only to a terminal window of
  wire 1.43 or later that says it answers from its list. Occurrences belong to their owner and
  connection: a reconnect drops every button shown. A limit: the owner can't check the time or the paint
  itself, so a program running as the person that connects as a window with the cap could
  answer as one; `cellix agent`, hooks and the CLI never send it. A press
  on a row or a card goes by the frame the window showed (`crate::rows_shown`): the line under the
  pointer must show the same row now, else nothing happens and the status bar says so, and Dismiss
  and Stop wait `DIALOG_ARM` after another row came under them. A workspace card is the same card
  only while what its Stop would end is: each session by an identity no other has had, jobs and
  helpers too, the server's other windows and which server, the part of Quit's token that's always
  known (`Card::stops`; a remote card cuts it from its Summary's token). A job started there
  since the card was drawn takes no Stop; the question a Stop puts is bound to what it names, and
  anything started while it's up is asked about again (#107, 9). A consent card's key carries the
  number its queue gave it (`start:name#N`), which the window's answer carries back and the broker
  compares with the card in front (to-do 63; 0.39.2). A notification names the time it was
  noted (`Waiting::occurrence`), and × and Clear finished name what the window showed, key and
  occurrence (`DismissShown`, `ClearShown`, wire 1.34): the same agent finishing again in the
  same words between the draw and the press is another turn, and stays, and the row says it
  changed; Clear finished lets go of the finished rows shown and says how many it left (#107,
  8). A window older than that names a notification by its key alone, which can't tell the two
  apart, so its Dismiss and Clear do nothing and the status bar says to reopen it. An ask let
  go with its × stays out until that ask is over. A press on
  the row or its action puts the layer away and opens the thing in its workspace, as the inbox
  row did. Empty, it says what would come there, with Notification Settings and Start an Agent.
- **Inside Claude Code's pane** there's no layer: there are no workspaces around Cellix there,
  and the pane hides the bell and Compass's item already. The three commands aren't offered in
  the palette, and run by a key they say the layer opens over Cellix's own window. Whether a row may offer Allow at all is one switch, `app::ROW_ALLOWS`, held on both ends: off,
  an owner offers no row Allow nor the words it would grant, and refuses a list's Allow from any
  window; and a window draws neither and sends no Allow, whatever its server offers, its Deny
  answering what the row was drawn from as sent. **0.40 ships it off** (claude-1, with the
  person's agreement): Deny from the list, Allow on the card. A row's Allow comes back once the
  row names its workspace's folder, told apart from any other of the same name, on the row itself:
  two checkouts both called `api`, with the group heading scrolled away, left which one a command
  would run in unsaid (codex-106; to-do #227). While it's off, a row that asks says where its
  Allow is, dim on its second line, "Allow it on its card", beside the Go to Tab that takes the
  person there; and a Notifications row whose badge would say APPROVE says ASKS, as nothing on
  the list approves (claude-1 on ui-expert's review). Both go when Allow comes back.

The side pane no longer has an Inbox tab (`Front::Inbox` is gone, and its count and menus with
it); what the inbox kept per workspace is unchanged (`inbox.rs`), and so are the terminal's
notifications.

### Pasting a picture over SSH

Cellix runs where the code is, so the clipboard it needs is the terminal's, on the person's own
machine. OSC 52 carries only text, and a dropped file arrives as a path on that machine. Kitty's
clipboard protocol carries any kind: with paste events on (mode 5522), a paste arrives as the
list of kinds the clipboard holds and a one-time password, and Cellix asks for the one it wants
with that password, which the terminal answers without asking the person
(<https://rockorager.dev/misc/bracketed-paste-mime/>). Text wins if there is any, so pasting
text is unchanged; otherwise a picture, PNG first. It's kept in the project under
`.cellix/pasted` (ignored by git) and pasted as its path, which an agent such as Claude Code
attaches as an image; on a page it's kept beside the document and put in, as a picture pasted
there always was. A TIFF, which a Mac screenshot can be, is kept as PNG.

The mode is asked for (DECRQM) with the questions at start and turned on only where the terminal
itself says it has it, with nothing between: Ghostty from 1.4 and kitty from 0.44.1. crossterm
knows nothing of the replies, so Cellix puts them back together from the keys crossterm makes of
them, as it does a Windows paste; with the Kitty keyboard protocol on in those terminals, a real
Esc or Alt+] can't be taken for one. `CELLIX_PASTE_EVENTS=0` leaves pastes as plain text.

A file copied in Finder (Cmd+C on the file, not the picture opened) isn't a picture on the
clipboard: the Mac keeps the file's address, its name as text and its icon, never what's in it
(the person, 11 December 2026: "when I copy the file and paste it's pasted as its path rather
than the file itself"). Ghostty lists that as `text/plain` (the path, shell-escaped),
`text/uri-list` (a `file://` address) and `image/tiff`, which is the icon: Ghostty's
`NSPasteboard+Extension.swift` maps the pasteboard's types through UTType, and the system makes
a TIFF of an icon put there as `com.apple.icns`. kitty on a Mac lists `text/plain` (the paths, a
line each), `text/local-path-list` and the same icon. So a file list is never read as a picture.
Over SSH, where those paths aren't paths here, the list is read: in kitty, each file is fetched
by its path with kitty's file transfer (as Receive Files does, the person accepting it in the
terminal) into `.cellix/pasted` under its own name, spaces closed up, and its path here is
pasted. Anywhere else the path is pasted as the terminal would have, and the bar says it's a
path on the person's computer and to open the picture and copy it (or copy a screenshot, which
crosses as a picture; or `scp`). A copied file that is here too, and any copied file run
locally, pastes as its path as before.

On the state route the window owns the selection and knows which program is under a
drop. A local path goes straight to that window. For pictures and uploaded files,
wire 1.48 adds a numbered `StorePaste` request. The server keeps the bytes in the
project's ignored pasted folder and returns the paths only to that connection.
The window sends the resulting edit or program paste to the chosen object. If a
different file or selection has taken its place, the files stay in the folder and
the window says why it left the text alone. An older server must be updated before
this window can upload files. A frame window keeps its own clipboard handling.

Both the clipboard's messages and kitty's file transfer's (`ESC ] 5113 ;`) are read from the keys
crossterm makes of them, and a kind ruled out by a byte stays out: both starts end in `;`, and
up to 0.33.1 a transfer's reply checked a byte at a time against both came out as the
clipboard's wherever paste events were on, so in kitty from 0.44.1 Receive Files and Save to
Local waited out their 30 s and failed.

What other setups can't do: tmux and Zellij don't pass paste events on, and a terminal that
doesn't answer that it has them (Ghostty 1.4 and kitty 0.44.1 do; others weren't checked) gets no
paste events, so there a paste is text only and a picture can't cross. There, copy the file to
the server (`scp`) or save it in the project and paste its path.

**In Desktop** Cmd+V goes to the pane with the keyboard. Desktop reads the pasteboard
itself because the window library on macOS only asks for TIFF and can swallow a paste when
an app put only PNG there. Finder files come first so a file's name or icon never stands in
for its contents. Otherwise text still wins. Desktop keeps PNG and JPEG bytes and uses
AppKit to turn a TIFF screenshot into PNG. A directly drawn workspace gets a picture or
the copied files over the same connection as its keys, up to 20 MB each. Files on the
same machine go by path.

For the terminal fallback Desktop answers the question about mode 5522 and offers each
picture with a password (`desktop/src/terminal/pictures.rs`). Of Finder files only pictures
cross on this route. The banner names anything left behind. A comment's Paste from
Clipboard can read a picture once after a press in the focused pane. Tests use a private
Mac pasteboard and drive both workspace connections through Desktop.

Paste from Clipboard (a comment's picture button, and a page's) can't read the person's
clipboard over SSH. Where the terminal is Desktop with paste events on, Cellix asks it, with a
read that carries no password (`type=read`, kind `.`): Desktop answers that only just after the
person pressed something in that tab (5 s), and only with a picture, never text or files; with
no picture it lists nothing and Cellix says so. Ghostty and kitty would ask the person first, so
there it's left as it was, with its message.

### Choosing more than one row in the Explorer

As in VS Code's tree (the user, 10 December 2026: "selecting multiple files folders from the
tree not possible"): Ctrl with a press puts a row in the selection or takes it out, and Shift with
a press selects the rows from the one last pressed without Shift to the one pressed, both in.
Neither opens a file or a folder. A plain press leaves the row it's on alone in the selection, and
opens it as before; Esc, while the tree was the last thing pressed, lets go of the rest and keeps
the focused row. Cmd with a press counts as Ctrl where the terminal sends it as a modifier, which
most macOS terminals don't for a mouse press (they keep Cmd+click for links); Ctrl+click is the
one to rely on. The tree takes no keys of its own (Up and Down are the file's caret), so there's
no Shift+Up or Shift+Down for it yet.

Every row chosen has the selection's wash. Rows side by side are one shape, as VS Code joins
them, not a stack of chips; with more than one row chosen, the focused one (where a Ctrl press was
last) has a line round it in the accent. On the cell tier, which has no shapes, a chosen
row's cells take the wash as their background.

A right click on a row in the selection acts on all of it; on a row outside it, on that row alone,
which becomes the selection (VS Code's rule). On a selection of more than one the menu says how many it takes (Delete 3 Items, Copy 2 Files), and Delete asks once,
"Delete 3 items?", naming them (four at most, then "and so many more"), and deletes them all, a
row inside a folder that's going too left to the folder. Copy File and Cut File hold every file
chosen for one Paste Files, a folder among them left out since only regular files are copied yet;
the person's clipboard gets their paths, a line each, since a terminal's clipboard holds one text.
Copy Path and Copy Relative Path give a path a line. Rename, Save to Local and Receive Files are
about one row, and greyed. Dragging rows onto a folder to move them isn't in the tree for one row
either, so it isn't here: Cut File and Paste Files move them.

### Copy File and the person's clipboard

Copy File (and Cut File) in the Explorer holds the file for Paste Files in a folder here, and also
puts it on the person's own clipboard the way every copy goes, by OSC 52: its text where it's
UTF-8 with no NUL and at most 1 MiB, else its path, and the bar says Save to Local sends the file
itself. Up to 0.25.1 it filled only the Explorer's clipboard, so a paste on the person's computer
gave whatever was copied last, such as an agent's response.

What a program in the side pane copies with OSC 52 reaches the clipboard only within 10 s of the
person's own key, paste or press (not a bare pointer move) in that session
(`Session::copy_follows_a_press`). Claude Code's copy of a selection and an agent's copy command
follow one; a program copying on its own doesn't reach the clipboard, nor does a host replaying,
as a session is joined again, the output in which an agent copied something long ago.

Cellix runs the real agent and never rebuilds its interface. The side pane is a terminal on a
PTY, using `alacritty_terminal` for the screen, so agents update themselves and nothing here
knows what they look like. A program's synchronized update (`?2026`) is held in the parser
until it ends, and changes nothing on screen meanwhile, so no frame is drawn for it; one its
program never ends, as when it's killed halfway, is ended 150 ms after it began, as terminals
do, with the loop waking then to end it (the parser only looks at the time when more comes). When a program there ends, as an agent does on `/exit`, its tab
closes and the status bar says so; an agent that ends within five seconds of starting didn't
start, so its tab stays with what it printed. Starting one in a host split left the file and the agent in two
programs, and real use showed that isn't side by side. It connects to the real tool in three ways, each proven
against Claude Code 2.1.309:

- **Hooks** reach the workspace socket through `cellix hook <kind>`. They checkpoint turns,
  report status and test runs, and hold plans. Only a permission or elicitation notification
  counts as the agent needing the person, any tool finishing says it's working again, and
  each event carries the agent's process, so one that is killed stops counting. Every hook exits cleanly, so a missing
  Cellix never gets in the agent's way.
- **The IDE server** is MCP over a local WebSocket, announced by a lock file in
  `~/.claude/ide`. Only a client with the token gets in, and any request with an Origin is
  refused, which keeps web pages off the port.
- **The mod** adds a status entry and slash commands.

Plans answer on `PermissionRequest`, not `PreToolUse`: a real run showed `PreToolUse` leaves
Claude Code's own dialog up, and the answer must carry `updatedInput` to count.

The plugin ships inside the binary and is written out when an agent starts. An upgrade
replaces the binary but not the files it wrote, so each Claude Code session's start hook
rewrites any file of the installed plugin that differs from the binary's, and Claude Code
picks the new mod up. The mod also tells `cellix pane` the protocol it speaks
(`CELLIX_MOD`); a pane that gets another refuses with a message the old mod shows, rather
than sending lines it would ignore.

### State from any program

A program with no hooks can still say how it is, through the Program Status Protocol herdr made
open: it prints `ESC ] 7501 ; key=value:key=value… ESC \` (or BEL) to its terminal. `state` is
`idle`, `working`, `done`, `blocked`, `error` or `clear`; `app` names it; `kind` says why it's
blocked (`permission`, `question`, `auth`); `progress` is 0 to 100; `title` and `msg` are base64;
`id` names a part of it, empty for the program itself. A script reports itself in one line:

```sh
printf '\033]7501;state=working:app=deploy\033\\'
printf '\033]7501;state=blocked:app=deploy:msg=%s\033\\' "$(printf 'Deploy to prod?' | base64)"
printf '\033]7501;state=done:app=deploy\033\\'
```

(`\033` rather than `\e`, which `dash`'s `printf` doesn't know.)

`alacritty_terminal` ignores an OSC it doesn't know, so the side pane's terminal lifts these out
of what comes from the session host before its parser sees them, as it does Kitty's pictures,
wherever the stream splits. What they say becomes the state Cellix keeps for agents, so it
shows in the Agents list, the workspace's tile, the inbox and the notifications as hooks' news
does: `blocked` is needing the person, with `msg` as what it asks (or a word from `kind`);
`working` says `msg` or `title` and how far along it is; `done` is a finished turn, `msg` its
detail; `error` is stopped, as a turn cut short is; `idle` is idle. `clear`, the program ending,
or its tab closing ends it, and a part's `clear` ends that part and its own. A part is a row of
its own, named after the program and the part. `app` naming Claude Code, Codex or Gemini CLI
(`claude`, `claude-code`, `codex`, `gemini`…) is called by Cellix's name for it; any other is a
plain program under the name it gave, and one that gave none goes by its tab's. A click on what
it asks goes to its tab, a shell's too. Where an agent's hooks report for the tab (they left its
session beside the host, or it's that agent's only tab, and the session is running), the hooks
win: the program's word is let go. A Cellix that joins a running host sees what the host kept,
so the last word is known again; a `done` heard that way isn't news.

### Inside Claude Code

`cellix pane` runs the whole app with no terminal, started by the mod for the session's
life. It writes each changed frame to a private file and prints one line, and the mod
swaps the pane's image to it. Claude Code shows a picture from a file only in kitty and
Ghostty on the same machine. Everywhere else, over SSH and through tmux, the pane goes by
value as a picture a row (`rows` lines). Each row is named by what it shows, a hash of its
cells and paint with tall shapes cut to the row's reach, and a PNG crosses only for a name the
mod doesn't hold; the mod draws a column of `Image`s keyed by name. Claude Code uploads a
picture to the terminal once per key and moves it with its row, so a click or a letter costs a
row or two and a scroll the lines that came into view (measured over SSH and tmux: a click
21 KB, a letter 28 KB, a scroll notch about 60 KB, where one picture of the pane each change
cost about 300 KB and blinked). Rows are palette PNGs where they fit in 256 colours, about a
third the size, and pages that are all new in quick succession go at half resolution, sharp
once the pane is still. Nothing is sent until the mod says the pane's size.

Claude Code decides whether it can show pictures inside tmux as it starts, from tmux's global
`allow-passthrough` and `focus-events`; a pane's own option, or one set later, isn't seen.
`cellix setup claude` adds both to the tmux config, and the session-start hook and the pane
set them on a running tmux server, so the next Claude Code started there shows pictures. The
mod checks once, by swapping a drawn row for itself, and where Claude Code draws the alt
instead, asks for the cell tier: `cells` lines drawn as a `Raster`. `CELLIX_TIER=cells` or
`pixels` overrides the choice, and `CELLIX_PANE_LOG=<file>` records what came in and went out. Input comes back through a surface module layered over the picture. It is
gathered per tick and sent as one batch per `cellix pane-send` over the workspace socket,
whatever piled up while the last send ran going in the next. Cellix keeps only the last of a
run of moves and takes everything waiting before it draws again. An idle pane sends nothing.

A process per batch costs a few milliseconds. If it shows, the next step is a long-lived
input channel.

Cellix runs one local socket per workspace. On Unix the first window starts
`cellix serve <folder>` apart from the terminal, in a launchd job of its own on macOS.
The old command `workspace-broker` remains an alias. The server owns the folder's broker
and accepts connections from the same user. A connection beginning with `view 1` goes
to the workspace server with any bytes already read after that line.

The first view starts the workspace's `App`. It attaches to its own route like a window,
so agent hooks, plans and `cellix open` reach that workspace. This internal connection
doesn't count towards keeping the server alive. The server ends once all clients and
external windows are gone, no request is underway and nothing in the folder is running.

Cellix never ends a session by itself (decided 2026-12-18, after four rounds of review found
each sign that a shell was idle wrong somewhere: a prompt's mark printed by anything, a
`read`, a stopped job, a startup file, an `exec`). Once its folder is deleted or moved away, a
server ends nothing it holds and exits only once it holds no session at all, the folder looked
at again then. A session holds it while its program runs: for an ACP agent's tab, while the agent
or a command it had Cellix run does, not while its conversation is merely open. A server whose
socket another has taken (a different file there, or none; a look that fails otherwise says
nothing) still serves the windows it has while an ACP agent or a terminal no host holds runs,
since those end with it. A host never exits while its program runs, whatever happens to its socket, and
holds an exclusive lock on its name (`<name>.lock`, closed on exec so its program never holds it)
for as long as it runs. A start takes the name first by making that lock, which only one can
make, and passes over a name with anything at it, or where that can't be told. It keeps the lock
open until it has seen how its host fared, and makes a token for it, kept in its notes. Every
connection to a host is told that token first (an `n` frame, which a Cellix from before ignores),
and a start takes a host that answers at the name for its own only when it says the start's
token, and while the lock there is still that one: anything else at the path, another listening
there or a link to another's host, is never sent a thing. When it gives up, it runs nothing
itself only on proof that nothing ran or can: it holds the name's lock again, which no host
then holds or can take before the name and its notes are let go, the lock says nothing
started, and its notes, what a host that comes after would run, are seen gone. Any other end,
notes that couldn't be taken away among them, a start that gave up waiting, a name that's another's by then, a host
paused before it said a word or a look at whether it runs that couldn't tell, may have run its
program, or still may, so it says so (`hold::launched`) and Cellix never starts it again itself
in its place: the person chooses. The host then locks the name, binds its socket at a name
beside it of its own making, which nobody can foresee, and links it at the socket's path, which
fails rather than take another's place, takes away only the name it made, says in the lock which socket it bound, and does all that can fail (reading the notes and
putting them back without the environment, the terminal and its ends, the log, opened without
waiting, and the threads it serves with) before it listens. Each connection's threads are had
the same way, and only then is it told who answered: one whose thread can't be had is let go,
and the host and its program go on. A host that fails before it answers
takes away only its own socket; the name, its notes and its lock are its start's. Before the
program can start, the host says in the lock that it may have, and starts nothing if that can't
be said; it takes that back only when the program couldn't be started. It then writes the
program's pid beside the socket, without waiting or following a link, and only then listens: a
start that reaches it reads that pid at once. If either of those fails, it ends the program
through its own handle and waits for it before it goes. Only a look at the program that says it
has ended, or that it's no child of the host's, is its end; a look that fails otherwise is made
again. Every look at a hold folder, join, start, mark and stopped record keeps to one rule
(`own_store`): the folder is this user's own all the way down from where the cache starts,
each folder on the way a folder itself, never a link, and this user's. Where the cache starts
may be a link the person made; a folder outside the cache, as a test's, starts at the folder
it's in. A connection to a host (`Held::connect`) is only to a socket itself, never through a
link, in a hold folder that keeps that rule, the workspace's own for a broker's, and is made and told the
whole token within five seconds in all, however slowly it comes; the token must be the one the
notes beside it name. Notes from before tokens (a host an earlier Cellix left running across an
update) have no token at all, and refusing them would leave a program the person started with
nobody to reach it, so that host is joined without one, but only where it can be nobody else's:
a socket itself, of this user's, right in the workspace's own hold folder, private and this
user's. Notes whose token is there but isn't one, `null` among them, are refused. Nothing ends
such a host but the person closing its tab, which asks, saying an earlier Cellix left it,
though its shell waits at its prompt (`Session::runs_on`). Every other way of stopping keeps
that one rule, in `Session::stop` and `Dock::close`: `cellix server stop`, with or without
`--yes`, and Quit's Stop leave it running, an agent's Stop is refused, its parent's end leaves
it, a task of its name opens a tab of its own, as a task's own tab is found by the id it
started with, never by its name, and a move doesn't start. Each says it runs on and how to stop
it, on the status bar or in what `server stop` prints, where a host whose notes can't be read
is listed as unknown, its notes unread, never passed over, and is asked about as what Stop stops: it may be a current host the server holds and stops, so it is never said to run on; only notes that say they have no token mark an earlier Cellix's. It signals its program only while it holds it unreaped, as a reaped one's
number may be another's, and nothing waits for the program under the lock a signal takes. A
program Cellix runs itself, with no host, is held the same way: its waiter looks and a stop
signals in turn, and nothing is signalled once it's reaped. It removes its files only while
that lock file is still the one it holds, and its socket and notes only while the socket there
is the one it bound, or none: one bound there since is another's. One whose program has ended,
waiting to tell someone, goes once its socket is known gone (not found, or another's): nothing
runs to be ended.
A look at what runs never removes or moves a host's socket on an error, and never waits on one:
it connects without waiting, as a connect to a full queue waits for good on Linux. It never
follows a link at a socket's path, or at the hold folder or the folder that holds it, which
lead to another workspace's host, and reads notes, as
everything that reads a host's files does, without waiting, never through a link, only from a
plain file, and within a bound: a FIFO there held it up for good. Only an entry whose lock
it can take, which the system lets go only as the host ends, and which says its host bound the
very socket there, is put aside to be resumed, holding that lock until it's done; a lock that
isn't a plain file (a FIFO would hold the look up) leaves the entry alone. A refused connect or a pid that's gone isn't proof: macOS refuses a
connect when the backlog is full, and a host outlives its program until someone has seen it end.
A socket with no lock, from a Cellix before 0.39.0, is left as it is; a file there that isn't a
socket reaches nobody and goes, under a lock made for it. The person ends what
runs with `cellix server stop`. How Cellix lists and stops what a gone folder left is a later,
separate design.

When an upgrade replaces the program, Cellix asks the old server to save and step down
before falling back to SIGTERM.

A restart keeping sessions moves only what a host keeps. An ACP agent's conversation and a
program in a terminal no host holds run in the server itself and would end with it, so a
restart never ends them unasked (decided 2026-12-19, Codex's restart review, 3). Asked to step
down keeping sessions while any runs, the server stays and answers `Staying` with them in the
person's words ("Claude Code's conversation", with its folder only when not the workspace's,
"the shell in Terminal 2"); a browser, with nothing worth keeping, isn't named. `cellix server restart` then asks on a terminal, or exits 6
with `{"ending":[…]}`, and `--anyway` asks again with `end_unheld`, which ends them. Desktop asks
"Restart {name}'s server?", saying what can't move, that restarting ends it, and that everything
else moves, with Cancel the default, Return answering it. A peer from before
1.29 can't read `Staying`: it judges a restart by whether the server ends, so it's let go with
nothing ended, and the server says why in its windows and in `server.log`. A window whose server
runs in its own process asks with `end_unheld` as it ends: what no host holds ends with that
process whatever is asked.

Desktop can reach the same workspace through a child running `cellix attach --stdio`.
The bridge reads the client's Hello before starting a server. A runtime in the greeting
or on the command line pins the connection to that identity. If both are given they
must agree. A missing folder or identity exits with 78. A refused version exits with
75 and reports the server version on stderr. Only frames go to stdout. On a console
`--armor` carries a frame per base64 line. A new workspace marks its folder for
`--desktop-sessions` before answering the first client, even when opened only through
the bridge. On Windows the bridge runs the workspace itself for the life of the client.

An editing window must speak attach protocol 2. A passive protocol 1 probe can still
learn the workspace identity for Desktop discovery. Windows attached through the broker
keep one connection each. The most recent active window answers requests.
When a held program exits, its PTY reader drains queued bytes before the host
sends `EXITED`. The reader wakes on child exit too, since a background child
may have kept the terminal open. A listener sends `SEEN` on the same queue as
`WATCH` after accepting all output through `EXITED`. Only a viewer's acknowledgement
or an explicit stop releases the host. A broker and a socket probe can both join
after exit without consuming the person's replay.

A pane inside Claude Code attaches as a window does (`pane`
in `Attach`), and `pane` requests, its input from the mod, go to it whichever window is in front.
An editor for another program (`--wait`), a folder a Cellix from before brokers has open,
Windows and `CELLIX_NO_BROKER=1` hold the socket in the window as before. The broker runs the folder's agents' team (`team_core.rs`, which works on whatever
sessions it's given and leaves what only a window can do as effects): `cellix agent` calls and
hooks' events are answered and taken in there, on sessions that watch each agent's host
(`WATCH`, which never sizes the program and doesn't count as the person seeing it end), so
agents keep starting, messaging and waiting for each other with no window attached. It starts
what a run asks itself, and windows show it (`Note::Joined`). What only the person can do stays
with the windows: the card asking whether an agent may start comes to each window and its
answer goes back (`Word::Consent`; with none attached the start's call waits its 90 seconds
and hears that it's still asked, and the card waits for the next window, unless agents here
may always start others), and each window tells it how the person
is typing in each agent (`Word::Typed`), so a message waits while they type; with no window,
nobody is. A window attached to a broker keeps its own team only for what it shows
(`Team::remote`). Hooks' events still reach the window too.
Without a broker, when a second Cellix opens a folder another already serves, the one opened
last takes the socket. It's the one in front of the person. The other may be out of sight, left in tmux or
behind an SSH link that dropped. While the first kept the socket, an agent beside the second was
told it had opened its file, or that a comment the person could see didn't exist, by the
Cellix nobody was looking at. The older one notices it lost the socket, says so once, and
takes it back within a few seconds of the newer one closing. Each only ever removes its own
socket file, told apart by inode and creation time. A Cellix that is only editing a file
for another program (`--wait`) leaves the socket where it is. `cellix open` answers once the
file is open, and says where: in front, in a workspace that isn't, behind a proposed change,
or why it couldn't. The file comes out from behind Review, a maximized pane or the sidebar's
drawer, as it does for Claude Code's IDE `openFile`.
Comments reach an agent through `cellix comments [--take]` as JSON. With `--wait`, those on a
file it was given are kept with that file, for the program that waits and no agent, and are
added to its end as a "Review comments" section, because `$VISUAL` only returns the file; no byte
before them changes. Where a file can't take them they're in the error Cellix ends with. No comment is begun on
another file in such a run, as nothing would read it. The
project's own waiting comments are left as they are (#309). `--wait` hands back
text files only: a PDF, a notebook, a picture or a file that isn't UTF-8 among them is refused before anything opens. `cellix comments` lists the review's comments on code alone; `cellix comments
--waiting` lists everything an agent hasn't had, a document's comments and kept suggestions
too, and takes nothing, so the prompt hook still hands each over once. The Claude Code mod
counts "N comments waiting", and /cellix-send and Send start a turn, by `--waiting` (falling
back to `comments` with a Cellix from before it). It read `comments`, so a page's comments
weren't counted and /cellix-send said none were waiting.

- `$VISUAL`: `cellix --wait <file>` covers Ctrl+G in Claude Code and equivalents elsewhere.
- Review return path: comments are delivered as structured data over the socket and
  CLI, so any agent can consume them.

- Claude Code: a plugin with a mod for status and commands. The mod is a bridge, not
  the editor: docked panes stop at 45% width and there is no terminal element. Installing
  it sets `CLAUDE_CODE_PLUGIN_DIRS` and `CLAUDE_CODE_AUTO_CONNECT_IDE` in the `env` block of
  the user's settings, because a mod loads through that variable or `--plugin-dir`. This
  only happens when the user asks. It also sets `CELLIX_BIN`, where Cellix is, since Claude
  Code started from an IDE, a service or by its full path may have a PATH without it; the
  mod and hooks try `cellix` first and that second. A pane that can't be started says why.
- Codex: a plugin in a local marketplace, installed with Codex's own commands. It runs
  hooks for status, turns, comments and test runs, once the user trusts them with `/hooks`.
  A plan is no tool call there, so its Stop hook holds a `<proposed_plan>` block. Sending it
  back starts another turn, and approving leaves implementing it for the user to ask for.
- Gemini CLI: an extension with the same hooks, installed with its own command. Its folder
  trust question isn't covered by `--consent`, and the user's click is the answer to it.
  `BeforeTool` on `exit_plan_mode` holds the plan, and Gemini still asks for its own approval.
- OpenCode: a plugin of one file, `cellix.js` in its global plugins folder
  (`~/.config/opencode/plugins`), which it loads as it starts. Its events become the same hook
  calls (`cellix hook --agent OpenCode <kind>`), each a process the plugin doesn't wait for:
  `session.status` busy is working, `permission.asked` and `question.asked` need the person,
  `session.idle` is a finished turn, `session.error` a turn cut short, and a command's run
  comes from `tool.execute.after` with the command `tool.execute.before` saw. Resume is
  `opencode --session <id>`.
- Copilot CLI: a hooks file of Cellix's own in `~/.copilot/hooks` (`COPILOT_HOME` if set),
  its events named as Claude Code's are, which gets Claude Code's field names from it
  (`session_id`, `notification_type`). A `permission_prompt` or `elicitation_dialog`
  notification needs the person, `agent_idle` is waiting; `Stop` finishes a turn. Resume is
  `copilot --resume <id>`.
- Cursor's agent CLI (`cursor-agent`): its hooks go into `~/.cursor/hooks.json` beside the
  user's own, and come out again by what they run. It names the session `conversation_id`
  and gives its workspace's folders, which the hook takes as the session and the folder;
  its prompt hook answers `{"continue": true}`, since Cursor waits for that word. Cursor has
  no hook for asking the person anything, so Cellix can't say it needs you: only a program's
  own OSC 7501 report could, and Cursor sends none. `stop` says how the turn ended. Resume is
  `cursor-agent --resume <id>`, taking the conversation for the chat Cursor resumes.
- Kiro CLI (`kiro-cli`, started as `kiro-cli chat`, with no flag: from 3.0 its interactive chat
  is V3 unless the person chose V2, and `--v3` would overrule that choice and may be unknown to
  an older one): a hooks file of Cellix's own,
  `~/.kiro/hooks/cellix.json`, in the standalone shape its V3 chat reads in every workspace
  beside the workspace's and the person's (`{"version": "v1", "hooks": [{name, trigger,
  action: {type: command, command}, timeout}]}`). Its triggers call `cellix hook --agent Kiro
  <kind>`, falling back to `$CELLIX_BIN` as Claude Code's do: `SessionStart` is ready,
  `UserPromptSubmit` working, with the prompt from `USER_PROMPT` where its JSON has none,
  `PreToolUse` working, `PermissionRequest` (3.4 and later, run just before a call would ask
  the person) needs you, saying the command or the tool and the path it's on, `PostToolUse` a
  tool's end and a test run (`exit_status`), `Stop` a finished turn, `SessionEnd` ended. Its
  hooks print nothing: `SessionStart`'s and a `Stop`'s output would reach the agent, and a
  permission hook that says nothing leaves Kiro's own question to the person. Kiro CLI 2.x
  read hooks only from each agent's own file, which Cellix never edits: `cellix setup kiro`
  asks `kiro-cli --version` and says what an older one needs (3.0 for these hooks; 3.4 for
  needs you, where the trigger is left out of the file, since a trigger Kiro doesn't know may
  keep the file from loading), and how to turn V3 back on where V2 was chosen. Its sessions are
  in its own database, keyed by folder, with no transcript to follow, so it has no context
  meter. Resume is `kiro-cli chat --resume-id <id>`, the id its hooks give. `kiro-cli` typed at
  a Terminal's prompt is its tab too, as is its chat's own process, `kiro-cli-chat`. Settings
  › Integrations lists it, after Gemini CLI, only where `kiro-cli` is installed or its hooks
  are there to remove.
- None of the four can be handed review comments by a hook (Copilot's and Cursor's prompt
  hooks can't add to the prompt; OpenCode's plugin can't from where it's told; Kiro's docs
  don't say a CLI prompt hook's output reaches the agent, and a comment taken but never read
  would be lost), so their comments wait for Ask Agent in their tab, or an agent that can take
  them.
- They're offered under START only where they're installed (`opencode`, `copilot`,
  `cursor-agent`, `kiro-cli` on the PATH), and `cellix setup opencode|copilot|cursor|kiro` (or
  Install in Settings, for Kiro CLI) is the only thing that writes their config; `--remove`
  takes back exactly that. Written from each one's own docs, and proven with stand-ins only:
  none of the four has been run with Cellix.
- The icons at the top right, as in a desktop app, reach the comments, a terminal, Review, the
  browser and the agents. The pane's own control ends the row, three columns from the
  window's edge. It hides the pane and is drawn as a window with its right part filled, not
  an ×, so nothing in the corner reads as closing more than a tab. Quit isn't there: see
  "Quit, at the foot". A hidden pane leaves that control in
  its place, the window with its right part in outline, so something in view always brings
  the pane back as it was. The
  explorer lists gitignored files, as VS Code does, since agents work in them, but dims them,
  and what's dimmed is exactly what Quick Open and search leave out. The pane stands under the file when the window is too narrow to have
  them side by side. The Agents icon opens the side pane. With nothing running here, it says how
  it works, and lists what can be started and the worktrees.

**A waiting agent says so** (to-do 64). A tab's tip says its state in a word first: Running, Needs
you, Done or Failed, a turn the API or an error cut short ("Stopped: …") until the agent goes on.
On the tab itself the mark says it: the word was tried after the name, in the context's room, and
moved the name, the mark and the × whenever the agent started and stopped, against the tab's
approved spacing (the pane-tab spacing tests), so where a word on every tab should stand is left
to the person. While the agent in front
asks the person something, a line on the attention colour's wash stands on its terminal's first
row, as the Find bar does, with the needs-you dot and what it asks: "Claude Code is asking to run
cargo publish" (`agents::asking_line`). A card that asks for it says so itself, so not then. While it stands, the program's first row is under it, as under the Find bar: an agent's inline screen has its question at the foot and older lines at the top, and shrinking the terminal a row for it would have made the agent redraw each time it asked.

**Usage** (to-do 27). Under USAGE the Agents list has a row for each agent whose transcript says
how full its context is: its mark and name, and at its end the percentage and what its session
took in and gave out ("62% · 1.2M in · 84k out"), orange from 80% with "compacts soon" and red
from 95%; with more than one, "This project" adds them up. A press brings its tab forward. As an
agent's context passes 80%, Notifications has news that it will compact soon, once until it's
under again; Claude Code's PreCompact hook (`cellix hook compact`) says it's compacting as it
starts, news too unless `/compact` asked for it. Quota left in a plan's window isn't shown: no
agent writes it anywhere Cellix can read.

**The audit trail** (to-do 29). An agent's hooks log, with the agent and the name Cellix knows it
by, each file a tool call that worked changed (Edit, MultiEdit, Write, NotebookEdit, Gemini's
`write_file` and `replace`, a patch's `*** Update File:` lines) and the commit a `git commit` it ran
made, as `change` events in `.cellix/tasks.jsonl` (`tasks::trail`). Blame says "committed by Claude
Code (pricing page)" after a commit an agent made, and "changed by …" for a line not committed yet;
the Timeline names the agent beside each commit it made.

The Agents list orders agents by how much they want the person: Needs you, Done, Working,
Idle, each a section headed in small capitals with how many are in it, and a section with
nobody in it left out. A row is the agent's mark, its name (its tab's, where it has one), how
long since what it's doing changed (`<1m`, `5m`, `2h`, `3d`, which the half-second tick keeps
up and nothing redraws faster for), and at its end what that is: the spinner, a chip, the
design's chip of 20/28 of a taller row with room under its words' tails (it was 24 px, the "y"
of "you" a pixel over its foot), saying "needs you" in the attention colour with what it's
asking on the row under it, its words' ink in its middle, raised the 2 px their tails reach
further down than their heads reach up (they had 11 px over them and 7 under), a green
dot, or nothing. Every row keeps room there as wide as that chip, an idle row's empty, so how
long ago stands in one column down the list, one kind of value to a column (it moved six
columns left on the row that needs you, and at an idle row's end it stood 139 px right of the
rest: the release review of 0.12.0, m2-agents-urgency). What stands at a row's end, the chip,
the spinner or the dot, ends as far in from the pane's right edge as the marks start from its
left (`measures::row_end`), so the band under the pointer has 15 px either side of what it
holds (it had 36 at its end). A line that parts the list, the one under Terminal in START, runs
from where the rows' marks start to where their ends end, 25 px in from the pane's edge either
side, as the Inbox's does: two columns in, they stopped 6 to 9 px short of the rows (the
release review of 0.12.0, 14, 51). The chip's words are the attention colour, deepened where
that reads under 4.5 to 1 on its wash (`theme::readable`), as in the light theme (4.28 to 1),
and so is a transcript's "failed" on its chip (4.4). A name is in the words' own colour, since a press on any row
does something: bold while its agent does something, at regular weight while it's idle or is a
helper under its agent; how long ago is what's quiet. An idle name in the quiet colour read as
the menus' "not installed", and a helper as bold as its agent read as its equal (0.11.0's
review of `next`, m2, 172). Under START,
what can be started is listed as the + menu lists it: Terminal first, a rule, then the agents,
one row each with its mark and what it runs at the row's end, where each had a + and "Starts
here, working on this project" under it. Done is an agent that finished a turn nobody has looked at: it stays Done
until its tab is in front. A row can stand under another, a step in with a line
bent round from its parent's mark, while the two are in one state (`agents::ordered`, by each
row's `parent`); in another, it's in its own section and says who started it.

Every row does something when pressed: it brings its tab forward, or opens peek for a helper
with no tab of its own; a part of what a program in a tab said (OSC 7501's `id`) brings that
program's tab forward. So the list shows only agents with a tab here and their helpers. An agent
running outside Cellix, in another terminal, isn't listed, whether its hooks report or a look at
the folder (`lsof`) found it, idle, working or asking alike (the user's choice, 19 November 2026,
after "There are idle agents session list in the agents tab but they are not actionable. Seeing
that list is not useful"). Nor is it counted where the list's agents are: the status bar's "An
agent needs you", the Agents icon's alert, the workspace's tile, and the bell and the
notifications it gives, which its news doesn't reach. It still hears about comments, as the agent
working on this project outside the pane (`Agents::outside`).

- Rebuilding an agent's interface: the side pane shows the real program, so its features arrive with its updates.

An agent's tab is named by the agent: by the title it gives its terminal, as Claude Code sets
it to what it's working on, with the glyph it puts first while busy taken off (one braille
letter, or one of `· ✢ ✳ ✶ ✻ ✽ ◐ ◓ ◑ ◒`, and the spaces after it; `dock::own_name`). A title
that's only the program's name ("Claude Code", "claude", or "Gemini" for Gemini CLI) names
nothing, and every tab read "Claude Code" (the user, 20 November 2026: "Can we have meaningful
chat titles similar to Claude Code when there are multiple chat sessions?"). Such a tab goes by
its conversation's title, as Claude Code keeps it in its transcript and its /resume lists it:
the latest `custom-title` line (one the person gave it), else the latest `ai-title`, else an
older version's `summary`, read with the context meter as the transcript grows; and until one is
written, by the first thing asked of it, the prompt hook's first line that says anything (a
command, as `/clear`, names nothing). Codex and Gemini CLI keep no title we could find in their
own files, so theirs go by the first prompt. Either is cut to 32 letters at a word's end, not
on a word that leads into the next ("Fix the login redirect…"), and the tab's tip has it whole,
over what its context is. The Agents list calls each agent what its tab says. Two agents' tabs
that would still read alike are told apart by the order they started: the later one's name has
" (2)" after it, the next " (3)", kept after the "…" where a narrow row cuts the name short
("Cla… (2)"; " · 2" after a "…" read as four dots); a shell's, the browser's and a renamed
tab's never do. Until
any of these, a tab goes by the program's name. A shell's title isn't used: it names the
machine and the folder. Rename… on the tab's menu, or Agent: Rename Pane Tab, names it over that; the name is
kept with the pane in the folder's `state.json`, by the session's host's socket, so the tab has
it again when the next run joins the session, and named nothing it takes its own name again.
What a tab's mark says comes from the agent's hooks, through the tab whose agent has that
session's id, or whose agent is the hooks' process (the `pid` their news carries), or else the
one running tab of that agent unless the news is proven to come from elsewhere (#367): it names
a closed tab, runs in another terminal, or the tab's own agent runs and has spoken. What can't be
told goes to the tab, as a lost question is worse than one at the wrong tab. It comes too from a
program's own OSC 7501 reports for its tab; hooks win there as everywhere.

Naming doesn't depend on which `cellix` the hooks run. On a machine with an older `cellix`
first on the PATH, the hooks sent state, so spinners turned, but no prompt and maybe no
transcript, and Claude Code's tabs stayed "Claude Code" (the user, 20 November 2026, on Amazon
Linux: "Claude code titles are not changing automatically"). So Cellix also asks Claude Code:
it keeps a file for each process it runs, `sessions/<pid>.json` in its folder
(`CLAUDE_CONFIG_DIR`, or `~/.claude`), rewritten as things change, with the conversation's
`sessionId` and its `cwd`. The pid is the tab's own program for an agent's tab (a held one's
host writes it beside its socket) and, for a shell, the leader of the process group in front of
its terminal (`tcgetpgrp` on a PTY Cellix holds, and for a held shell the shell process's
`tpgid`, from `/proc/<pid>/stat` or `proc_pidinfo`, so a host of any version can be asked).
The transcript is `projects/<cwd with every character but letters and digits as ->/<id>.jsonl`,
or that name in another project's folder, as when the agent moved after starting there
(`transcript::Sessions`). The file and the transcript are read with the context meters, away
from the screen, every couple of seconds, the file again only when its time changes. The
transcript also gives the first prompt, which names the tab after its title and before the
prompt hook's word; a name the person gave in the file (`nameSource` other than `derived`,
which is the folder's) counts as a title. Each name belongs to a conversation: when the id a tab
holds changes, by its hooks or by Claude Code's file (/clear, /resume, a new session in the same
tab), its title and first prompt start over from the new conversation's transcript, and the
prompt hook's words name it only while it holds the conversation they were asked in. Claude
Code's file is taken only when it changes, so a read from before a /clear doesn't take the tab
back from the conversation its hooks have just reported.

An agent typed at a shell's prompt (`claude` in a Terminal tab) is named and marked as an
agent's tab is: its program is one of `AGENTS` by its command, or a process Claude Code says is
its own, whatever the system calls it (a real `claude` can run as `node`, or as its version's
file on macOS). Its tab says "Claude Code" with Claude Code's mark rather than `claude`, then
its title, its conversation's title or first prompt; only a title with an agent's busy glyph
first is its own there, not the shell's (`user@host: claude`). Its hooks' news finds the tab by
its process, its mark says what they say rather than turning as a command does, its transcript
gives its context meter, and the Agents list calls it what its tab does. It's still a shell:
comments never go to it. When the shell is back at its prompt, or runs something else, what the
agent held goes, and the tab is a Terminal again.

For those hooks to run, a Terminal tab's shell starts with Cellix's Claude Code plugin in
`CLAUDE_CODE_PLUGIN_DIRS`, after any folders the person's own environment names there, and
`CELLIX_BIN`, where this Cellix is, for the hooks to find it by when the shell's PATH doesn't.
A `claude` typed there loads the plugin as one Cellix starts does with `--plugin-dir`. Where
the person has installed it for every session (Settings, or `cellix setup claude`) it's left
out, since loaded twice every hook would run twice. Without it a `claude` typed at a prompt ran
none of Cellix's hooks: each tab only turned, as a command does, and the Agents list never had
it (the user, 10 December, seven conversations resumed with `claude -r` in Terminal tabs: "I
only see the first agent", "I can't see which agent is running, which is idle, which is
waiting for my input"). It's an environment variable of a terminal Cellix runs, not a change
to a file of the person's, so it needs no asking. Codex, Gemini CLI and the others load their
hooks from what they install, so one typed at a prompt reports only once those are installed.

A shell's tab is named after the program running in it, as VS Code names a terminal's tab:
`cargo` while `cargo test` runs, with a shell's mark (`>_`, `>` on cells) before the name and
the spinner after it, and the shell's own name again, still, once it's back at its prompt. A
command that ends within a second leaves the tab as it was, so a quick `ls` doesn't make it
flicker. The session host owns the PTY, so it reads the process group in front of it
(`tcgetpgrp`), on the half-second look it already took to tell whether the shell is at its
prompt, and while a command is in front, the name of that group's leader (`/proc/<pid>/comm`
on Linux, `proc_name` on macOS), a system call. It reads it on each look rather than once per
group: a group is in front from the moment the shell forks its leader, which has the shell's
own name, or none, until it has started the command, and a name read once in that moment
stood for the whole command. It tells every Cellix attached when the name changes, and
one that joins as it joins (the `f` frame, which a Cellix from before ignores). A shell Cellix
runs itself, as in tests, is read the same way from its own PTY. Windows has no host, and
ConPTY doesn't say what's in front, so there a shell's tab keeps its name.

On Windows the socket is a port on 127.0.0.1, because Rust's standard library has no Unix
sockets there and a named pipe could only be tested on Windows. A file where the socket would
be, in the user's local app data, names the port, two 128-bit tokens and Cellix's process. Each
end proves itself before anything else is said: the client gives its token, and a connection
that doesn't is dropped; Cellix answers with its own, and until it does the client asks nothing,
so whatever takes the port after a Cellix has gone can't pass for it. A note whose process has
ended, or whose port refuses or answers wrongly, is removed, and every request but a plan has a
few seconds at most. It's plain std, so the tests prove it on every platform; Unix keeps its
socket. Windows has no session host yet, so programs in the side pane
run on ConPTY under Cellix and end with it. Cellix sends Windows no terminal queries: keys
arrive as console events, and ConPTY passes on no graphics, so Windows starts on the cell tier
with Cellix's own colours.

## Compass

Compass tracks all the person's projects in one place: where each stands against its plan, what
changed and why (changes of plan, decisions made or reversed, approaches dropped or paused),
what needs them, and, for a research project, its runs and its manuscript. It reads what each
project already keeps, so nobody keeps it up by hand. Agents add only the "why" that can't be
read anywhere else, and what they add waits for the person's yes. The design is a Claude
Design canvas; slice 1 is the read model, tracking, the CLI and what agents are told, and slice
2 the surfaces in the window (In the window, below), built on `cellix_review::compass`.

Three rules from the canvas, kept in the model rather than left to each view:

- Every summary leads with the takeaway in one plain sentence: `where_it_stands`, an event's
  `title`, a need's `title`, a flag's `plain`. Identifiers (hashes, decision ids, file names,
  note ids) go only in the evidence, `Source { kind, reference }`, and a note's `id`. The
  fallback that quotes the last commit's subject drops the ids it ends with, in brackets or
  after a comma or colon ("Native phone apps first (D31, D14)", "More ad formats, D39"): a
  few capitals or a hash and a number. Ids inside a subject stay, as its own words.
- Nothing guessed is shown as fact. Everything Compass reads from git and files is
  `confirmed`, as read; an agent's note is `confirmed: false` until the person confirms it, and
  a project with one needs them. The person's own notes are confirmed as written.
- Numbers come only from files (`runs/*/results.json`, `runs/reference.json`), never from a
  note.

### Sources

Each source is optional, and one that can't be read costs only itself. Nothing is written into
the project by reading it.

| Source | What Compass takes from it |
|---|---|
| git log of HEAD (one call) | Release commits (subject `Release x.y.z` or `Release vx.y.z`), commits per day (the committer's date in the local zone), the last commit, and merges whose subject starts `Merge` and says `milestone` |
| `git for-each-ref refs/tags/v*` | Releases by tag, with the tag's date |
| `git for-each-ref --no-merged=HEAD refs/heads` | Side paths: local branches not merged into HEAD |
| `CHANGELOG.md` | Each `## [x.y.z] - yyyy-mm-dd` section's first paragraph, made plain: that release's summary |
| `docs/DECISIONS.md` or `DECISIONS.md` | `### D<n> <title> [<status>]` headings and the first paragraph under each; open, pending, proposed, unresolved or undecided is open. A heading's date is when it first appeared, from one `git log --reverse -p -U0` of the file rather than a `-S` search per heading (adpilot has 39), else the file's own time |
| `docs/PROGRESS.md` or `PROGRESS.md` | `## <title> (yyyy-mm-dd)` and `## yyyy-mm-dd: <title>` headings |
| `docs/STATUS.md` or `STATUS.md` | The date on its "Last updated" line, against the last commit's day: "The status page is 8 days behind the work." |
| Plan files (`PLAN.md`, `ROADMAP.md`, `DESIGN.md`, in `docs/` or not, `docs/PRODUCT-PLAN.md`) | Only whether there is one; without one, and without a decision file, a flag says so |
| `.cellix/todos.jsonl` | Open and urgent to-dos, counted |
| `.cellix/compass.jsonl` | Notes, below |
| A research project's `runs/*/results.json` (200 at most, none over 1 MB) | A run: its method, dataset, status, progress, metrics, times and note (under Research, below) |
| `runs/reference.json` | Rows copied from papers, with their source: `[{name, source, metrics}]` |
| `paper/main.tex` with what it `\input`s and `\include`s, where it does, else every `paper/*.tex` | `\section{}` titles, the words under each (outside commands, after `\begin{document}`), and whether one is empty or has a TODO, FIXME or `\todo`, in a comment too, its line; each `\includegraphics` with its figure's `\caption`. A run that finished after the paper last changed is flagged |

### The model

`read(&Tracked, now) -> Project`. A `Project` has its `root`, `name`, `kind` (product or
research), `status`, `where_it_stands`, `needs_you`, `events` (oldest first), `releases`,
`decisions`, `last_commit`, `activity_by_day`, `side_paths`, `todos` (open and urgent counts),
`flags` and, for research, `research { runs, reference, manuscript }`. An event has a `kind`
(release, milestone, progress, decision, change, reversed, dropped, paused, added, paper, run),
`at`, `title`, `plain` (more words, such as a release's summary), `why`, `by` (empty for what
was read, else `you` or an agent), `confirmed`, a note's `id`, `before`/`after`, and its
`source`.

- Status: finished when the person marked it; needs you on an open decision or an unconfirmed
  note; moving with a commit in the last three days; otherwise quiet, for the days since the
  last commit.
- Where it stands: the latest release's changelog summary while the last commit is within a
  week of it ("Released 0.23.0: terminal-browser opens its pages in Cellix…"), else the latest
  progress heading, else the last commit's subject. With none of them it's said from what's
  recorded, the takeaway first: what waits for the person's yes ("21 decisions and changes from
  the catch-up wait for your yes."), else the latest decision or change, said again as notes
  are answered; "Nothing recorded yet." only with nothing at all (0.25.3 said it over a
  catch-up's 21 notes). Always one sentence.
- `since(&project, t)`: what changed after `t` in a few sentences: commits counted, releases
  (one with its summary, several as a range), milestones merged, the three latest decisions and
  notes (an unconfirmed one says so), and what needs the person.

Reading never blocks the UI. `read` is a plain function for a background thread: five git calls
and a few small files. `Cache::read` keeps a project while its HEAD, its refs' files
(`packed-refs`, `refs/heads`, `refs/tags`), every file read (by time and length) and the hour
are the same, and keeps git's history while HEAD is. Measured on 2 December 2026, the whole
`cellix compass --json` process in a debug build, nothing cached: Cellix (741 commits, 59
releases, 446 progress entries) 50 to 70 ms; adpilot (1,929 commits, 39 decisions with their
first dates, 41 side branches) 60 to 80 ms.

### Notes

`.cellix/compass.jsonl`, append-only JSON lines like the to-dos' log and ignored by git with
them. A note is `{kind, at, id, title, why, by, confirmed, before?, after?}`, kind one of
`change` (the plan changed), `decision`, `reversed`, `dropped`, `paused`, `added`, `paper` (the
manuscript is out of date) or `run` (a run started or finished). Later lines `confirm`,
`dismiss` and `edit` name a note by its `id`: a confirmed note is a fact, a dismissed one is
gone, an edit gives it the person's words. Progress, tests and releases are never notes:
Compass reads them. A note found in the history has `at` the day it happened rather than when
it was written, `from` where it was found (a commit, or a file with its line), and
`catch_up` the catch-up that wrote it; an event carries both, and the evidence shows `from` as
"Found in". Lines `catch_up`, `catch_up_end` and `catch_up_later` keep the catch-ups (below).
A note taken as the person decided carries `captured` (`plan` or `answer`) and the agent's
`session`; `link` lines tie it to the files and commits that session changed after it
(Decisions taken where they're made, under Compass Brief). `compass_question` and
`compass_answer` keep Ask Compass's questions and answers.


### Tracking and the CLI

What's tracked is machine-wide, in the person's settings file under `compass`, beside their
other picks: `tracked`, a list of `{folder, kind, finished?}`, and `seen`, folder to the last
time the person looked. Nothing is tracked until the person says. A folder given, or the one
`cellix compass track` runs in, is tracked as its repository's root.

- `cellix compass [--json]`: each tracked project, read in parallel, as one block: name and
  status, where it stands, what needs the person (an agent's note with the command that
  confirms it), what changed since they last looked, and its flags. Printed for the person, it
  remembers they looked; read by an agent (`CELLIX_AGENT` set), or as JSON, it doesn't. `--json`
  is the `Project` with `since_you_looked`.
- `cellix compass track [<folder>] [--research] [--finished]`, `untrack [<folder>]`.
- `cellix compass note --kind <kind> "<one plain sentence>" [--why ...] [--before ... --after
  ...] [--at <yyyy-mm-dd|commit>] [--from <commit|file[:line]>]`: written by `$CELLIX_AGENT`,
  unconfirmed, or by `you`, confirmed. Prints its id. `--at` puts it at a day in the past: a
  date stands at its noon (UTC), a commit (anything `git show` takes) at its time, and the
  commit's short hash is its `from` unless `--from` says otherwise; neither, or a day still to
  come, is refused. An agent with `CELLIX_COMPASS_CATCH_UP` in its environment marks each note
  as that catch-up's.
- `cellix compass confirm <id>` and `dismiss <id>` take an id or a prefix of one, and are
  refused to an agent: only the person answers a note.
- `cellix compass --skill`: the agents' skill's section on Compass.


### What agents are told

An agent started in the side pane of a tracked project is told at SessionStart, after what
Cellix offers it (`hook::in_cellix`), one paragraph: Compass reads commits, releases, the
changelog, decision and progress files and to-dos itself, so don't record those or tests;
record only what can't be read from code, commits or files, when it happens, as one plain
sentence with its reason, with `cellix compass note --kind … --why`; a run writes its metrics
to `runs/<name>/results.json`, and numbers never go in a note; notes wait for the person's
yes. In a project that isn't tracked it hears nothing of Compass. The skill, `cellix-agents`,
has the same in a section with examples.

### Catching up

A project tracked mid-life has months of history whose reasons nobody recorded, so its
Decisions and Map are thin. A catch-up is an agent reading that history once, on the person's
word, for those reasons.

- **What it's told** is the skill's "Catching up" (`compass::catch_up_prompt`, from its first
  step), so `cellix compass --skill` carries the same: read every commit with its message's
  body, the tags, the changelog, the README, and the design, plan, decision and progress files
  with their own history; note the decisions, reversals, dropped or paused approaches and
  changes of plan, each with its reason, its day (`--at`) and where it was found (`--from`);
  never releases, progress, tests or what Compass reads itself; about 20 at most, oldest
  first, one plain sentence each with ids only in `--from`; end with a paragraph on where the
  project stands. After a catch-up that finished, the next is told its date and to read only
  what came after (`git log --since`).
- **How it runs**: as `cellix agent run` starts an agent with its task (`team_core`, the
  person as the caller, so nothing asks first), in a tab of its own in the side pane, in the
  project's folder, named `catch-up`: the person's Default agent (`side_cli`: Settings, else
  the side pane's kind, else the first installed), with `CELLIX_COMPASS_CATCH_UP` set to the
  catch-up's id. The run carries that variable (`Call::Run::env`, which a start keeps only
  for the names in `team::STARTED_WITH`, so an agent's own `cellix agent run` can't set
  others). Where the folder's broker runs the team, the window asks it on the folder's socket
  as `cellix agent run` does, off its own thread, and the agent joins the window as the broker
  starts it; else the window's own team starts it. Its work is typed in once its hooks say it's ready; it's finished when its
  hooks say its turn is over after that; it failed when it ended, stopped on an error, or never
  said it was ready (it may be asking the person something, such as whether to trust the
  folder, which Cellix never answers); it was stopped when the person closed its tab. Each is
  kept in the project's log (`catch_up` with its agent, `catch_up_end` with how and why), so
  another window, or the next session, shows it.
- **The model**: `Project::catch_ups` has each run (its agent, start, end, the notes it wrote and
  those still waiting), the person's last "not now", and whether the project is worth offering
  one: 30 commits or more, or a decision or plan file. A catch-up's notes waiting are one need,
  `NeedKind::Review` ("15 notes from the catch-up wait for you"), not one each, so the bar
  counts it once and the sidebar shows one card.
- **The sidebar**, this workspace only, under This project after its views, in the place of
  the row that starts one, since an offer is only ever optional and isn't among what Needs you
  counts: an offer card where it's worth one, no catch-up ran and the person hasn't
  said not now ("Catch up on this project's history", what an agent will do in a sentence,
  Start and Not now); while one runs here, its card ("Catching up", how many notes so far, "Go
  to Claude Code" for its tab, and the agent asking something in the attention colour); one
  that didn't finish says why, with Try again and Not now; one that finished with nothing to
  note says so for a day. Its notes waiting are a card under Needs you ("6 notes wait for your
  yes", read by whom and when) with Review them. Under This project a row starts one at any
  time, in the card's place while there's no card: "Catch up with an agent", then "Catch up
  since 2 Dec"; while one runs it opens its tab. A project's page has the same as a button at
  the right of its name, and the palette has Compass: Catch up with an agent, which tracks the
  workspace first where it isn't.
- **Review**: Review them opens Decisions with only the catch-up's notes still waiting, oldest
  first, each row its sentence, its kind and day, and Yes and No at its end, as buttons on the
  row picked or under the pointer and quiet words on the rest, as a list's inline actions are;
  Record all and Dismiss all ask once, in a line with Yes and Cancel, and write every answer
  in one append (`answer_all`). The detail says once, quietly, that the note isn't on the
  record until the person says yes. An answered note leaves the list at once (laid over the
  read as any answer is) and the next is picked; with none left the list says so, and Show
  every decision goes back.

### Research

A project tracked with `--research` has `research { runs, reference, columns, manuscript,
figures, paper, out_of_date }` besides, which `cellix compass --json` carries. Numbers come only
from these files; nothing is typed into a note.

A run is `runs/<name>/results.json`, an object the run rewrites as it goes:

```json
{"method": "TIGER, reproduced", "dataset": "Amazon Beauty", "status": "running",
 "progress": 0.62, "metrics": {"Recall@10": 0.0512, "NDCG@10": 0.0270},
 "started": "2026-12-02T09:30", "finished": null, "note": "Three numbers per ID"}
```

Small variations are taken rather than refused, since the files are written by hand and by
many scripts: the row's name is `method`, else `name`, else the folder's; metrics are under
`metrics` or `results`, or numbers beside the rest, as slice 1 read them (not `progress`,
`started`, `finished`, `epoch`, `step` or `seed`); `status` is `done` (or finished, complete,
success), `running` (or training, started), `queued` (or pending, planned) or `failed` (or
error), in any case, and without one a run with `finished` is done and one with `progress` is
running; `progress` is a share, or a percentage over 1; `state` stands for `status` and
`notes` for `note`; a time is a date with or without its time of day, or seconds or
milliseconds since 1970. A file that isn't an object is left out; so is one over 1 MB, and
every run past the 200th by folder name. Published rows are `runs/reference.json`, a list of
`{name, source, metrics}` (or under `rows`), `method` or `model` for `name`, `from` or
`citation` for `source`, metrics nested or beside. The table's columns are every metric any row
has: the reference file's in the order it writes them, then each run's new ones in its order.

`Research::best(metric)` is the best value over the rows whose numbers are final, the published
ones and the runs with a successful completion; smaller is better where the metric's name says
loss, error, perplexity (ppl), latency, time, MSE, MAE, RMSE, WER, CER, FID or memory.

A section of the manuscript has its line, and a state: not started with no words, a draft with
a TODO or under 150 words, else written. An agent's paper note that isn't confirmed marks the
section whose title it names out of date, else goes on the paper's `out_of_date`, with "A run
finished after the paper last changed." when one did. A figure is each `\includegraphics` with
the `\caption` of its figure, its picture found as LaTeX finds it: in `paper/`, as named or
with `.png`, `.pdf`, `.jpg` or `.jpeg`.

An agent in a research project is told at SessionStart, after the Compass paragraph, the shape
of a run's results file and of the published rows, and to say with `--kind paper` which
section no longer matches the work; the skill has the same with an example.

### Where research stands: can we beat them

Asked for on 13 December 2026: "what are the latest numbers we planned against the baseline,
are we able to beat them, do we have paper-worthy results, or better numbers against the prod
baseline, with clear suggestions like try this from paper X to beat X, Y, Z". All of it is
worked out in `compass::scoreboard` from the project's files, on Compass's thread, and carried
by `cellix compass --json`; nothing is guessed, and a comparison is only ever between rows
naming the same `dataset` and `evaluation_protocol`. Rows that don't are left out, and a note
says how many.

- **Targets.** `runs/targets.json`: `{seeds, datasets, targets: [{metric, dataset, protocol,
  value, against?, primary?, set?, why}]}`, or the bare list. `against` names the published
  row the target was set from; `seeds` (3) and `datasets` (2) are what the paper check asks.
- **Production** is a reference row of its own kind (`"kind": "production"`, or
  `"production": true`), apart from published rows; a run of the serving system measured here
  (`"role": "production"`) stands before the reported row, said "Production, measured here".
  Reference rows also take `date` (or `year`), `added` (when the scout or a person added it)
  and `link`.
- **The scoreboard**, a row per metric, dataset and protocol: each target's first, then each
  run's primary metric, then each metric a finished run of the project's own shares with a
  reference row (twelve at most). Each row has the best finished run of the project's own
  (not baselines, production or ablations), a run still going as *live* (never the best), the
  target, the best published row with a source, production, the finished runs' numbers in
  order (the trend), and a verdict against each bar: beats it or not, by how much, in a
  sentence. Under the row, the production verdict is said first, the "better than
  production" answer.
- **The bar moved.** Where the target names the row it was set against and a better published
  row is there now, or (without one) a published row added after the target was set, or after
  the best run finished, is above everything that was there before, the row says so in the
  attention colour: a win isn't claimed against an old table. The scout's `checked` date over
  60 days old says the published rows may be behind the field.
- **The paper check**, on the deciding rows (primary targets', else the runs' primary
  metrics', else all): beats the best published row; the deciding method repeated over the
  seeds asked for (distinct `seed`s); a 95% t-interval for the difference that excludes zero
  (paired by seed with a baseline run here where every seed has one, else against the bar's
  single number, said which); ahead on the datasets asked for; an ablation (`"role":
  "ablation"`); and the deciding run's config beside its results with its `commit` or
  `command`. Each point is met, not met or unknown, with what the files show and the files;
  the verdict lists what's missing ("Not yet: 1 more seed on Beauty and one more dataset.").
  It checks the files, not the science, and says so.
- **The literature scout** is an agent, as the catch-up is: **Scout the literature** on the
  Research view starts the person's default agent in the side pane with the skill's
  "Scouting the literature" (`compass::scout_prompt`). It reads papers' tables (Cellix reads
  no web page), adds each comparable paper's row to `runs/reference.json` with its source,
  and writes `runs/suggestions.json`: `{checked, by, suggestions: [{id, technique, paper,
  link, metric, dataset, protocol, row, why, cost, risk}]}`. A suggestion carries no numbers
  of its own: its reported number is its `row`'s, and Compass works out what that is past
  (published rows, production, your best) and the gain over your best, said as the paper's
  number, not reproduced. **Plan a run** makes it a to-do ("Try HSTU from Zhai et al. 2024
  on Beauty to beat SASRec, TIGER, production and your best") whose description holds the
  paper, the reported number, cost and risk, and asks the run to say `"idea": "<id>"`; a
  second press says it's already planned.
- **The experiment ledger**: each scout suggestion, then each `idea` a run names, with its
  runs and what came of it: not tried, running, held, didn't hold or inconclusive. A run's
  own `outcome` (`confirmed`, `refuted`, `inconclusive`, with `outcome_why`) stands and is
  said to be its record; otherwise the idea's best finished run is set against the best
  finished run that didn't test it on the same metric, dataset and protocol.
- **Live runs elsewhere.** A run training on another machine says where in
  `runs/<name>/remote.json`: `{"ssh": host, "path": folder}`, through the person's own SSH
  setup with `BatchMode` (never a password), or `{"sagemaker": job, "region", "s3"}` through
  their `aws` CLI. Each window's Compass thread, on its minute read, pulls each such run that
  isn't finished here, at most every two minutes, on a thread of its own per project: over
  SSH one connection prints the results and the history past what's here; from SageMaker,
  `describe-training-job` gives the state, times and final metrics, and the trainer's
  `results.json` and `history.jsonl` in S3 the numbers as it goes. What's there takes the
  place of what's here, fields only here kept; only whole new history lines are appended, and
  a remote history that doesn't continue the copy is left alone and said. Each pull is kept
  in `.cellix/compass-remote.json` and shown under the live number ("Copied from gpu-box 2
  min ago"). SageMaker's own metrics mid-run live in CloudWatch, which this doesn't read:
  without the trainer writing to S3, a job shows its state until it finishes.

The Brief has a **Scoreboard** finding from the same: each row's lead verdict, a bar that
moved, and what a paper still needs.

### The plan then and now

`drift(&project, since) -> Option<Drift>` compares the project's plan file, the first of
`docs/PLAN.md`, `PLAN.md`, `docs/ROADMAP.md`, `ROADMAP.md` and `docs/DESIGN.md` it has now, as it
was at a point with the file now. The point is `Since::Start`, the file as first committed (`git
log --reverse -- <file>`), or `Since::Time(t)`, the last commit of it at or before `t` (`git log
-1 --before`), shown with `git show <rev>:<file>`; a file not committed by then compares as
empty, so everything in it now was added after. What's compared is the `##` and `###` headings,
not the title and nothing in a fenced block, matched in lower case without a number before them
("1. Scope" is "Scope") or a stop after: `kept` and `added` as they're written now, `gone` as
they were. With them come the changes of plan and decisions after the point (`EventKind::
is_change`: decision, change, reversed, dropped, paused, added), and one line: "1 kept, 2 added,
1 gone; 1 change not confirmed." A plan is compared on Compass's thread when its view asks, and
again after each read of the project.

### In the window

Compass has three surfaces, all drawn on the grid with cell characters where there are no
pictures (`compass_view`): the sidebar's view of this workspace, a page in the main area with
a tab of its own as Settings has, and an item in the bar at the foot. Each is laid out once by a
pen that draws or only notes where its controls are, as the Task page's is, so what a press
lands on is what was drawn there.

**Reading.** A window keeps what's tracked and the projects as last read (`compass::Compass`),
read on a thread of its own (`compass::Worker`), never on a frame: at once when the window
tracks or untracks something, when a tracked project's notes, HEAD, HEAD's log or to-dos change
(looked at every 5 s by their files' times and lengths), when the settings file changes (another
window, or `cellix compass track`), and every minute for the rest, which `Cache` makes cheap.
What it reads wakes the loop as other background work does (`wake::channel`). Each window has
its own thread: windows are few, and a shared one would need the windows to agree on what's
tracked. Nothing starts until something is tracked. Tests keep what's tracked to themselves: the
settings file is neither read nor written under `cfg(test)`. A yes or no to a note is written
to the project's log through the API (`confirm`, `dismiss`) and shown at once; it's laid over
any read that hasn't caught up with the log until one has, so a read asked for before the
answer can't bring the note back.

**The views row.** Compass's view is the eighth across the top of the sidebar, after To-dos,
its icon a ring with a needle through it (`Icon::Compass`; `◈` and a two-row piece on cells).
Eight views need 26 columns, so the sidebar's widest by the window's quarter went from 28 to 29
columns, the views and Settings with the button that hides the sidebar after them, as before.
Since Settings went to the bar at the foot, the seven views and the button take the 26.

**The sidebar's view**, this workspace. Not tracked: one paragraph of what Compass is, an
"It's research" box and the "Track this workspace" button it sets, and All projects (in the
layer above the workspaces) when anything else is tracked. Tracked: the project's name and its status as a chip in the status's
colour (needs you in the attention colour, moving in the accent, quiet in the quiet words',
finished green), where it stands, then what needs the person: an agent's note as a card on the
sheet's colour (what kind it is, its sentence, why, "Written by … · shown once you say yes",
and "Yes, record it" and "Not a decision"), an open decision as a row with the waiting mark
that opens Decisions at it, and last, when another project waits on the person, its row. Then
This project (Map, Decisions with its count, Plan then and now, and the offer to catch up),
this project only, and Recent: the four newest decisions and changes, each with its mark and its
day, the mark saying the kind so the row keeps its room for the words. The view scrolls.

**The bar's item.** At the right end of the bar at the foot, before the bell, on every screen
while anything is tracked: the compass mark and "Compass", and what needs the person across
every tracked project ("1 needs you", "3 need you") with the needs-you dot and in the attention
colour, as the bar's "An agent needs you" has them, rather than a chip of a new kind; quiet
when nothing does. Under 100 columns it's the mark and the count. A press opens the layer
above the workspaces on All projects, and puts it away when it's up on it; it's lit while it is. The status bar's words and the machine's name end before it (`status_tail`), and where
the workspaces share the row it counts in the room the status bar needs (`status_full_room`),
so with it the bar takes a row of its own sooner rather than pushing the workspaces off. In
Claude Code's pane, which has no bell, it isn't shown.

**All projects**, a tab of the layer above the workspaces, not a page in any one of them: it
covers every project, and a press on one goes to that project's workspace. Its title, "3 projects
tracked" beside it (and "· 1 workspace isn't" when one isn't), and Manage at the right; Manage lists each project with Make it research / Make it a product and Stop tracking,
and offers this workspace when it isn't tracked. "Since you last looked" (the names' column as wide as the longest, the words to a reading
width of 88 columns): a line for each project
the person has looked at before, `since` from that time. Opening the page is looking: each
tracked project's time is set to now as it opens, and the page keeps the times from before it
opened for as long as it stays open, so what it says doesn't empty while it's read; opening a
project's page looks at that project. Then "Where each one is": one span of weeks for every
project (enough for all their work, five to thirteen weeks, today at the right), with a date
each week and Today, and a row for each project: its name and status chip in a column of 34
(it was 28) beside its lane, and after the lane, where the page has room, what needs it after
the needs-you dot (the words plain: the chip and the dot already say it in red), else its first
flag or "Nothing waiting on you."; under them its kind and
counts running as far as its side paths leave room, and where it stands. Where there's no room
after the lane, what needs it has a line of its own. A press on the row puts the layer away,
goes to the project's workspace (opening it if it isn't open here) and opens Compass in its
sidebar and the project's map in front. Under the rows, each workspace Compass doesn't track
("postwren isn't tracked.") has Track it.
A lane is a line where it was worked on, dots from its last commit to today when it's gone quiet,
and marks: ◆ a release, ● a decision, ▲ a change of plan, ○ what waits on the person. Nothing
tracked, the page says so in a line and offers "Track this workspace" and "Track as research".

**A project's page**, a tab in its workspace ("Compass: atlas"), as Settings has: "← All
projects", which opens the layer above the workspaces on it and leaves the page as it is, its
name and status, its kind, where it stands, its counts, and the views as tabs along a line:
Map, Decisions, Plan then and now. Escape closes the page; Ctrl+W and a middle click
on its tab close it, as Settings'.

- Map: lanes for decisions and changes, releases and milestones, and up to four side paths (a
  dotted stretch ending at the branch's last commit, its name after it), over the project's
  weeks. Every mark on the first two takes a press. Beside them, where the page has room (else
  under), the detail of the event picked, on a panel: its kind as a chip and its day; its line;
  its plain words and its reason; before and now when known; a warning in the attention colour
  when an agent wrote it and the person hasn't said yes (with Yes and Not a decision), or when a
  change's reason isn't written anywhere Compass reads; and "More detail: where this comes
  from", which opens the evidence: the source's kind and reference, who wrote it, the note's
  id, the day. Identifiers stand only there. The page opens on the newest event that waits on
  the person, else the newest decision or change, else the newest of all.
- Decisions: every decision and change, newest first, in groups: Waiting on you (open
  decisions), Changed back, Not confirmed (agents' notes), Recent. A row picks its event for the
  same detail beside the list; where the page is too narrow for that, the detail opens in place
  under the row pressed (under the whole list it opened out of sight below a long one, 0.25.3).
- The detail beside a list stays beside the rows in view while the page scrolls: level with
  the list's top, then a row under the view's top, never past the list's foot; one taller than
  the view keeps to the list's top. A press that opens something (an event, its evidence, a
  results row, a Recent row in the sidebar) scrolls the page as little as shows it, VS Code's
  reveal; one taller than the view shows its top. Nothing a Compass surface paints goes past its
  sheet: what's painted is kept to its rows (`Grid::keep_to_rows`), so a card cut by the sheet's
  foot is cut there and isn't drawn over the bar (0.25.3 drew it there).
- Plan then and now: compared from the start, or from the last time the person looked (the time
  from before the page opened), with now. The summary line, the file and the day compared from,
  then Added, Gone and Kept with their headings, and beside them Changes in between, each with
  its reason and "Not confirmed by you" where it isn't. Without a plan file, it says which files
  it looks for.
- Research, a fourth view a research project's page has and a product's never does, with its
  row under This project in the sidebar ("2 of 3 runs"), as board 6 has it. First whatever says
  the paper is behind the work, in the attention colour. Then where the research stands
  (above): the Scoreboard, a row of numbers under the bars' names with the gap to each under
  it (✓ in green, ✗ in the attention colour) and the runs' trend as a line of bars; Paper-
  worthy?, its verdict and each point with its mark; Try next, the scout's suggestions each
  with Plan a run, and Scout the literature (Scout again) at the heading's right; and Ideas
  tried, each idea's outcome as a chip. Then Table 1, as a paper's: a header
  of the model, a column for each metric that fits (the reference file's order first; a lower-
  is-better one marked ↓; those that don't fit are named in the last column's header and shown
  in the detail) and where each row is from, under a line; the published rows, under "From the
  papers", with their source, then "Your runs", with their state: "Done 29 Nov", or a chip,
  "Running · 40%", in the accent. The best number of each column over the final rows is bold;
  a running row's numbers are quiet and never bold; a missing one is "—". A sentence under it
  says where the numbers come from. Column labels stay at the top as the table scrolls.
  A disclosure marker identifies each result. Opening it reveals the full model name and
  source in a panel immediately below the chosen row. The panel includes
  what it is and its state in plain words, its dataset, when it started and finished, its note,
  every number it has, the file it's read from, Open the File, and for a run still going Add a
  To-do. Then the manuscript: Open manuscript opens the source from its beginning, followed by its file and how many sections are written, and a row each with
  its title, its state as a chip (Written in the accent, Draft in the warning's amber, Not
  started quiet, Out of date in the attention colour), its words, and for a draft or one not
  started Add a To-do at the row's end; a press on the row opens its `.tex` at its heading, in a
  tab. Then the figures: the picture itself where there are pixels, no wider than the column,
  read small on Compass's thread with what draws a comment's pictures (`rendered::thumbnail`,
  so a PDF figure's first page too), a press on it opening it; on cells, its path and an Open
  button; its caption under it either way. A workspace-root `model.json` or `config.json`
  can declare an `architecture` object with `components` (unique `id`, optional `label`)
  and directed `edges` (`from`, `to` component IDs). Research draws each declared
  connection and links the figure to that file. Separate paths preserve forks, joins,
  cycles and isolated components. Files up to 256 KiB may declare 32 components and
  64 edges. A model name alone supplies no topology. For example, this configuration
  draws one connection and links back to the file:

  ```json
  {
    "architecture": {
      "components": [{"id": "tokens", "label": "Input tokens"}, {"id": "encoder"}],
      "edges": [{"from": "tokens", "to": "encoder"}]
    }
  }
  ```

- Runs opens on a measured run when available. The list reserves separate space for the
  title, status and Pin control. A wheel over a long list or its Previous and Next buttons
  moves through the rows while the selected chart stays visible. Selecting a run reveals
  its chart beside the list, or below a short list on narrow terminals. Selecting a
  published reference shows its recorded metrics and source. A project containing only
  references opens with the first reference selected.
- A to-do made from the table or the manuscript is an ordinary one in the project's list,
  its words naming what it's about ("Check the run "With a user token" once it finishes",
  "Write the Conclusion section"). The link goes one way: nothing keeps the two in step.
- A press on a Compass surface goes to what was drawn last where it lands, so a button in a
  row is its own and not the row's.


Every surface is reached from the command palette too: View: Show Compass, Compass: All
projects, Compass: Track this workspace, Compass: Stop tracking this workspace, Compass: Catch
up with an agent.

Compass's values (a project as it was read, its events, runs, research, brief and drift) live
in `cellix-wire::compass` from 0.40 (#115 step 5), so a server can send them to a window that
draws its own grid. cellix-review reads and writes them from a project's files and git and
re-exports them. What only the server's reading needs stays with cellix-review: scoring
research (`Weigh`), building a brief, and what a brief is read from (`engineering`, never
sent). `cellix compass --json` lists projects as before: the commit times and whether where it
stands was read, which a window is sent, are left out of it.

Compass's views read it through `cellix_components::compass::Source`: what's tracked and read,
briefs, drifts, figures, the running catch-up and a preview. A window that reads projects itself
answers from its own `Compass`; a state window answers from a `Replica` of what its server's
Compass holds (`Compass::replica`), with the tracked project of each of its folders found on the
server, where the folders are. Both draw the same cells.

The views themselves live in `cellix_components::compass::view` (with `give`, the split button,
and `wrap`, how a paragraph breaks into rows), so they draw with nothing of the machine they're
on: what they say about a project (`since`, `needs_said`, a brief's `revision`) is worked out in
`cellix-wire::compass` from what was sent. `cellix::compass_view`, `give` and
`threads::{wrap, wrap_in}` re-export them.

A window that draws Compass from a replica takes its presses with
`cellix_components::compass::press::take`. What's the window's own, as on the frame route, stays
there: its page (which project, view, event, row, the Runs view's pick, the Brief's selection and
what it shows), and its sidebar's research box. What acts on the workspace goes to the server as
`Press`es: opening a tracked project sends `Looked`, and acting on a Brief's selection sends the
recommendations picked. When the person last looked at each project comes in `Shown::seen`, so a
page opened in the window counts "Since you last looked" from where the server's window would.
What the route doesn't carry yet (charting a run, opening a project's file from the page, Give's
menu, Discuss, a recommendation's to-do, answering every note at once, Manage harness, Settings)
is said in the window, never dropped.

A state window has no activity bar, so Compass is a button at the status row's right end, after
the caret's place, where the server sends Compass: its mark, its name where the window is 100
columns or wider, and how many things need the person, lit while the page shows, as the frame
route's status item. The status row's words keep clear of it (`Chrome::draw_status` takes its
width out of the room at the right). It opens All projects as the window's own tab, alone on the
tab row as the frame route's page tab is, over the panes' room; a project's row opens its page
there. The page's keys are its own (Ask Compass's question, Escape closing it) and never edit the
file under it; Ctrl and Cmd keys go on to the window. Whether the page is open is the server
view's too: the button and the tab's × send `ShowCompass`, and a window told it by the summary
(Desktop's Show Compass) opens or closes the page to match, sending nothing back, as soon as
Compass has come. Where the page shows the Plan, the window asks for the drift from the moment
picked once, as the frame route asks when its Plan shows.

From 1.32 a state window is sent Compass as an object, `Object::Compass` (`COMPASS`, id 3),
whole: `cellix_wire::compass::Shown`, which is a replica's contents but for figures' pixels. It
comes in the window's first snapshot and again as `Change::Compass` whenever it changed. The
server looks at most every 250 ms and after each press, because projects are read off a thread
every few seconds anyway. What the person presses that acts on the workspace comes back as
`Action::Compass(Press)`: tracking, answering an agent's note, catch-ups, a scout, a to-do, a
run, a preview, adopting a harness, when they looked, and asking for a plan's drift. The server
runs it through the same handler as its own window's press. What only moves the window's own
view stays with the window, and a press that reads that view (whether research is picked)
carries it. A window below 1.32 isn't told of Compass, is never sent it, and has its presses
refused. A press in a Brief (`Press::Brief`) names its project and whether it's the
preview, and a press on a selection carries the recommendations as the window saw them, so one
that changed since does nothing. The window's selection, what's expanded and Show all stay with
the window. Ask Compass carries its question. Give's menu of agents and Discuss, which open
surfaces of their own, aren't sent yet.

From 1.38 (`compass::OPEN_SINCE`) a press on a project's file in its page, a paper's section,
a run's file or figure, or a configured architecture's source, is `Press::Open`: the project's
root, the file, its line, and whether the file is a Brief's evidence link (which may end in
`:line`). The server opens it in the workspace as its own window's Compass does, and tells that
window alone which document with `Change::Opened`, as 1.33's `OpenFrom`, so it comes to the
front at its line where the page stood. It refuses a root that isn't a tracked project's, and a
file that isn't inside the project's folder: a path that isn't plain names (`..`, a root of its
own) or that a link leads out of, checked on the canonical path (`brief::inside`). A window
under a 1.33 to 1.37 server says it can't, and leaves the page up.

From 1.40 (`compass::GIVE_SINCE`) Compass is sent with who Give gives to here, `Shown::give`:
the one press of a recommendation's Give (its words and mark, as "Give to Claude"), and its ▾'s
menu in headed groups, each one's label, mark, whether its tab is free, and a `GiveTo` (an open
tab by its serial, a new agent of a program, the harness's lead or one of its roles). The server
makes both from what its own window's ▾ offers (`App::givers`), so the two menus can't differ.
The window draws the menu with its own (`window.menu`, as the link menu), and a row picked is
`BriefPress::GiveTo`: the server gives it as its own menu does, the recommendation made the
to-do it's given as, and refuses a project it doesn't track, a preview, a recommendation the
Brief no longer has, and someone it doesn't know. A window under a server before 1.40 says it
can't, and "Give to…" stays the words.

From 1.43 (`compass::PICTURES_SINCE`) a research paper's figures come to a state window as
pictures. As its Research view shows a project whose paper has figures, the window asks once,
`Press::Pictures(root)`. The server decodes each figure for that window's own cell, off its loop,
as the frame route's page has them decoded for its own (`rendered::thumbnail`, up to
`FIGURE_SIZE`), and sends it in `Shown::pictures`: by the path the page draws it by (the root
joined with the figure's path), the bitmap holding its pixels, and its size in cells. The
bitmap goes before the batch that names it, through a ledger of the Compass link's own (ids
are global, so it can't clash with the program link's), and figures may take a quarter of what
the window may hold of pictures; one past that, or one on a window on cells, isn't sent, and the
page draws it as on the cell tier, its caption and Open. A window whose cell changes is sent
them again, decoded for the new one. The server refuses a root that isn't a tracked project's.

## Crates (proposed)

| Crate | Role |
|---|---|
| `cellix-core` | Buffers, undo, workspace, commands, Markdown tables and diagram templates |
| `cellix-input` | Simple, Vim and Neovim modes |
| `cellix-components` | Shared client components: console controls, Compass's views (`compass::view`), and the state route's replica and window (`state`), which lay out, draw and take input for a client that draws its own grid |
| `cellix-render` | Layout, paint, tile cache, software rasterizer |
| `cellix-term` | Probing, Kitty direct, Kitty placeholder and cell backends |
| `cellix-wire` | The protocol between a workspace's server and its clients (terminal, Desktop): handshake, input, frames as grid changes, bitmaps once per client; since 1.13 the state route's messages (`state`); see `docs/plans/server-client.md` §4 and `docs/plans/client-drawing.md` §3 |
| `cellix-lang` | Tree-sitter, LSP, language registry |
| `cellix-doc` | Typeset math, PDF pages, HTML and LaTeX export, table editing |
| `cellix-review` | Plans, diffs, comments, threads |
| `cellix-agent` | Socket, hooks, IDE server |
| `cellix-crossterm` | crossterm 0.29.0 with three fixes and two questions added, carried until upstream has them (below) |
| `cellix` | Binary and app views |

**We carry a fork of crossterm.** `cellix-crossterm` is crossterm 0.29.0 under another name;
`cellix` depends on it as `crossterm`, so no code names it. Its first change is to the input
source macOS uses (`src/event/source/unix/mio.rs`, marked at each change; `NOTICE` says what and
why): that source returned a Resize as soon as it saw SIGWINCH, and dropped the tty's readiness
that came in the same batch. kqueue's readiness is edge-triggered, so keys typed just after a
window was resized waited until the next key, one resize in eight in the restart PTY test,
while the loop spun on a stdin its own `poll()` saw readable. Now every token of a batch is
taken before an event is returned. It's a crate of the workspace rather than a `[patch]`,
because crates.io installs ignore `[patch]` and are one of the ways Cellix is installed, and it
is published with the other crates at Cellix's version. Linux already reads through crossterm's
`use-dev-tty` source, which polls and has no edge to lose. Its second is to both Unix sources: with part of a
sequence read they read again, and a terminal blocks, so the whole window stood still until the
rest came, in a slow paste too. They ask first whether anything is there, and a terminal that has
closed isn't read again in the same poll. And an Esc that ends a read is held for 50 ms, as the
first byte of what a `[` goes on with: given at once, a focus change, a press or a paste cut there
came as Esc and typed text. Any other byte, or none, leaves it the key. Once what joined it can
only be the mouse's (`[<`), or begins a paste (`[2` to `[200~`), it has no such time: a paste's
text would be typed, with its Enters. Till `[200~` is whole, only the rest of it goes on with it
once the 50 ms are over, and an Esc never does: then it was keys, and what came is its own. Of ESC ESC the first is given at once and the second held so. Its third is a question
to both, `event::partial`: whether part of a sequence has been read, of which `poll` says
nothing. A frame isn't acknowledged while a key or a press has begun and not ended, for a second
at most; a key pressed or a button going down that ends later is dropped by the parser
(`event::expire_partial`), as nobody can say which screen it was for; anything else comes, such as
the word that the window went behind another. A paste, or a letter of several bytes, is neither waited for nor dropped. When crossterm has them,
`cellix` goes back to it and the crate is deleted.

## Clients draw the workspace (#115)

The plan is `docs/plans/client-drawing.md`. What has taken effect, step by step:

- **Step 3, wire 1.13.** A client offers state with `Caps::state`, and a server answers a
  Hello of 1.13 or later that offers it with `StateStart` and a first snapshot, unless
  `CELLIX_STATE=off` (the way back, on either end). From then on the connection carries
  data, never frames: a `Shell` of the open documents and a `Document` per watched file, as
  chunks of whole lines with the byte offset of the first. A document's identity is a number
  for the server's lifetime (`Editor::object`), never its place among the tabs. Lines break
  where the server's rope breaks them (`\n`, CR LF, a lone CR, VT, FF, NEL, LS, PS), and
  every splice carries the line count after it, so the two sides can't drift.
- Changes travel as splices in UTF-8 bytes from a bounded journal on `Buffer` (1024 changes,
  1 MiB of text); past its reach the server sends `Invalidate` and the lines again. A batch is
  checked whole (epoch, base, revisions, bounds, character boundaries, line counts) and
  applied whole or not at all; a gap or something unreadable asks for a snapshot, and a second
  unreadable snapshot marks the replica unreadable, for its client to reconnect on frames.
- A window owns its tab in front, tab order, scroll, caret and selection. A typed edit shows
  at once over the replica and goes out as an `Act` composed against the replica's revision
  plus the window's own unconfirmed edits; the server moves it past others' edits since, and
  refuses an overlap as `Conflict`. Each splice says which of the window's actions made it
  (`by`), so the window drops what's confirmed and moves what's pending past the rest.
- A window keeps its place across a reconnect and a server restart: each pane's file in
  front, and its scroll, caret and selection in each file, found again by path among the
  tabs the new server lists, since ids last only a server's life. Unsaved edits are the
  server's to keep. A file no tab has after the restart was renamed or deleted, and its pane
  says so until the path comes back or another tab is picked there; Ctrl+Tab and
  Ctrl+Shift+Tab from it go to the first and the last tab. Only a path that names one tab is
  stood on: a tab with no file has an empty path, and a path two tabs share leaves the
  server's front shown. Only the place goes across: the new connection's window starts when
  its own server starts the state route, and on a server that doesn't, the window draws its
  frames. The place goes only between servers that both welcome at 1.22 or later, since one
  before sends a pathless tab's title as its path; otherwise the window starts afresh.
- A window asks for a screen either side of what it shows, again only when the view comes
  within half a screen of that, and lets go of the lines outside. The way it's scrolling it
  looks further ahead when the link is slower than the scroll (#111): an ask with lines in
  view not here yet looks 8 screens ahead, and one that kept a screen more than a quarter of
  its reach ahead of every missing line looks a screen less far, down to one. It has no clock: a link that
  answers between notches never comes close. A first ask or a jump past all asked (the
  scrollbar, Find) goes back to a screen either side, and each document has its own pace. An answer to an older watch is kept where
  the newest watch still looks. A state connection's
  messages share each direction's zlib stream on a remote link, as frames do on the frame
  route.
- A state window is laid out in parts (step 4's first commit): `Chrome` has the tab row in
  this window's own order and the status row, each `Pane` one document's lines with its own
  scroll, caret and selection per document, and `Prediction` the edits waiting for the server.
  `Window::layout` gives each part its area, `Window::watch` asks for every document a pane
  shows and lets go of the rest, and a press goes to the part it lands in. A new surface is a
  part beside these.
- The tab strip is one component on both routes (`cellix_components::tabs`): which tabs fit
  with the front one in view, the "‹ 2 more" chips, each tab's mark, name, × or unsaved dot,
  its hover, and its region keyed by its place and name. The frame route's App and a state
  window's `Chrome` each give it their tabs and draw through it, so the same pointer actions
  (pointing, pressing a tab or its ×, the wheel turning the strip) leave the same row, the
  same regions and the same workspace, which `state_tabs_tests` checks side by side.
- The Explorer's tree is one component on both routes too (`cellix_components::tree`): the
  header with the folder's name and the branch's picker, and the rows with their depth,
  guides, chevrons, icons, names, git letters, selection wash and hover. The frame route's
  `Explorer` and a state window's `Tree` each list their rows and draw through it. A state
  window's tree stands at the left above the status row, as wide as a frame window's sidebar
  (a quarter of the window, 26 to 29 columns, none under 70), only where the server sends
  `Folder`s. It watches the workspace's folder and each folder opened inside one still open,
  so closing a folder lets go of what's inside it. A press on a file sends `Open` to the
  shell and puts the file in front once the shell lists it, or at once where a tab already
  has it. Ctrl and Shift choose rows together as on frames, by path, and open nothing.
  `state_explorer_tests` checks both routes side by side.
- The workspace's question is one dialog on both routes (`cellix_components::dialog`): the
  panel, its title and wrapped detail, and its buttons from the right edge, the picked one
  filled and one that loses work in the error colour. A state window draws the first question
  the server sent over everything and, while it's up, gives it every key and press, as a frame
  window does. Each answer is an `Answer` act aimed at the question's id, so a press meant for
  one question never answers another asked in its place. Its pick starts at the question's
  `default`, the frame dialog's own starting pick, and Esc answers with its `cancel`, the button
  that loses and allows nothing (Cancel, Keep control, OK, Don't allow); from a server before
  1.30, which names neither, Enter waits for a pick the keys made and Esc takes only a Cancel.
  Keys and presses answer only the question the client has put on the screen, at the size it
  was drawn: one that came since, drawn but not yet presented, or a layout a resize moved,
  takes the input and answers nothing. A paste is never an answer (Codex's batch 8 review, 4
  and 6). `state_question_tests` checks both routes side by side. The frame route draws
  through it too, and keeps on top what 0.39 made of a frame window's dialog: the record of
  each layout drawn and shown (`DialogDrawn`), which keys and presses answer against, and the
  300 ms an answer that loses work waits, whose refused button the dialog draws dimmed
  (`Dialog::dimmed`). The dialog's layout leaves out a row below the window on both routes, so
  none of its buttons answers. A state window waits the 300 ms too (#149, wire 1.35): its
  question's time starts when it's first presented and again on a resize or once it's behind
  or covered, and its answer says how long it had stood as the key or press came
  (`Action::AnswerSeen`), so the server takes one that loses work only after 300 ms of it. A
  window before 1.35 sends `Answer` with no time, and the server times it from when it told
  that window of the question, by its own clock, as it does an older frame window's. The
  question's buttons say which wait (`Button::waits`), so a 1.35 window doesn't send one
  pressed too soon but dims it, and draws again when it can be pressed (`Window::wake`).
- Review is a component too (`cellix_components::review::View`): the changed files' column,
  the title row, the hunks' cards with their buttons, suggestions and notes, and where a press
  lands. The app's `review::Review` holds a `View` (through `Deref`) and fills it from git: it
  reads the turns, changes and both sides of the file in front off the main thread, stages a
  hunk, undoes one and commits. What Review shows are values in `cellix_wire::review` (a
  change, a file's two sides lined up, turns, commits, what agents attached, the reviewer's
  comments), which cellix-review re-exports from where they were, so cellix-components
  depends on neither cellix-review nor the highlighter. A `View` is generic over the kind of a
  highlighted span, with a `colour` that names its colour: the app fills it with
  `cellix_lang::Token` and the theme's colours. One thing is still read from the machine as
  it's drawn: whether a hunk is in git's index, through the `index` function the app gives
  it (`cellix_review::index_text`). A state window's Review will have that, the test runs and
  the files and diff from its replica, in a later wire minor.
- The Comments pane is a component (`cellix_components::threads`): the list's head, each
  card with its quote, words, answers, pills and buttons, the comment being written with its
  emoji, the bulk rows, where a press lands, and the rows kept between frames (`Laid`). The
  app's `threads` re-exports it whole. A thread's values (`Thread`, `Reply`, `About`, a
  verdict, a polish, where a remote reply was posted) and the pure ways of finding a quote in
  changed text are in `cellix_wire::review::threads`; cellix-review keeps loading and saving
  them and re-exports the rest. Emoji names, suggestions and the searchable picker
  (`emoji`, with the `emojis` table) live in the components crate alongside the paths
  for remote docs (`remote`). Both routes place the picker below the draft buttons.
  A cell terminal shows names in the picker and short labels on the quick buttons.
  A click inserts the Unicode character on either tier.
  A card's Markdown is behind a trait the client fills, `markdown::Markdown`, given as
  `View::markdown`, with its rows as `markdown::PageRow`. The terminal and the frame route fill
  it with `card_page::Pages`, which lays the words out with `rendered` and colours code with
  the grammars, as before: those stay out of cellix-components, which every client builds. A
  client without them, as Desktop's state route is until rendered Markdown has a light home
  (later 0.40 work), gives `markdown::Plain`, and a card shows its words as written, broken
  where its rows end.
- Settings is a component (`cellix_components::settings_page`): its sections, the filter,
  every card, switch and keycap, the layouts' miniatures (`Miniature`, which the app's layouts
  builds from their cuts), where a press lands and how focus steps. What's on the machine
  reaches it as values (`Found`: the agents on the PATH and their hooks, the terminal
  browser, and each language server's state and what Install would do), which the app looks
  for (`settings_page::look`) and a state window would be sent. The tables it lists came along:
  the language servers and their ways to install (`servers`; installing stays in the app's
  `install`), the agents Cellix knows (`agents`), and the person's own agents, the choices a
  setting can name and which file each setting is saved in (`settings`).
- The Task page is a component (`cellix_components::agent_task::View`): the timeline, the
  step's side with its plan, prompt, changed files, tests, comments and decisions, the
  context bar, where a press lands and how each side scrolls. It draws from values: the tasks
  (`cellix_wire::review::tasks`, which cellix-review works out from the log and re-exports),
  what each turn changed and how full each session's context was. The app's `TaskPage` derefs
  to it and keeps the reading: the log, git off the main thread and the agent's transcript.
  What an agent is doing (`AgentState`, `AgentEvent`) is in `cellix_wire::agent`, which
  cellix-agent re-exports.
- A state window puts the views beside the sidebar in a text terminal and above it
  in a pixel window. The rail and the keyboard use the same commands. Changes opens
  the diff and Agents lists running agents. Narrow windows keep the keyboard commands
  and give the drawer the full width. On wire 1.100 the server sends the number of
  tasks in progress at attachment and whenever it changes. Opening the list is still
  necessary to receive its rows. With an earlier server only a loaded list supplies
  the count.
- On wire 1.99 an open Outline follows one window’s focused document. The server reads
  Markdown headings, LaTeX sections including open chapters, or language server symbols.
  It keeps included paths and sends a numbered list only when the headings change or
  the subscription starts. The window follows the caret and scrolls the shared Outline
  locally. A click must match the list and scroll position shown. The server checks
  the row again before opening the file and line in the requesting window.
- The To-dos list is a component (`cellix_components::todos::View`): its rows, children under
  their parent, the fold of what's done, Give on the row under the pointer, the add control
  and where a press lands. It draws from the items (`cellix_wire::review::todos`: `Item`,
  `State`, `Priority` and the parent's state its children give it, which cellix-review
  replays from the log and re-exports). The app's `Todos` derefs to it and keeps the reading
  of `.cellix/todos.jsonl`. A program's mark (`icon_colour`, `initial`, `paint_program_mark`)
  came along into `icons`, which the dock re-exports.
  On wire 1.95 a window subscribes while the list is visible and keeps its folds and scroll
  position locally. A change replaces a range of rows in creation order. The list omits the
  descriptions and linked discussions. A checkbox names the version that reached the screen.
  Changes to children also renew their parent’s version. Pressing the same title on the
  same task still opens the current details when a child changes. Changing the task or
  adding a child requires the version shown. Clear done names only the finished
  groups in the fold the window showed. The server checks the log again before writing.
  On wire 1.96 opening a row fetches its description and discussion link. Each window keeps
  its draft. The server keeps the original fields and any conflicts the person has seen for
  that dialog. Saving merges changes to separate fields, including reassignment. Deleting a
  parent requires an answer to a displayed question and rechecks the entire group.
  On wire 1.97 Open a To-do holds the offered task versions while the person filters
  by title or number. Closing the list stops its updates even while the dialog stays
  open. A patch includes separate links for just the tasks made from comments. Open
  Discussion finds the card by file and comment number and scrolls the requesting
  window to it, including when the card is resolved.
  On wire 1.98 Give is a separate action. Choosing an owner or opening the recipient
  menu sends nothing. The server checks the recipient against both the choices that
  window saw and the ones available now. A row version covers the description and
  linked comment even when the list omits them. Giving from a dialog checks the
  original task or comment and saves the reviewed fields before dispatch. If the
  handoff fails after saving, the window closes the draft and reports the failure
  so a retry can use the saved task.
  Task descriptions share the page’s table and formula panels. The window inserts
  Markdown locally. Table source edits and diagram templates live in cellix-core
  and remain available through cellix-doc. The terminal typesets the previews.
  A window without a typesetter shows short symbol names. The client fills only
  empty bitmap references from the server, preserving locally rendered previews.
  The project picture chooser lists relative paths. Picking one in a task inserts
  a link and puts the caret in the alt text. It never uploads the file.
- Settings opens in a state window (1.37). The server sends the page open in that window as
  `Object::Settings`/`Change::Settings` (`cellix_wire::settings::Shown`: the values, what was
  found on the machine, the person's agents, shortcuts and layouts, an install under way),
  whole as it changes and `Gone(SETTINGS)` once it's put away; each window has its own page,
  as each view has. The window draws it where the files stand, alone on its tab row, with the
  page's own component. Where it stands on the page (a section, a scope, the filter) is the
  window's: `SettingsPage::navigate`, which the frame route's presses use too. A press that
  changes something goes back as `Action::Settings(Press)` on `SETTINGS`, and the server does
  what the same press does in its own window. `opened` counts the times the app opened it at a
  place (Desktop's gear), so the window goes there and keeps its own place otherwise. Open
  Settings is a palette command a state window sends to the shell (`commands::on_window`).
- A press acts on what was painted (#134). Some Settings presses name a row by its place in a
  list another window can change: a saved layout's Default, Rename and Delete, Default agent's
  choice of the person's runners, Your agents' Edit and Remove, Add as for a runner found, and
  a language server's Install and Copy Command. Since 1.43 the window sends, in `Act.revision`,
  the revision of that list as it painted it (`Shown::revision`, one per `List`, FNV-1a of the
  rows' identities, so a change to another list or setting refuses nothing). The server checks
  it against the list the press acts on, not its page, which can be older: the layout library
  on disk, the person's runners, the servers the machine has (`App::rows_as_painted`). A
  mismatch does nothing, takes the lists again so the window draws them, and says so in the
  row's words ("The layouts changed since they were drawn, so nothing was done. Choose
  again.": another window, an agent or the app itself, as an install ending, may have changed
  it, and which can't be told).
  Neither end sends or takes such a press with a peer from before 1.43, and each says what to
  do rather than leave a dead button: a newer window on an older workspace, restart the
  workspace; an older window, update Cellix where it runs. The frame route checks the same way
  against the lists its page last drew (`SettingsPage::paint_rows`). Shortcuts name a command
  of the fixed list, which never moves. A layout's Delete, which can't be undone, asks first,
  naming it, and the answer deletes it by its name (`Choice::DeleteLayout`).
- Nothing that acts on a file gets through unless that file's pane is drawn (#134). Settings,
  Compass and Review take the panes' place, and `Window::file()` is the document in front only
  while none of them does: keys, clicks, the palette, Find, suggestions, input that waited for
  lines and answers that come late all ask it. Ctrl+W there closes the page, not the file.
- **What a window may do follows what that window last showed (#134).** The server holds the same
  rule on its own, whatever a window sends. `Core::take`, which every message passes, and
  `Core::state_for`, which makes each batch, have the App stand for the window
  (`App::stand_for`) with what its link says of it (`Link::behalf`). `file_hidden()`, Undo,
  Review's command, a paste or drop and a language server's late answer all read that, never
  the App's own pages or another window's. There's one record of what a window shows (`Shows`):
  each batch notes the pages it carries, and a page changes there only as the window applies that
  batch, or as the window says it closed the page itself. A snapshot adds to what's on its way
  and never clears it, and how many batches may be on their way (`Link::acked`) is a separate
  number. Desktop opens and closes Compass by its summary, ahead of the batch after it. One sent as open
  counts as shown from its sending till the window has applied the batch after the summary that
  closes it, or says it closed the page itself (`Action::Close` on `COMPASS`, 1.49): Show Compass
  from outside the window is only a request. Desktop's window follows only what a summary says
  anew, so one on its way as the person closes the page doesn't bring it back, and over a new
  link it follows the server again. Asked for again since the window closed it itself, it's told
  first that the page went, so one press opens it. Desktop's own Compass page reads it as closed
  from the press on its × (`CellixView::closed_compass`), so the two words read by polls of their
  own don't put away the page asked for meanwhile. It stops a picture, a path or a drop behind a page itself.
  What was typed before a page reached the window lands, and what was sent from under one that
  is going is refused. A paste or drop refused says so and keeps no copy. Raw input is refused
  while a page only frame windows show is up, naming the page, since it would act on that page:
  this goes once raw input has the window's own scope. Undo in a state window
  is of its file, never a frame Review's discarded hunk or the comments' last action.
  `Action::Discard` throws a changed file away only as the answer to the question put to that
  window about that file at that revision; with nothing unsaved it closes, as Close does.
- **A state window's commands go through one table (#134).** `commands::runs` says what each acts
  on: what that window shows, a file it names at a revision, or the workspace. The rest is
  refused in words: what the window does itself or can't yet, and what settles something only
  another window may show, as an agent's proposal, a plan or an agent's work. The table has no
  arm for the rest, so a new command doesn't build without its place. `App::run_here` reads it for
  a state window's title, shortcut, raw key or menu alike, and `App::state_command` for its acts.
  Close Tab closes the page in front in that window before any file. A command that opens a page,
  a list or a picker only frames can draw is refused too (Open Folder,
  List Agents, a project's Compass by name), till that has a page on this route: it would be up
  with nothing to show or close it. The Review the frame windows share, and a proposal waiting in
  it, is never put away for a state window (`App::clear_review`), and nor are the App's Compass,
  setup and Task pages, with what's typed into them, as that window opens or closes a file. What refuses a window's own act
  (`App::refuse`) is said in that window alone: the bar the frame windows share keeps its words.
- **Wire 1.54 lets a state window decide a proposed hunk (#134, #441).** Accept and
  Reject identify a header in a particular revision. The server changes that revision
  when another proposal takes the same place, even if the bytes match. It returns
  the chosen text to the waiting program once every hunk has a decision. A proposal
  never stages an edit. Both Review layouts wrap long lines and preserve the original
  line number for comments. In a state window the person must see every wrapped part
  of the change before answering. A resize keeps complete rows and starts partial rows
  again because the same screen line can now show different text.
- **Wire 1.53 adds Discard and Undo to state Review (#134).** Discard checks the same
  rows and timing as Keep. The server asks only that window for confirmation. The window
  keeps its draft until Enter and Esc cancels. Where there is no agent to hear a reason,
  type `discard` to confirm. An answer names one question on the same diff. A changed
  file invalidates the question. Undo names the discard that window saw. The server
  keeps the original file and withdraws any feedback only after restoring it safely.
- **Wire 1.52 lets a state window keep a change (#134).** A press names the page,
  its revision and the header row. The window counts a row after all its lines have appeared
  in an uncovered, focused window. It lights Keep once the whole change has been shown and
  the button has stood in that position for 300 ms. The server checks that the window was
  sent those rows, that Review is in front and that the file, comparison and index still
  match. It uses the same staging rules as the frame route. An older server gets no press.
- **Wire 1.51 adds file navigation to Review (#434).** A state window receives the ordered
  file names and status alongside the selected diff. The file list scrolls separately from the
  cards. Either half of the title steps through the files, including where the list won't fit.
  A choice names a page, a list revision and a row. The server checks all three against that
  window's current comparison, then loads the file by its original name. Proposals stay on the
  file awaiting an answer. Earlier windows continue to receive one file at a time.
- **Wire 1.50 gives each state window its own Project setup and Manage harness page (#269).**
  The window keeps the caret, unsent edits and scroll position. It sends its answers with
  the control it pressed and the revision it drew. The server checks that the same page
  still offers that control, keeps launch and approval handles, and checks menu choices
  against the agents still available. A scan's proposal goes to the window running it.
  An offer from a terminal follows the last window to use a program. An existing draft
  there stays put until the person closes it. Earlier peers continue to refuse setup.
- **Wire 1.49: Review's page (#134).** Review is each state window's own: opening it never
  toggles and answers no proposal, and Esc, its tab's ×, Ctrl+W or opening a file from the tree
  closes it there alone. Leaving a proposal is to be an act of its own that names the proposal.
  Review requires wire 1.49 on both sides. A name the server cannot represent exactly is
  only for display. It offers no actions and the server skips the index read for that path.
  A snapshot starts every page again, with no row, range or anchor kept, and a `Fill` names the
  snapshot it follows (`Fill.reset`): one from before is dropped, inside a snapshot too.
  A window holds one file's page, so its end words speak for that file only. A Review with
  nothing to show has a head that names no file but says what it's compared with. Both routes draw
  it as a clear row, "No changes to review" in bold and a quiet line by that, "Edits since the last
  commit show up here" or a turn by its name (`View::draw_nothing`), under what stays above the
  cards, as Undo for the last discard.
  The title row always says what the diff is compared with, beside the file, whose long path
  gives way first, both cut in whole letters by the columns they draw. The page is drawn by the client's own
  measure (`state::Client::draw`), and its tab has the one × and the line that says it's in front. Only the working tree's hunks offer Keep and Discard, a proposal's Accept
  and Reject, and the rest none (`review::Offers`), a basis this side doesn't know among them.
  Rows share the batch's byte budget with the documents' lines, a watch is sent nothing outside
  its ranges, and a side of a line over 64 KiB is cut after words that say its length.
  A row's colours follow it (`Change::DiffColours`), each side's by its own file's highlighting and
  by byte within the text sent: once for each row looked at, again as they change, after a
  snapshot, which carries none, and for a row asked for again. A side is sent 2048 runs at most.
  Each run counts against the batch by the most it can take on the wire (`RUN_BYTES`), and after
  an `Invalidate` none go before the window has watched again. Review starts at 1.49. Cellix 0.41.8 uses
  1.47 and upload support arrived at 1.48.
- What stays open after a press, a menu, a question or a prompt, names what it was opened on by
  what it is, never by its place in a list that can change meanwhile (frame route, #134): a
  file's tab by its editor (`menu::TabOf`), a side pane's tab by its session's number
  (`menu::SessionOf`), a reply by its place, author, time and words (`threads::ReplyOf`),
  Remove Agent's answer and Rename Layout's new name by the name asked about. Once that's gone
  it does nothing and says so ("That tab was closed meanwhile, so nothing was done."). A
  spelling or language-server fix carries the document's revision it was offered at, as its
  places are that revision's: an edit since, an agent's reloaded, does nothing ("The file
  changed since the menu opened, so nothing was done. Open the menu again."). A reply being
  edited that went meanwhile isn't saved, and its words stay in the box.
- A state window's shortcuts are its view's key bindings (1.38). The server sends them in the
  shell (`Shell::keybindings`, ordered so they encode the same each time): the view's
  `settings.keybindings`, which Desktop's keyboard replaces (`WireCommand::Keyboard`, as on
  frames), so what the person set or imported reaches the window that way, wherever it's drawn.
  The window reads a Ctrl, Command, Alt or function key through `keys::Bindings::command` over
  `cellix_wire::key_event`, as the frame App does: the person's keys first, then cellix-input's
  defaults unless replaced, Command read as Ctrl. What a key is bound to it does itself (the
  palette, Find, Complete, Save, Close, Copy, a numbered tab) or runs as the palette runs it
  (`run_command`, the palette's own list); a command it doesn't list leaves the key as it was.
  The palette shows the person's keys beside their commands.
- The workspace's problems reach a state window in its shell (1.42, #153): `Shell::problems`,
  the errors and the rest, counted from `all_problems` as the frame route's status bar counts
  them, so its foot can say what the frame route's says. The bell and Quit need nothing more on
  the wire: every client is sent the `Summary`, whose inbox gives the bell its count and colour
  (`inbox::count`, `bell_colour`) and whose `quit` says where a quit asked with
  `WireCommand::RequestQuit` has got to, as on frames.
- F8 and Shift+F8 (1.59) walk distinct diagnostic lines in the focused file.
  A state window asks for the next stop from its own caret. Repeated presses
  count from the first stop until the answer arrives. The server sends only
  that line and message. A change of pane, revision or caret cancels the jump.
- Go to Definition (1.60) sends the focused pane's byte position and document
  revision. The language server chooses UTF-16 or UTF-32 at initialization.
  The requesting window resolves the returned column against the destination
  line once it arrives. Moving away cancels the jump before a late answer
  can change the active tab.
- Find in Project (1.61) shares the panel and its hit testing with frames.
  Each window keeps its query, replacement and folded groups. Its server runs
  one scan at a time and retains only the latest pending query. Replies name
  the action and use workspace-relative paths. The panel says when the 512 KiB
  search budget or 5,000-hit limit cuts results short. Selecting a result
  checks the exact line in the open document. Replace All is an explicit
  action and follows the same dirty-file and read-only rules as on frames.
  A resync may repeat a search and never repeats a replacement.
- Multiple selections (1.62) start with a selection in a specific revision.
  Ctrl+D, Select All Occurrences and Add Cursor work across unwatched lines.
  Each step names the preceding action from that connection, so fast typing
  keeps its order. Changes from another writer invalidate the whole selection.
  Each edit is one undo step. The server sends the primary index and sorted
  ranges. The pane draws secondary cursors in cells and shows their count.
  A window may have up to 10,000 selections with up to 8 MiB of input across
  them per edit.
- Track Changes (1.63) belongs to the writing document. Each window sees
  its current suggestion count. The window uses the same ordered caret
  actions to type, cut, step between changes and accept or reject them.
  A change of tracking mode invalidates queued selections. Plain edits
  cannot bypass tracking, including edits from older windows. Source panes
  show the saved markup. A page stays a page: its window writes the
  suggestions with the editor's own code and sends them as `Marked` (1.107),
  the one edit taken while tracking is on. At the boundary between two changes, the caret
  points to the one beginning there.
- Comments (1.64) start with a snapshot of the project's threads. Each
  connection numbers each changed thread body. When only a passage moves,
  its anchor travels alone and the thread keeps its number. A gap in the
  sequence or an inconsistent update requires a fresh snapshot. Each window
  can filter the same list by the file it has in front. Show Comments
  shares the side tab strip with terminals and Ports. Sorting, folding and
  selecting a card only affect the current window. Following a quote asks
  for its lines, including a rewrapped passage outside the visible range.
  On narrow screens the selected card expands in place. On 1.65 a press
  on a web link, Resolve or Reopen names the thread revision. The server
  checks the sent and current text before acting.
  Since 1.66, a reply or edit stays in the window until the person submits
  it. The server checks the original card, the identity of each reply and
  whether the words can still be edited. A reply to a remote comment stays
  a local draft. Only an explicit success for this submission clears the
  editor, and only if the words and category still match. Reconnecting
  leaves the draft available to copy and never resends it.
  On 1.67 the window can copy a card or ask to delete it or a reply.
  The delete question belongs to that connection. Enter cancels by
  default. Delete waits for 300 ms of visibility and rechecks the card.
  The shared comment history names the window that made each change.
  Only that window can undo the latest action through its notice or
  shortcut. An intervening edit invalidates the previous notice.
  On 1.68 Send to Agent and Check My Review name the program the window
  showed, including its launch number. The server checks the recipient
  and the comments again before delivery. A newly opened agent gets the
  requesting window's terminal size and the selected words once it settles.
  If the thread changes during startup or the agent has an unfinished
  prompt, delivery stops and the words stay queued. Check My Review
  includes only the eligible comments on the selected document.
  On 1.69 the same card controls run Validate and Polish for the
  reviewer’s own comments and replies. The agent sees a reply in its
  thread. Validate can check posted words. Polish requires an editable
  draft and changes it only on Use This. For a batch, the window sends
  the eligible card IDs in its own filtered order. The server checks
  the list against the revision shown, runs at most two of that batch
  at once and skips queued words since edited. Stop names the batch
  the person saw and lets checks already running finish.
  On 1.70 AttachPictures returns paths relative to the project. Its reply
  belongs to this opening of the draft, its text revision and its selection.
  A split drop advances only uploads at that selection. Enter waits for
  the picture to arrive and a later press submits the comment. A terminal
  can paste a quoted file path. If it names no picture, the text stays
  literal. Copies under `.cellix/pasted` can reuse a previous file only
  when the bytes match.
  On 1.71 a Comments pane requests up to 24 project pictures by name.
  An unsent draft contributes only names returned by AttachPictures. The
  server checks the resolved paths, decodes thumbnails off the event loop
  and sends pixels before the update that names them. A replacement file
  updates the preview. Text terminals keep the filename. A web link after
  a picture is checked against the original words, even when the picture
  has replaced its name on the card.
  On 1.72 opening a picture replaces that window's thumbnail request
  with one for a larger image. The name and size also work on text
  terminals. The workspace bar stays visible. Close and Escape return
  to the cards and resume their original subscription. A late reply
  cannot reopen the viewer or replace a more recent choice.
  On 1.73 From This Project lists up to 4,096 pictures or 512 KiB of
  names from the Quick Open walk. The window filters those names locally.
  Selection rechecks the resolved path inside the project. Paste from
  Clipboard asks the focused client for a picture after a press. It checks
  the draft and selection before uploading and again on arrival.
  On 1.74 Resolve addressed acts on the exact group listed for this
  document and category. A new reply invalidates the batch. One Undo
  in that window restores the cards and their queued notes together.
  Not Done starts a local reply that waits for the reviewer to send it.
  On 1.75 Keep and Dismiss identify the exact suggested comment on
  screen. Keep makes it the reviewer's own. Dismiss resolves it without
  sending it. Only the deciding window can undo the action.
  On 1.76 Accept Rewrite and Apply as Suggestion name the file revision
  and the card version. Both replace the complete quote and put the
  typing point after the new words in that window. Accept resolves the
  comment. Apply leaves the marked change for review. Not This replies
  to the version shown and leaves the document alone.
  Each unwrapped editor remembers the horizontal offset in cells for each
  file. The caret and mouse use the same positions as the rendered graphemes.
  A wide glyph across the left edge leaves a space beside the first whole glyph.
  On 1.77 Comments shows the number of suggestions in the document even
  with tracking off. Next moves only this window's caret. Accept All and
  Reject All use the revision on display and make one undoable edit.
  The window keeps selections on cards by row and letter while the same
  words occupy those rows. Double-click selects a word, triple-click the
  line and Shift extends the selection. A right click offers the selected
  words, comment, full quote and any link or picture under the pointer.
  Copying here never cuts text from the file behind the cards.
  The terminal supplies its Markdown page renderer on each connection.
  Drawing, selecting and copying share its layout. Copy Comment keeps the
  original Markdown. A client without a page renderer shows the source.
  On 1.78 Make a To-do opens a local draft with the comment’s first line
  and a quote. Add checks the comment again and, for an agent owner, the
  open tab’s serial and label. Assigning an owner sends no message. The
  server supplies the link from the comment it checked and confirms the
  write explicitly. A reconnect keeps the words for copying and never
  repeats a save that may already have reached the log.
  On 1.79 Add Comment from the palette, Alt+C or the file menu opens a
  draft in this window on the selection or the line under the caret.
  Saving names the file, watched revision, byte range and quoted words.
  The server checks all four, derives the occurrence and surrounding
  words itself and saves remote comments as local drafts. A changed
  document leaves the draft available for copying.
- A one-line text box (`palette::Input`, drawn by `input` and pressed by `input_press`), the
  floating bar a Find bar or prompt stands in (`palette::raised_bar`) and a section's heading
  (`sidebar::section_heading`) are components too, so a state window's surfaces draw them as
  the frame route does.
- The palette is one component on both routes (`cellix_components::palette`): where it stands,
  its field, each row drawn from its `Parts`, the thumb, where a press lands, how what's typed
  is scored and picked out, and how the pick steps over headings. What a palette lists stays
  with whoever keeps the list: a frame window's Quick Open, symbols, folders and commands, and
  a state window's commands. A state window opens it with Ctrl+Shift+P or F1, and while it's
  open the palette takes every key and press, under the question. A command picked goes as
  `Action::Command` by its id to the file in front. Select All and the next or previous tab
  are the window's own and send nothing. A state window lists only the commands whose work it
  can show: those that edit or save the file in front, those it does itself, and those that
  work on the workspace (`commands::on_workspace`: the agents and the terminal, whose programs
  its side pane shows). Those go to the shell, which runs them with or without a file open:
  sent to the file in front, an empty window had nowhere to send Open Codex. The rest open
  surfaces of the server's own view, or act on its process, as Quit would. It can't know what
  the server can run now, so it lists those commands whether or not the file takes them, and
  the server's refusal is said on the status row. The commands picked lately are the window's
  own. `state_palette_tests` checks both routes side by side.
  A press answers with the button drawn under it and nothing else. Where a row can't hold
  all its buttons, the leftmost that aren't the safe answer (Cancel, Keep control, OK, or
  Don't allow where a site asks) go until it can, so none ever overlap. Keys pick only among
  the buttons shown, and Enter on a pick left out answers with the safe one. With no safe
  answer known, a row too narrow shows no button at all.
- Every client takes the state route through one `state::Client` (replica, window, and the
  messages they answer with): the terminal window, Desktop's `CellixView` (#111), and the
  tests' state client. Both windows offer state unless `CELLIX_STATE=off` (step 6, 0.42);
  once the server starts the route they draw the `Window`, send it the person's
  keys, mouse and pasted text, and connect again on frames after a second unreadable
  snapshot. Desktop draws the window into a grid at its own cell size with its own font
  measure (`FontMeasure` for the family and cell it paints with), and `grid_paint` paints
  that grid as it paints a frame, so a held line scrolled to or a typed letter is on screen
  in the next egui frame, with nothing asked of the server on the way. A reconnect keeps the
  last grid shown, stale, until the new link draws. A program's pictures come as the frame
  route's bitmaps: both windows put the pixels they hold into the drawn grid by id
  (`Held::fill`), and Desktop draws again when a bitmap comes or is let go of. The pointer's shape
  is the window's (`Client::pointer`), read after each input it takes, since the server never
  hears a state window's moves.
- A program's screen travels as rows of runs of one look (`state::program`), with colours as
  the program named them, so the window's theme decides what they look like.
  `cellix_components::terminal::draw_rows` is the one painter of terminal rows; the frame
  route draws its panes through it too, from `Session::shown_rows`. The program object
  (wire 1.17) is in the plan's §8.
- A window draws in its own `theme`, which its client sets from the person's appearance,
  and with the client's measure, lent for each draw and input as a `Look` (theme and
  measure) rather than kept: a font measure keeps caches that can't cross threads, and a
  window may live on another. Every part draws through the `Look` it's handed.
- **Wire 1.16: folders, questions, commands by id.** All of a workspace's object ids come
  from one space (`editor::next_object`). The `Shell` also carries each tab's remote and
  incomplete marks, the folder's name and the branch. A window asks for a folder's entries
  by watching its id (the root is `TREE`), an id that names one life of the folder: one gone
  from the disk or its parent's names keeps its id retired, and one made at that path
  again is a new folder, so a `Gone` is final; the server lists it on that first watch, then
  every 2 s on a thread of its own, never on the loop, and keeps no listing no window
  watches. What changed goes as `Entries` (names set and removed, against the revision the
  window has) from a journal of 16 steps per folder, past which the whole `Folder` goes
  again. Entries are sorted folders first, then by name; a replica refuses a batch whose
  folder breaks that order. The question the workspace is asking (`Confirm`) is a
  `Question` object every window gets, under an id the workspace gives each question as
  it's asked (the same words asked again are a new question): answering it is an `Act` on
  that id. Every answer, a frame window's key or click as much as a state window's, goes
  through `App::answer` (`app/answers.rs`): it runs under the view that asked, with the
  file the question was about in front of it for that moment, and a choice that throws work
  away asks again where that work changed since it was asked (Quit's Don't Save: the whole
  set of unsaved files and their revisions). A question asked again says so in its own
  words ("This changed since you were asked."), and a frame window's key or click answers
  it only once that window has been shown it: a window the process draws itself once it's
  drawn, a server's window once it acknowledges the frame that showed it. So a second n
  never answers a question its sender didn't see, in one input or across server steps. Once it's answered or changed every
  window is told `Gone`. A command goes as its stable id (`commands::IDS`, snake
  case of its name, never reused) to the document it acts on: the acting view's pane shows
  that document for that moment only, the command runs where the palette could run it, and
  the pane goes back (`App::in_front`, as for an answer: closing a document shown only for
  that moment takes no pane with it, so a split keeps both its panes); one sent at a revision the document has moved past is refused, so a
  queued undo never undoes another writer's edit. The shell (`SHELL`) takes no command yet: each comes with the
  surface that sends it, tested. `Discard` closes a document without saving, after the
  window's own Save / Don't Save dialog, at the revision the window decided at and no
  later. A peer older than 1.16 is sent none of these kinds, and its 1.16 actions are
  refused.
- A watched program's lines are numbered, and each keeps its number as it scrolls into
  history (`Session::numbering`, `Session::row`), so a window keeps what it holds by number.
  The count is exact, from the history's growth with its limit raised by `COUNT_ROOM` while
  counted, never from content or the display offset; what can't be followed starts a new
  epoch. Every flush of the parser is counted, a synchronized update's end by time or by a
  picture as much as `advance`, and a clear or switch of screen is looked for across read
  boundaries and in text an update holds, which starts the epoch once it's flushed.
- A state window's batches carry at most `BATCH_TEXT_MOST` (8 MiB) of lines; what a watch asks
  for past that goes in the batches after, as the client applies them, and a new watch keeps
  only what's still owed inside its lines. A copy asks for its selection's lines and lets go
  of them once copied or given up. A single line longer than a batch carries isn't sent: the
  window is told which, as a refusal not of an action (a `Reply` of serial 0), and drops what
  waited for it; typing there again asks again and is refused again. From 1.30 the refusal
  names its document, the watch's generation and the lines (`Reply::refused`). Only what
  waited for those lines there is dropped, and one under an older watch drops nothing.
  From a server before 1.30 every wait is dropped, and the window says so. From 1.30 a
  `Question` also says which answer Enter gives until the pick moves (`default`) and which
  Esc gives (`cancel`), as the frame route's dialog does.
- A state window's input that waits for lines waits for them in one pane's document: if that
  document closes or leaves the pane first, what waited is dropped and said, never put into
  the document in front after it. The wait is for both ends of the selection, which are
  watched and kept inside the document, each with the line either side: the empty line after
  a last line end is known only from the line before it. A move that measures a line not
  here yet (End, Right, Left over a line end, Up or Down to it) waits for it as typing does,
  with what's typed after it behind it; Home measures none, and Up or Down only the line it
  lands on, so a refused line can still be left. A document whose head hasn't come isn't edited or
  selected as an empty one; Select All is of the revision it was made at, and once the
  document moves on the selection is what it highlights.
- **Wire 1.30: programs.** The `Shell` lists the side pane's programs (`ProgramTab`: what
  each tab is drawn from, its mark, agent and context). A program is an object with an id
  from the same space (`Session::object`); a window watches it and is sent its `Head` (size,
  numbering, cursor, title, bells, modes it draws by) and its lines as `program::Row`s, each
  by its number (see the numbering above). The screen always goes; history only as a watch's
  ranges ask. Per window the server keeps a hash of each line it sent and sends a line again
  only when its content differs, comparing every line the window holds, not only the
  screen's. The window holds exactly the screen and what it watches, which is what the
  server compares; a new epoch drops all of it. A program no window watches is not numbered
  and sends nothing. A window's `Key`, `Paste`, `Mouse` and `Focus` go to the program as the
  frame route's would (`App::state_program_act`). Sizing follows the frame route's rule that
  the window that acted last sizes the programs: a state window that types, pastes or presses
  in one becomes it (`Views::programs_by`), giving each program the size its area last asked
  with `Resize`, and no frame view fits the pane meanwhile; a frame window's key or press
  takes it back. A window's `Find` is answered in its next batch with a `Found` of every
  match in the program's history and screen, by line number and with the epoch it was found
  in, so a match from an older numbering is never marked; the window steps through them
  itself. What a program copies through the terminal's clipboard (OSC 52) is kept only after
  a key or press, as on the frame route; while a state window is the one that last acted
  on a program it goes to that window as a `Copy`, otherwise to the frame view as before.
  A program's pictures (kitty graphics) go as `Pictures`, placed by line number, only to
  a window that watches it. Their bytes go once each as the frame route's `Bitmap`, ahead of
  the batch, for a picture in the window's view (its screen and the lines it keeps). They are
  held within a per-window budget, the frame route's for its link, by the same ledger
  (`ledger::Sent`): past it the one shown longest ago is let go of with `ForgetBitmaps` and
  sent again when it's shown again. A picture bigger than the whole budget isn't sent but
  placed with `withheld` saying why, and the window draws a dashed box of its size with that
  reason, so it is never dropped silently. The client fills a drawn window's pictures from
  what it holds (`Held::fill`), as it does a frame's. A
  window draws a program through its program part (`state::window::program`), in the area
  its layout gives it, on the side pane's ground, through the frame route's painter; its
  view back through history and its selection are its own, and what it's typed goes to the
  program as actions, never predicted. A
  peer older than 1.30 is told of no programs.
- **ACP conversations on wire 1.101.** A watched ACP program carries its recent messages,
  tool results, plan, status and shared draft in its head. Older peers see the program
  without these fields. A window wraps the words, renders Markdown and scrolls independently.
  It can send, queue and stop a turn through the same session that takes its checkpoint.
  To bound updates, the window receives up to 64 entries with a 24 KiB text budget and
  up to 8 KiB of draft around the caret. The session keeps the full draft. A single
  conversation on an otherwise empty first screen takes the keyboard. An agent opened
  by another window while you work leaves your keyboard focus alone.
- **ACP controls on wire 1.102.** Restart and sign-in name a watched instance.
  Only the server knows the command and authentication method identifiers. A window
  can attach the file it has open by document number and path, both checked against
  the workspace. The next message consumes the references. Another window looking
  at that conversation sees the same references and can remove them.
- **ACP permissions on wire 1.103.** A watched conversation carries the pending
  request, its revision, the choices the agent actually offers and the same logical
  lines as the frame card, including the workspace and machine. A window wraps
  these lines locally. Each required row must stand uncovered before Allow lights,
  then the button must stand in place. A new request or a different wrapping starts
  the reading over. Deny can still be pressed with rows unread.
  The window reports the number of logical lines read and the time the button stood.
  The server checks the watched request against the live tool call, instance,
  offered choice, required count and elapsed time. The server relies on the
  client for actual presentation, as it does for other window confirmations.
  Above 2,048 lines or 48 KiB of text it sends a warning and omits the grant
  choices. Older clients receive no permission field.
- **ACP edit review on wire 1.104.** A watched conversation can include previews
  of up to sixteen actual writes beside the entries that made them. The server
  budgets another 24 KiB for these previews and assigns each write a unique ID.
  Keep and Discard require a button presented uncovered in the same position.
  The server checks its own clock and the watched, still undecided write again.
  Discard uses the same checks for unsaved buffers and subsequent disk changes
  as a frame window. Earlier clients receive no edit controls.
- **ACP checkpoint waits on wire 1.105.** After a checkpoint stalls the
  server offers to send that one prompt without it. The offer replaces the
  attachment controls while Stop stays in place. The server verifies the
  watched offer, elapsed time and live prompt before giving up its checkpoint.
  Earlier windows can still stop the prompt.
- **Explorer drops on wire 1.106.** A drag remembers the workspace name
  pressed in the tree. A change to the grid or cell size cancels the drag.
  The window names the agent tab or body under the pointer on release.
  The server resolves the file within the workspace and replies after the
  agent takes the name. An ACP draft keeps control characters in names.
  A terminal refuses those names. Earlier servers still open a clicked file.
- **Room for permissions.** A state window can maximize an ACP pane and
  restore its previous width. Where even a single command row cannot fit,
  the status line explains how to make room. It offers the pane only where
  its extra width would show a row, since maximizing adds no height there,
  and otherwise asks for a taller window. Pressing the hint may enlarge
  the pane but can never answer. A tip covering a request stops its read
  timer just like any other overlay.
- **Panes side by side.** A state window splits its own editor: the panes, which
  has the keyboard, and what's maximized are the window's, and nothing of them goes
  over the wire. A window with no room for two shows the one with the keyboard and
  keeps the other. A maximized file or side pane gives the window back when what was
  asked for stands behind it, and the status row says what it hides, as on frames.
  Dragging a tab, to reorder or to split, isn't on the state route yet.
- **A file an agent opens (wire 1.107).** The server names the file and its line to
  each state window once, and the window brings it to the front: from behind a page
  or a maximized pane, with the keyboard left where it was. A plan isn't brought. It waits
  behind Review Plan. What an agent points at in the file is shown by its line and
  isn't selected yet.
- **A file's path and indentation.** The row under the tabs says where the file in front is,
  where a window has 16 rows or more, isn't compact and shows no page of the app's own; a
  remote doc's strip has that row instead. A tab character goes to its file's next stop and a
  line stands down each level of indentation, both by the size the server says
  (`Facts::indent`). With the sidebar away, or something maximized, the views keep their
  columns, so there's always a way to bring it back.
- **Picking from the + menu.** The server builds the list again and minds only the row picked:
  another row that changed meanwhile, as New Worktree does once git has looked at the folder,
  doesn't refuse it.
- **The status row's message.** A message goes before the caret's place and the
  file's facts, and ends in "…" where it still has no room, as on frames.
- **Machine on wire 1.107.** The state window opens the same layer as a
  frame from its command or the memory sign. Its server shares a reader
  among the terminals watching Machine. Each window gets the latest complete
  reading, up to 4,096 rows and 384 KiB, or a reason it cannot be shown.
  The window owns the chart, order, folds, scroll and question. A press
  names a session or job in the reading the terminal presented. Only the
  asking connection may answer. A press that crossed one new reading on its
  way counts: the server compares the row pressed, in both, not the whole
  page. A press two readings old is refused. The server checks the job's owner, process
  number, start time and original offer again before the usual Stop checks.
  A stop already confirmed reports to that window even after it leaves the
  page. Older clients keep their reader.
- **Source Control and History on wire 1.107.** A window watches one complete
  list of changes. Stashes, History and expanded files use the space left
  within 4,096 rows and 384 KiB. If the changes alone exceed either limit,
  the window shows a warning and can still open Review. It lists all
  conflicts if they fit, or once clear, the complete staged set if it fits.
  An operation can be abandoned after a recheck. Finishing from this view
  requires the listed index, even when empty, and never stages unseen files.
  If that index is too large to display, the operation shows the staged file
  count and points to Review. Ordinary Commit still requires every staged row.
  Commit All always requires the complete list. Each press
  names a row in the revision presented. The server keeps Git's original
  paths and checks the target again. The window owns the commit message,
  scroll position and folds. Each confirmation belongs to the window that
  asked. Conflict cards use complete blocks of the document's held lines.
  A choice names the document revision and starting line and makes one undo
  step. The Git badge counts changed files up to 99 even with the panel
  closed. Earlier state windows still open Review from the Git icon.
- **Wire 1.31: colours.** A document's code is coloured by the server's highlighter, the
  frame route's: after a batch's text of a document, a `Colours` change gives lines the
  window watches and holds their runs (`Run`: bytes of the line and a `Token`), at the
  revision they were read at. A window keeps colours only of lines it holds: it takes none
  of a line it doesn't, and they go with the text it lets go. Across a splice it moves them
  with their lines: those of the lines the splice touched go, those after it move by the
  lines it added or took away, and where the splice isn't in what it holds, each held line
  is wholly before or after it by bytes, as its chunk is. So the server, which knows what it
  sent, knows what the window keeps: per window and document it keeps a hash of each line's
  runs, moves that record across a revision made by one splice by the same rule (several
  splices, a snapshot or an invalidate start it again), lets go of lines a watch no longer
  covers or asks for again, and sends only lines whose runs differ from what the window
  holds: after a letter typed, that line. A small file is highlighted as the batch is made;
  a bigger one is asked of the editor's worker; a large one, past the whole-file limit, a
  window of its text at a time around the lines watched, as the frame route colours it, each
  line sent once the window holding it is read. A file no highlighter reads is sent none.
  The window draws colours in its own theme (`token_colour`, the frame route's mapping of
  tokens to theme colours); an unknown token is drawn as text. A peer older than 1.31 is
  sent none.
- **The side pane.** A state window shows the workspace's programs (the shell's
  `programs`) in a side pane of its own (`state::window::side`), at its right, as the
  frame route's dock: its width is the frame route's (46% of the window, at least 40
  columns, leaving the editor 44; dragged, at least 24 each side), taken off the window's
  right before the editor's area is laid out or split, and the status row runs under both.
  It opens when a program is first listed, shows the one in front of its tab strip (the
  shared `tabs` strip, with a program's icon as the tab's mark) and only that one is
  watched, at the size of the pane's body; the others are let go. A press in it gives it the
  keyboard: keys and pastes then go to the program and the editor's caret is drawn
  unfocused. Ctrl+J, as on the frame route, brings the pane with the keyboard or puts it
  away; with no program it asks the server for a terminal (the `toggle_terminal` command, on
  the file in front). The line between them drags. Below the compact width (70 columns) the
  pane takes the whole window while it has the keyboard, and gives it back when it hasn't.
  A question over the window comes first: it takes keys and presses before the pane.
- **The top right.** Comments and Terminal stand at the end of the files' tab row, or on the
  side pane's before its own button while it's open; the tabs end before them, and they go
  where a tab would have no room. The sidebar's button stands before the files' tabs. What
  each does is said by one tip (`tip`), a row high, 8 px clear of the lines round it.
- **A path too long for its row** gives up folders in its middle, on both routes: the first
  folder, "…", as many of the last as fit, then the file's name.
- **The editor pane's marks.** As the frame route's editor draws them: the caret's line, while
  the pane has the keyboard, on the theme's current-line ground across the whole pane, under
  the scrollbar too, with its number emphasised; and, for a file longer than the pane, a
  scrollbar thumb in the pane's last column, as long against it as the pane is to the file.
  The code stops a column short of that column, so it never meets the thumb or the line or
  edge beside the pane. Painted, the thumb stands a quarter row inside its ends, at the left
  of its column, clear of the pane's right.
- **Sheets on the frame.** On pictures, as the frame route's sheets: the editor (its tabs and
  panes) and the side pane are each a rounded sheet (radius 28, the sheet's line
  `theme.border`) on the window's frame (`theme.activity`), which the tree and the status row
  stand on. Nothing moves for them: they are drawn round the layout's areas, so the status
  row, `Chrome.room` and what stands on them stay as they were. The line between editor and
  side pane is the frame, the side sheet starting half way into it, a gap as the frame
  route's. The side pane's program stands a column clear of the window's edge as well as of
  its line. On cells there are no sheets: the line between them stays a hairline.
- **The pointer.** A state window takes the pointer's moves itself, so it says the pointer's
  shape (`state::Client::pointer`), as a frame window's server sends `ServerMsg::Pointer`,
  by the frame route's rules (`App::pointer`): a bar over the editor's text and a program's,
  a hand over the tab rows and the tree, the two-way arrow on the side pane's line and while
  it's dragged, and the arrow over a scrollbar, elsewhere and under a question or the
  palette. Clients read it after each input: the terminal client sets it by OSC 22 as it does
  a frame's, and Desktop sets its cursor.
- **The scrollbar.** A press on a pane's scrollbar column brings the line that row of the
  track stands for to the middle of the pane, as far as the file goes, and the drag that
  follows is the scrollbar's until the button comes up, as the frame route's editor scrolls
  (`Editor::scroll_to_row`); the caret stays. It moves the view only: the lines there are
  asked for as the wheel's are, a jump past all asked asking a screen either side.
- **Double and triple presses.** A second press on a pane's text within 400 ms, on the same
  row and within a column of the first, selects the word there and a third the line with its
  end, as the frame route's editor does (`App::count_click`); a fourth is a press again, and
  Shift keeps extending. A word is `cellix_core::is_word`'s, the rule the editor uses. Where
  the line isn't held yet, the press only places the caret.
- **Enter keeps the indent.** Enter in a pane puts in the line's indent after the line end,
  a level more (Tab's four spaces) after an opening bracket, and between a pair the closing
  one on a line of its own with the caret in the line between, as the frame route's
  `Editor::newline` does. The edit is one `Action::Edit`, shown at once like any typing; only
  where the caret goes differs. The window doesn't read `.editorconfig`: the level is Tab's.
- **Brackets and quotes pair as they're typed.** A bracket or quote typed in a pane is
  closed, wraps a selection (which stays selected inside), and a closing one typed where the
  same one stands steps over it, sending nothing; Backspace between an empty pair takes both.
  Beside a word a quote is an apostrophe and a bracket only itself, as `Editor::type_char`
  has it. A wrap whose selection's middle isn't held types over it, as before pairs, rather
  than wait for lines it would only put back. In a file a frame opens as a page (prose, a
  paper, a table: `cellix_core::PAGE_EXTENSIONS`, the list `rendered::Dialect::of` keeps to)
  each is typed as itself, as `type_char` pairs only off a page: a paper's `\ref{` stays open
  while its labels are offered and after one is picked. The window goes by the extension
  alone; a frame also opens a page of definitions, or a large one, as code and pairs there.
- **Moves by word and to the ends.** Ctrl+Left and Ctrl+Right (Alt on a Mac's keys) go back
  over what isn't a word and then the word before, or on over what isn't and then the next
  word, a line's end being no word, so a move goes on across it, as the frame route's
  `Motion::WordLeft` and `WordRight` do; Ctrl+Home and Ctrl+End go to the document's ends.
  Shift selects as they go, and the caret is brought into view. The window holds the lines
  around its view only: Ctrl+End's last line, not held yet, ends where it ends once it comes
  (`Pane::clamp`, as Select All's), and a word move stops at a line's edge where the line
  past it isn't held, rather than wait for a line nobody asked for.
- **The foot (#153).** A state window's status row has the frame route's items, drawn and
  placed by the same code, `cellix_components::foot`: the branch and the count of problems at
  its start, from the workspace's shell (1.16, 1.42), and at its end Workspaces, Compass's
  item while anything is tracked, the bell, Settings and the button that quits, by the same
  pixels (`foot::place`), and
  on the cell tier by the same cells. The frame route's `App` draws its own with it, so the two
  can't drift: the move was checked by drawing the frame's foot before and after at three
  widths, dark and light, with a workspace that needs the person and one reconnecting, and
  every cell and paint came out the same. What the bell counts, and whether the window has
  Quit and a framed window's items, its client says (`Window::foot`), as it says the
  workspaces' chips' room. Workspaces and the bell open the bar's layer through the terminal
  client (`WorkspaceRequest::Above`, as a frame window's server asks), and Quit quits as
  Ctrl+Q does; the window says where they stand (`Window::foot_at`) and the client reads
  them as the bar's items, where a frame window's server sends `StatusItems`. Where nothing
  opens the layer, the bell says what waits first and where. Settings is the palette's Open
  Settings; the branch and the problems say they aren't in a state window yet. Desktop's
  state route sets nothing, so its foot has the branch, the problems and Compass, as before.
- **Opening what a program's output names (1.33).** A Ctrl or Cmd press on the side pane's
  program opens what its output names there, as a Ctrl+press does on frames, even in a
  program that takes the mouse. The window reads the words (`ProgramPart::named_at`) with
  the frame route's own finders, now in `cellix_components::links`: the cell's own link
  (OSC 8), then a web address, then a file and its line. A path printed past the row's edge
  is read whole: the wire marks no wrap, so a row that fills every column is taken to run
  on. It sends `Action::OpenFrom { name, line }` on the program. The server opens a web
  address as a page, as frames do, and reads a file from the program's folder, then the
  one it started in, then the workspace's (`App::state_open_from`, as `session_file`). It
  tells the window which document it opened with `Change::Opened { id, line }`, to that
  window alone, because only the server knows which file the name meant. The window puts it
  in front, once the shell lists it, with its caret on the line, a line out of view
  brought to the middle, and the keys go to it. A name that is no file is refused and said.
  With Ctrl or Cmd held the pointer is a hand over a web address or a word that looks like
  a file (a folder, a line or an ending). The window can't ask whether the file is there,
  as frames do, so the server's refusal says so instead. `Start.minor` (1.33) tells the
  window the server's minor, 0 from an older one. A window under a server before 1.33 asks
  for the file to open from the workspace's folder (`Action::Open`), without the line, and
  says it can't open links. A file the client itself names (`WireCommand::OpenFile`, as
  Desktop's Ctrl+click on `docs/plan.txt:2` in its shell panel sends) is told to the window
  the same way, `Change::Opened` with the line, so it comes to the front at the line as on
  frames; a window before 1.33 isn't told and stays where it was.
- **Opening an agent (1.49).** The server resolves a new terminal or agent launch,
  an agent row or a waiting notification to a program ID. Only the requesting window receives `Change::Opened` and gives that
  terminal the keyboard. Helpers stay under their lead. Frame windows keep their own
  preview. Older state windows get an update message.
  From 1.55, a launch command returns `Change::Launched` with its serial. While the
  terminal opens over a file, the window holds keys and paste for that command.
  It sends them in order only to the matching, focused, running program. A failed
  launch, an older peer or a change of destination drops that input. Keys and
  paste can reach a confirmed program before its first picture. A paste stays
  one paste even when it contains line breaks.
- **Ports (1.57).** Show Ports opens a side tab in the requesting window.
  The workspace shares the same listener observations with the frame route.
  Each window sees only its own forwards. Open and Stop name the row as drawn.
  If the listener or forwarding address has changed, the person must press
  again. The terminal keeps the keyboard when the window narrows. The file
  tree gives way when all three panes no longer fit.
- **Waiting plans (1.56).** The plan stays an editable document. A window on
  another file offers Review plan without changing its active tab. The window
  showing the plan can choose how free roles take independent steps, approve
  locally or send feedback. The mode and feedback draft stay in that window.
  Approval and feedback name the request, the document revision and the preview
  the person saw. A changed request invalidates an open palette choice or draft,
  including a second request for the same file. Manage shows each step and which
  roles are occupied while the terminal still reports idle. While approval is
  pending, a state window wraps the plan at its own pane width. The frame
  editor and this view share word breaks. Continuations take screen rows,
  while edits, selections and requests for more text use source positions.
  Its answers stand on the frame route's card, low on the plan's own sheet and over a side pane
  under it, with a row kept clear round the card so the last lines scroll into view. Who waits
  stands in for the tabs.
- **Approve on… (1.58).** Opening the menu asks the server for its configured
  machines. The choice names a row of that window's last list for this exact
  plan. The server checks the destination again and sends the reviewed text.
  The local agent gets an answer only once the other agent has started and
  only if the original request still waits. A reconnect drops the menu and
  the right to bring that remote tab to the front.
- **Find in a file (1.33).** Ctrl+F (Cmd+F) opens the frame route's Find bar at the top right
  of the pane with the keyboard, holding the selection's words where they're on one line. Its
  state and drawing are `cellix_components::find`, which the frame route draws through too, so
  the two bars are one. A state window holds only the lines it shows, so the server finds:
  the words and switches go as `Action::Search` on the document, and the server answers that
  window alone with `Change::Matches { revision, matches, invalid }`, each match from a line
  and column in chars to another, and again after each edit, as the frame route finds again
  (`Watched.search`). Matches it sent before it took the search are of the one before, so
  the window waits for a batch that took it. The first at or after the caret is selected and
  counted, "2 of 3", the others marked in the found colour, the one it's on in the current
  match's. Enter and Shift+Enter, Down and Up, and the bar's arrows go round them, a match out
  of view brought to the middle; Alt+C, Alt+W and Alt+R flip the switches. A press in the
  text gives the file the keyboard with the bar staying, and Esc closes it and stops the
  server looking. The bar looks through whichever file is in front. A server before 1.33 says
  it can't find in files.
- **Replace (1.39).** Ctrl+R, Replace in File in the palette, or the bar's chevron open its
  replace row, as on frames; Tab goes between the two boxes. The server replaces, since it
  holds the whole document and a regular expression's `$1` needs the words matched:
  `Action::Replace { query, case, whole, regex, with, only }`. Enter in the replace box sends
  the match the bar is on as `only`, bytes from and to at the act's revision; the server moves
  it past others' edits as it moves an edit, and replaces it only where the query still
  matches exactly there, or refuses ("find it again"). Alt+Enter, or Replace All, sends none:
  every match, as one undo step, the text from the first to the last sent as one splice. Where
  changes are tracked each is a suggestion (`changes::mark`), as the frame route's bar makes
  them (`App::state_replace`). The window says "Replaced N" from its own count. Once the
  server has found again after the edit, the bar goes on to the first match from where the
  replaced one started, past the words put in where it can tell, round to the first past the
  last, as the frame route's goes on. A window before 1.39 has no chevron; a server before
  1.39 finds only, and Ctrl+R says it can't replace.
- **Suggestions (1.33).** A letter, digit or underscore typed in a state window, Backspace
  while the list shows, a mark in a paper (`\ref{sec:`) and Complete (Ctrl+Space) ask the
  server what completes the word with `Action::Suggest { at, forced }`, the caret's byte placed
  past others' edits as an edit is. The server ranks as typing on frames does
  (`App::suggestions_at`, which the frame route ranks through too): the words of every file it
  has open, the file asked about first, the language's keywords, an env file's keys and, inside
  `\cite{` and `\ref{`, the paper's keys. It answers that window alone with
  `Change::Suggestions { typed, items }`, each item a word and where it came from, `typed` the
  characters before the caret a pick takes the place of; none closes the list. The window keeps
  only the answer to its last ask, and draws the frame route's list at the caret
  (`cellix_components::suggest`, which the frame route draws through too). Up and Down pick;
  Tab, Enter outside prose or a press puts the word in as the window's own edit; Esc, a move or
  a press elsewhere closes it. To keep a letter's cost to its edit's, it doesn't ask while
  typing into a word's start or middle, where the word would complete itself (Complete still
  does), and once nothing completes the word typed so far it doesn't ask again as the word
  grows, since ranking matches its letters in order. The language server is asked too, at the
  window's caret, with a tag of its own (`Client::completion_for`, answered as
  `LspEvent::CompletionFor`), so its answer goes to the window that asked and never to a frame
  view's list. The server's own words go at once; when the language server answers the
  window's last ask, while the document is as it was asked, the list is sent again with its
  words ranked in, as a frame's grows when its language server answers. An answer that comes
  after the document moved on is dropped: the window's next ask is answered instead. The
  language server is asked as the frame route asks it: with Complete, or once a word is long
  enough for a list. A window takes a later `Suggestions` for the ask it made. From 1.39 the
  first says `more` while the language server hasn't answered, and a window stops asking as a
  word grows only on none with no more to come, so a word only the language server knows,
  typed on faster than it answers, still comes, as on frames; where the language server then
  has nothing either, the server says so, none and no more, and the window stops asking.
- **A link's menu in a program's output.** A plain secondary press on what a program's output
  names opens the frame route's link menu under the pointer: Open Link and Copy Link on a web
  address, Open File and Copy Path on a word that looks like a file. The menu is the frame
  route's own: `Menu` and `Item` moved to `cellix_components::menu`, generic over what a row
  does (`Choice`); the frame route's `Action` stays in `cellix`, which names
  `Menu<Action>` as before. A state window's rows are `LinkPick`. Open goes to the server as a
  Ctrl+press does (`OpenFrom`), so a name that is no file is refused and said then, as the
  window can't ask beforehand; Copy Path copies the name as printed, where frames copy the
  file's whole path. While it's open the menu takes every key and press, the pointer is the
  arrow and nothing under it lights, as on frames. No wire change.
- The server counts the grids it draws (`Core::grid_draws`); with only state clients attached
  it stays where it was. Old peers and clients that don't offer state get frames as before.
- Not yet on the state route: everything but the tabs, the text of plain documents and its
  colours, and the side pane, when this list was written; the notes above
  say what came since. Undo after a
  state edit undoes one edit at a time, where the frame route groups typing.

## Milestones

0. Finish the rendering proof: the "Not yet proven" list.
1. Render and input skeleton on all three tiers, with file explorer and mouse.
2. Simple-mode editing with highlighting.
3. Plan and diff review with the agent return path. First useful release.
4. LSP, project search, Claude Code plugin.
5. Vim mode, then Neovim mode.
6. The agent loop and the IDE connection.

## Scrolling

A wheel notch used to play a fixed animation that held up the main loop, so a trackpad's stream
of events came through in bursts. Scrolling is now a target and a position. Input moves the target
at once, and the view closes on it on every frame, so a new notch redirects the motion and turning
round never jumps. Claude Code's fullscreen view and vim are the model: no animation to wait for,
one line per event from a trackpad's flood, and speed that ramps only while a wheel keeps spinning.
A state window uses that same pace on a page and in a task description. When the terminal
batches events, each one after the first adds one line. Scrolling the description leaves its
caret alone until the next edit or move.
So the ease is about 14 ms, enough to blend one line into the next and too short to trail the hand. The rows it moves are the whole-row tiles the terminal already
holds, shown through a crop and a pixel offset, so a frame is a line of text per row and nothing is
drawn. The page underneath is already at the end and only catches up now and then, because a typeset
page is expensive to redraw. Typing or a click ends the glide at once.

A box of words that scrolls under the wheel, as a to-do's description does, takes a page's step
from the same wheel (`App::wheel_step`), but never more than the box shows less a row, so a row of
what was in view stays in it: a page's fastest step, six, is more than the description's five
rows. Until 4 December 2026 it moved a row an event at any pace, and crawled where a page beside
it ran (the user, on 0.25.1: "tasks popup description scrolls could be smoother").

Tiles are cut into bands at the edges of what moves on its own: the sidebar, the text, the minimap,
the pane. A row's key says nothing of where the row stands. Whole-window tiles tied each row to
whatever the sidebar showed at that height, so every row of a scroll was new, and settling redrew the
window. The periodic look at the tree and git runs on a thread for the same reason: anything on the
main loop shows up as a stall in the glide.

A list in the pane moves by lines, and every notch asks how far the list goes, as every press asks
what's under it and every frame what's in view. For the comments all three used to lay the whole
list out, and wrapping measured a row again each time it grew by a word, so a long list asked for
more strings than the measure keeps (20,000) and shaped every one afresh each time: 0.7 s a notch
for 300 comments, where the loop takes all the notches waiting before it draws. Now a paragraph is
measured once and wrapped from that (`threads::wrap`), and the rows are kept until what they were
laid out from changes (`threads::Laid`, by a hash of the comments, the one being written, the view
and the width, so nothing has to remember to say a comment changed). A notch is 0.4 ms at 300
comments. `harness/guard.sh -- cargo run --release -p cellix --example wheel <project> <file>` times it on any project, and `harness/many_comments.py` makes one with as many comments as asked for.

## Compass Brief

Opening a tracked project lands on its Brief. Project-specific findings, comparable
results and proposed actions are projections of the Compass worker's current snapshot.
The Map, Decisions, Plan, Runs and Research views retain their direct navigation.
An untracked local workspace can open the same projection from its project row in All projects, the Compass sidebar or the CLI. Opening the preview makes one background read. Refresh requests a new read. Tracking remains an explicit choice, and only tracked projects contribute to portfolio updates and recommendation actions.

On an existing research project the Brief first shows a descriptive comparison
when it has a local result, a second method and dataset labels. The reader can
change the model, baseline and metric in the window. An untracked workspace
offers the same read without starting a harness. A state window offers this
through Show Compass even before it tracks its first project.

Each comparison keeps datasets and evaluation protocols separate. The first
selection prefers a declared candidate and a local reproduction. Local runs
need an explicit finish. Published and production references retain their
source. A repeated local result needs distinct seeds with consistent recorded
revision, idea, ablation and role before it can show a mean. Two local methods
with different seed sets get no delta. The display reports numerical direction
only. A missing seed on both single observations still permits subtraction.
Source details name missing evidence. The run cap can make this a partial view.

Findings carry their evidence, provenance and source identities where available. Scientific
comparisons require an explicit candidate, completed observations, a primary metric and a
matching dataset and evaluation protocol. A reported confidence interval describes the
quantity in its source. Relative differences require a meaningful denominator and a known
metric direction. Claims of acceptance, causal attribution or production readiness require
independent evidence.

The workspace Compass journal records recommendation decisions and the last editorial
selection. Recommendations have stable identities tied to their supporting evidence.
Requests recheck the current snapshot before adding work. One stable identifier links a
request to its shared To-do. Retrying preserves that link. Closing the To-do changes the
recommendation to awaiting validation. Launch, expenditure and deployment remain separate
authorization decisions.

### What the Brief says first

The first release of the Brief opened with whatever `where_it_stands` held, which on a
real project was the latest release line or a progress heading written as commit
shorthand ("Docs(reviews): Codex C106f — (A) …"), and listed one card per record with its
hash and the journal's path as body text. Read after a catch-up on a 200-run science
project, it said nothing about the runs. The Brief is now built in two layers.

**The deterministic layer**, always there and offline. The headline is composed from the
evidence, never copied from it: the objective where a harness sets one; what has shipped
(the release count and the latest in plain words) or how far progress has got; for a
research project the runs by state and the comparison that holds, or why none does; and
how many decisions were made, approaches dropped and questions left open. A release
summary or progress heading is quoted only when it reads as a sentence (short, no
conventional-commit prefix, no hashes or paths, `compass::brief::readable`). Findings
group what they report: *What shipped* or *Progress*, *Decisions and trade-offs* and *Not
pursued* (each counted, the latest two told with their reasons and days), the open
question, *Validation*, *Experiments* (runs by state, how many report metrics, and, with
no designated candidate, why nothing is compared and how many published rows wait), the
comparison table, the manuscript and production readiness. Where each was read (files,
note ids, commits, a test's time) sits behind the finding's **Sources (n)**, never in its
words. A note whose sentence already starts with its kind ("plan changed: …",
"Dropped: dropped …") is said once (`note_title`), on every surface, not only here.

**The written summary.** An agent writes 150–300 words above the findings, from the
deterministic layer's *facts*: citable statements with stable ids (`counts`, each
finding's slug, `comparison`, `release:<version>`, `note:<id>`, `decision:<id>`,
`run:<folder>`, `published:<name>`), carrying every number a summary may repeat. `cellix
compass brief prompt` prints the instructions, the facts and the evidence revision: what
to cover for this kind of project (science: runs executed, completed, failed and
comparable, hypotheses, strongest and negative findings, comparisons only under a matching
dataset and protocol with published, reproduced and measured kept apart, limitations, next
experiments; product: what shipped and was accepted, what is implemented but unvalidated,
decisions and trade-offs, what was deferred and why, risks, next improvements; publication
or production emphasis from the harness modules), and the rules. `cellix compass brief
synthesize` takes `{"version":2,"revision":…,"paragraphs":[{"text":…,"evidence":[ids]}]}`
and keeps it only if every paragraph cites facts that exist, the whole is 40–400 words,
the prose holds no ids, hashes or paths, and every number it writes appears in the facts
that paragraph cites (digits glued to a word, as in `v1`, are names). It refuses with the
reason, so the agent can correct and resubmit. Version 1, a selection of findings, is
still accepted.

**A status, not a digest of facts** (version 3, asked for 8 December 2026: the summary read
as a list of runs with numbers to seventeen places, while asking an agent "what's the
status, where are we against the plans?" gave the deliverables, the deadline, the review
rounds and what blocks them). The facts hold runs, releases, commits and notes, but not the
plan, the deadlines or a manuscript's state, which live in the project's files; and the
plain-prose rule left no shape to scan. So the agent now reads the project first and
submits `{"version":3,"revision":…,"bottom_line":{text,evidence},"sections":[{"heading":…,
"points":[{text,evidence}]}]}`: a bottom line against the plan and any deadline, then a
section per deliverable or workstream, a *Blocking* section where something blocks, and
*Next* last; one to eight sections of one to six points, 60–500 words. Evidence is fact ids
or paths of the project's files, relative and inside it (read up to 512 KiB for their
numbers). A number may be written as it is in what's cited or rounded from it to fewer
places (0.0383 from 0.03831275552511215); a whole number is written as it is. A heading's
numbers come from what its points cite. The saved summary keeps a `layout` beside its
blocks (the heading a block opens, whether it's a point). Whether it's current is checked
against the facts and the cited files as they read now, so a plan that no longer says what
a block cites makes it earlier, and an earlier status keeps the blocks that still hold, a
section's heading carried to its first point kept. On the page the bottom line is a
paragraph, each heading bold at body size a row below what's above it, and each point a
bullet with its wrap hung, a section's points a list with no row between; **Evidence (n)**
counts the files with the facts and lists them under *Read from the project's files*.

The evidence revision is a hash of the facts and comparisons and the approval record's
digest. It leaves out what moves without changing the story: to-do counts, a test's time,
a running run's metrics and progress, and whether a note was confirmed. So a summary isn't
asked for again because someone ticked a to-do, and confirming the catch-up's notes
doesn't make the summary it just wrote stale.

**When a summary is asked for.** Never on a timer and never by Refresh, which stays a
facts-only reread at no model cost. (1) A catch-up's last step is to run `cellix compass
brief prompt` and submit: the agent that just read the history writes it in the same turn.
(2) Where a finished catch-up left none (an older agent, a step skipped), Cellix messages
that agent once more while its tab is open, once per catch-up (`brief_request` with
`catch-up:<id>` in the journal). (3) **Write summary** on the Brief, or **Update
summary** once the evidence has moved, starts the person's Default agent in the side pane
with the request as its work, keeps a `brief_request` with the revision, and stops that
agent once its turn ends with a summary saved; one that ends without keeps its tab, which
says why. While it writes, the Brief says so and offers no second start. A dedicated
reporter, a cheaper model or an automatic refresh on every material change were left out:
the catch-up already pays for reading the project, and a person choosing Update keeps
premium capacity a deliberate spend. (4) **Compass summaries**, a row of Settings ›
Integrations under the Default agent (13 December 2026, to-do #47: the person still asked
agents for the status the summary should have kept): *Off*, the default, keeps everything
above; *1*, *3* or *6 a day* lets the window keep the summary of the project open in it
current by itself. Only a project that has a summary already, so the first one stays the
person's to ask for. When the evidence revision moves past it (it moves only on what
changes the story: a release, a run ending, a decision, a review's approval record) and
then stands still for five minutes (`SUMMARY_QUIET`, so a burst of runs ending makes one
summary), the Default agent is asked once for that revision, as Update summary asks it,
and stopped once it saved one. The request is kept as `brief_request` with `title: "auto"`,
and the cap counts those over the last day from the project's log, so two windows on one
project share it, and a revision already asked for, by the person or a window, is never
asked for again. Under the summary's byline (or its Write summary) a quiet line says which it is ("Updated when you ask."
or "Kept current by itself as work lands, up to 3 times a day.") with a link to the
setting, so the cost is a choice the person can see. It isn't a timer: nothing is asked
while the evidence stands still.

**Since you last looked.** Under the Brief's freshness line, when the person looked at
the project before, what changed since, as All projects says it (`compass::since`).

**Ask Compass.** A field over the summary and findings, "Where are we on…? Why did
we…?", with Ask beside it (Compass: Ask about this project in the palette puts the keys
in it). A question is kept in the project's log (`compass_question`) and the Default
agent starts in the side pane told only to run `cellix compass ask --question <id>`,
which prints the question, what to answer from (the Brief's facts, which carry its
releases, runs, decisions and notes, and the project's own files), the rules and how to
submit. `cellix compass answer` keeps an answer (`compass_answer`) only when it checks
as a status's blocks do: one to eight points, 5 to 350 words, each citing fact ids or the
project's files, no ids or paths in its words, and every number in what it cites, as
written or rounded from it; a number that isn't in a file is refused with the reason, so
the agent corrects it. The agent is stopped once one is kept. The Brief shows the two
newest questions, each with its points as bullets, *By agent · time* (and "the evidence
has changed since" when its revision isn't the current one), and **Sources (n)** opening
the facts and files it cites. An agent asked for status or a why in a chat is told at
SessionStart to run `cellix compass ask "<question>"` itself and answer from it, so the
answer is the same wherever it's asked, and kept. Compass: Why is this file like this?
asks the same about the file in front; the prompt lists, for each decision taken where
it was made, the files and commits its work changed.

**Decisions taken where they're made** (to-do #49). Two moments already pass through
Cellix's hooks: a plan the person approves (`review_plan`, every agent whose plans
Cellix reviews) and their answer to an agent's question (Claude Code's AskUserQuestion,
seen as its PostToolUse). In a tracked project each becomes a decision note waiting for
their yes, with `captured: plan` or `answer` and the agent's session: a plan's note is its
first heading, its reason the first paragraph under a Context, Why, Goal, Problem,
Background or Motivation heading, else its first paragraph; an answer's is the question's
header and the answer ("Link lifetime: A week"), its reason the chosen option's
description. The card says where it came from ("Your answer", "Noted from your answer to
Claude Code · kept once you say yes"). Then what that session changes is linked to the
newest note captured in it, as `link` lines (`title` file or commit, `from` the path or
short hash): each file an edit writes, and each commit made after the decision with its
files. The map's detail lists them under Changed and Commits, and `cellix compass why
<file>` lists the decisions whose work changed a file, so "why is this like this?" works
from the code. Nothing is written in a project that isn't tracked, numbers never go in
these notes, and the links don't move the evidence revision (they aren't facts), so they
don't ask for a summary.

**On the page.** *Summary* is a section heading beside *Recommendations*, with the agent and
time muted under it; while a current summary is shown, the composed headline is left out, as
the summary's first paragraph says the same. Paragraphs are a row apart. Finding titles are
bold at body size, with their provenance muted after them only when it isn't plainly
"recorded"; *Comparable results* inside a finding is set at the same level. A progress file
written only in commit shorthand gives no finding of its own (its count stays in the
headline and the facts), and the sidebar's one-line standing skips such a heading or
commit subject for what the notes and runs say.

**Recommendation rows** (13 December 2026, to-do #68: six buttons stood as equals and
Defer and Ignore weren't told apart). A recommendation is a row of a list: a box before
its title that picks it for the bar above (Select all, Request selected, Not useful), its
words, and one main button (Request work, Schedule work, Restore or Open To-do) with More
beside it. More opens the rest, each saying what it does: *Not now* hides it for seven
days (`brief_actions::DEFER_DAYS`, after which it's back by itself), *Not useful* until
its evidence changes (which gives it a new id), Discuss, a line saying which is which,
and the details and evidence. Titles stand two columns in on every row, box or not, so
they line up. While the sidebar shows this project's Compass beside the Brief, the Brief
leaves out what its cards already say with their own answers: the recommendation to
resolve the open decision or review a note or the catch-up's notes (`says_a_need`), and
the page's Catch up button while the catch-up card is up; Select all picks only what's
shown. With the sidebar put away, they're back.

**Freshness.** A current summary reads *By agent · time*, with **Evidence (n)**
opening the cited facts and their files. When the evidence moves, each paragraph whose
cited facts still read as they did when it was written (a per-paragraph digest kept with
the summary) stays under *Earlier summary by … · the evidence has changed since*, with
Update summary; a paragraph resting on a fact that changed is left out rather than shown
stale. With none left, the Brief says the last summary no longer matches. With no agent
installed, it says a summary needs one and shows the facts; the deterministic layer keeps
updating either way.

## Project harness proposals and external readers

A project may keep a portable, versioned proposal in `.cellix/harness.json`,
beside the draft and the roles the harness writes, which are committed from `.cellix`
as well. (Until 0.29 it was `cellix-harness.json` at the project's root: decided 7
December 2026, as one more file in the root of every project and apart from its own
draft. One still there is read in its place until a save moves it into `.cellix` and
takes the root's away. A `.cellix` that's a link elsewhere is never written into nor
shared from.) Saving the proposal is independent of starting a worker or tracking
the folder. The contract records the objective, measurable criteria, required
module versions, gates and authorization policy. The strategy records how the
work could be assigned. The built-in catalog composes prerequisites, so a
publication and a production deliverable share a single scientific foundation.
Validation rejects an unsupported schema or a missing mandatory module gate.
The proposal is editable project content. Activation will require a separately
approved snapshot. The broker will enforce that snapshot on every dispatch and
acceptance, including requests from a native client.

The MCP process takes its workspace from the launch arguments and
uses local stdio. Its resource list exposes the workspace identity. With
`--share-preview` it also exposes the current proposal. Every read validates
the bounded regular file at the fixed workspace-relative name. Repository text
remains untrusted. An invalid edit makes that resource unavailable until repaired. Remote workspaces
require a separately authorized transport on the machine that owns the folder.

A local Unix launcher may separately grant a named participant two work-request
operations. Cellix maps its request key to a stable, participant-scoped To-do
identifier and records the outcome and acceptance criteria in the existing journal.
External status reads return only that item’s identifier and lifecycle state.
The service opens the journal relative to held workspace and metadata directory
descriptors, refuses redirected or multiply linked logs, and serializes external
writers while checking the original request for retries. Execution and human
acceptance remain under the project's own controls.

The command palette opens the survey in the active workspace's terminal using
the executable and separate arguments. The ordinary workspace path stays
available. Compass enrollment uses its existing locked settings transaction.
Plan then and now reads a validated proposal and presents its objective,
criteria and required gates. `compass --json` exposes the same projection.
The worker checks the proposal's stamp along with its other project inputs.

### Portable methodology catalogs

A catalog provides named, versioned module definitions, prerequisite IDs, native
capability requirements, and plain-language gates. Preview resolves prerequisites
and embeds just the selected extension definitions in the portable contract.
Catalog inspection uses the same ordering and validation as preview. Opening a
previously saved proposal requires no external catalog. Built-in IDs
are reserved. Unknown dependencies, cycles, unsupported versions, or missing
required gates prevent activation. Capability checks cover every selected module.

### Approved revisions and pinned work

On Unix, `cellix harness approve` shows the saved proposal and changes from the current
approved revision. The user confirms in an interactive terminal. Under the existing
settings lock, Cellix checks the proposal and prior head again. Simultaneous edits
require a new review. Repeating approval of the current revision returns its existing ID.

Each workspace has a private record under `~/.config/cellix/harness-revisions/`, keyed
by a versioned SHA-256 digest of its canonical path bytes. The record includes the canonical workspace path, device and
directory inode. Replacing the directory invalidates the association.

A Mac gives a volume its device number as it mounts, so a restart can change it, and
an approval keyed to it was refused after one (#163). The device and inode recorded stay
as they were, since revision IDs, grant generations and key files hash them. Beside them,
`folders` maps each recorded device and inode (the workspace's, each bound session's
checkout, each external grant's) to what lasts across a restart: the volume's UUID
(`fgetattrlist`), where it's mounted and its filesystem's type (`fstatfs`), the inode and
the birth time, all read from one open handle so a swap between reads can't mix two
folders. The mount point is there because the rest can be made: a disk image with the
volume's UUID and the folder's inode and birth, mounted over a folder above it, would
otherwise pass, where the real volume's mount can't be mounted over while in use. A birth time the system doesn't give is recorded as
none, and none matches only none. Once a pair has an entry the entry decides, also where
the device and inode read now equal the pair, since another volume can be given the old
number. An entry is only added, under the settings lock after the record's whole check,
and never replaced, and only as the folder was checked: all of a record from before in the
update that records its workspace's, when it's next read on a volume that can be
identified (where it first can't be, that update comes later, and records the checkouts
there then), changing nothing else (schema 14, which a 0.39 Cellix refuses), and later only a checkout as it's bound or issued. A
checkout away then, as on a volume not mounted, stays checked by device and inode until it's
bound again: recorded when it came back, a folder that only happened to match would be
taken for it for good. No read opens a checkout's path. The volume is read only when a
record is checked or written, so a workspace with no record never needs it. Where a Mac
volume gives no UUID, as network and some external ones don't, nothing lasting is
recorded and the pair decides, as before #163, so a restart that changes its device
refuses the record; where an entry was recorded and the UUID can't be read now, the
record is refused, never matched by its device number. Where a record from before a
restart has no entry, and only the device differs, it can't be told to be this folder's:
it's refused with that said, and `cellix harness set-aside`, the person's own word at a
terminal as approval is, keeps it in `removed/` under a name no other kept record has,
trusting nothing in it, refusing while a program of a binding may still run, so the
harness is approved again. It says what doesn't match before it asks. The Review offers the same as one press where Approve would be, asked in the foot with its Cancel focused and armed by no letter, taken only from a single click or a key once the question has stood `DIALOG_ARM`, through the same function. A native session's
program has ended only where its process is gone or another started in its place; a read
that fails otherwise counts as running, and the boot time, which the clock moves, is no
rule for it. An external one can't be seen, so only a binding that last changed before the
machine last started (`kern.boottime` read from the kernel, not a program on PATH) is
taken as ended. Recorded checkouts compared with each other (one active
worker per checkout) are taken as one folder where either has no entry and their
inodes agree, so a conflict is found rather than missed. Socket identities and the live
locks stay on device and inode: a restart ends what holds them.

Linux keeps `st_dev` as the volume. It lasts across a reboot for a disk's own
filesystems but not always: btrfs subvolumes, device-mapper and network mounts can be
numbered again, and an approval there is then refused as after a restart on a Mac
before #163. That is a known limit.

The rule is one, for every record that names a folder by device and inode:
`harness_revisions::folders::identify` reads a folder from one handle, and `same_folder`
says whether it is the one recorded. The approval record and Desktop's kept state (#107)
both call them, so a restart is judged the same way in each.

An update syncs
a complete replacement file, renames it and syncs its directory. A revision ID is the
SHA-256 of the versioned, sorted-key JSON encoding of the workspace identity, parent
revision and validated proposal. History preserves each approved contract and strategy.

`cellix harness pin TODO REVISION_ID` pins the stable To-do ID, its outcome and its
description to the current approved revision. `--after TODO`, once for each, records the to-dos it
waits on (`Pin::waits_on`, the same dependencies a Brief recommendation brings): the
scheduler gives it out only once each is accepted, and To assign lists it after them, marked
"after #1", and says what it waits on in place of asking (decided 13 December 2026, to-do
#62: in adpilot #2 needed #1 only in the lead's words, and went out first). Each pin retains the digest and byte length
of the journal observed during binding. Replay checks that history still matches and the
same item survived subsequent removals, list replacements and group clearing. The To-do log owns current
task state. Repeating the same binding is safe. `harness brief` includes the pinned
proposal even if the repository proposal is edited or replaced. Preparing a pinned work
brief requires a complete, confined To-do log and an open item with its pinned scope. `harness revisions`
lists the head, history and work bindings. `harness revision ID` shows a complete snapshot.

`cellix harness preflight TODO_ID` asks the existing workspace broker to check its own
approval record. Its JSON describes the pinned revision, removed or changed work and
unavailable execution guarantees. Blocked preflight exits unsuccessfully. This release
cannot attest an isolated worker or a subscription-backed account, so the broker grants
no harness dispatch. The approval digest detects inconsistency. It cannot authenticate
a person against another process running as the same local account.

A local interactive survey can activate the exact proposal it has displayed.
It shows the current approval head and any differences before activation. Saving
only and ordinary Compass tracking remain independent choices. Activation checks
the portable proposal and approved head again, enrolls the workspace in Compass,
and persists the approved revision. An interruption after enrollment leaves a
tracked project with its original approval head. The same confirmation can be
retried. Activation does not grant compute, native-worker launch or publication.

### Manual leadership and provider status

The first manual coordination change promotes a version 1 local approval record to
version 2 in the same atomic replacement, preserving its revision IDs and pins. Older
binaries reject version 2. A workspace approval record owns its operator-reported
coordination sequence. Each
transition carries an idempotency key, the observed sequence and approved revision, the
prior lead and target provider status, a reason and a timestamp. A retry of the original
request returns its original receipt even after later changes. A different request with
a stale sequence or revision fails. Recording a provider status leaves the current lead
and work pins in place. A transfer to a provider reported unavailable is refused.

A transfer captures local To-do and approval state at the recorded transition. The
handoff includes up to 64 items, with live in-progress and pending work first. Counts
identify any omitted items and observed closed or missing pins. Pinned
items preserve their original outcomes, revisions and blockers. A missing or unreadable
journal carries an explicit state. Doing items need an ownership check. No transfer
starts a worker, changes a To-do, moves a worktree or asserts that an external client
received the handoff. The current report includes the approved proposal. Reading a historical receipt resolves
the contract and strategy from its exact approved revision.
The CLI writes under the existing settings lock. Both it and the broker read the same
atomically replaced record. Legacy mirrored tasks with read-time IDs use their To-do
number in the handoff.

An external review belongs to one workspace, existing To-do, approved task
revision, launcher-granted reviewer identity and artifact digest. The approval
history stores the assignment, claim key and result. An interrupted stdio
connection recovers its existing claim. Concurrent claim keys cannot take it.
The task scope and artifact are checked again at report time. A To-do marked
done can still receive review. An explicit share grants only the assigned bytes,
opened component by component inside the pinned workspace. Uploads and shell
commands have no role in this protocol.

### Accepting an outcome

A pinned To-do can finish implementation and still await acceptance. The local
approval record retains the operator's checklist, work history fingerprint,
artifact digests, relevant independent findings and decision time. The checklist
contains the outcome and every criterion and gate from the approved revision.
Cellix shows this evidence and recomputes it under the approval lock at
confirmation. A later change to the work or evidence requires revalidation.
Accepted receipts remain available as historical decisions.

Scientific and publication modules declare which gates require separate reviews.
An assigned reviewer pulls the named evidence and its requested criteria.
Outstanding reviews and adverse findings must be resolved. A correction cites the
previous finding when assigned, so ordering survives a clock adjustment.
Subject and reviewer identities use local workspace grants and recorded To-do
ownership. Shared accounts and external aliases depend on the operator's
knowledge of who controls them.

The experiment gate checks the existing Compass run record, its explicit
completion status, dataset, evaluation protocol and reported result. A negative
or inconclusive result can be described in the run's notes. The run's JSON
configuration and execution trace are also hashed. The defaults are
`config.json` and `history.jsonl` in the run directory. Optional
`config_file` and `execution_log` fields select other local filenames.
A training history must contain a step with a measured series. These records
are reported execution evidence. The decision also requires the scientific
reviews declared by the methodology.

### Architect strategy proposals

A workflow names roles and stages within an approved proposal. Each role declares
its capabilities, optional provider preferences, and whether it works as the
lead, a native delegate or a separate session. The stage graph admits parallel branches.
Conditions can inspect a named predecessor's completed, changes-requested or
blocked result. The contract still owns the required evidence and human decisions.
Stage outcomes are plain text. Parsing rejects commands, scripts, environment
overrides, permissions and budget expressions.

The Architect starts with the saved proposal and an editable workflow. The
deterministic recommendation uses the pinned modules' independent review gates
and visual capabilities. A submitted draft must match the complete base observed
in the workspace. Its result is a validated candidate that can be inspected with
the normal proposal diff. A changed project requires a refreshed draft. Existing
single-lead proposals keep their representation. Role names identify requested
responsibilities. The broker binds actual workers and controls execution.

### Restoring a strategy

An operator can select the strategy from any previously approved revision and
preview it against the current contract. The usual schema and capability checks
apply to the combination. Restoring it records a new active revision with its
source identity in the revision digest. Concurrent changes to the approval head
require a fresh preview. Work already pinned keeps its original revision.
The portable proposal remains a separately reviewable source for future changes.

### Activate a candidate execution strategy

Strategy activation verifies that the complete candidate contract equals
the current approved contract. It rereads the candidate during confirmation
and compares the current head inside the existing history lock. The portable
proposal remains a separately editable project artifact.

### Approved context in native sessions

Native SessionStart extends the provider’s existing context response for a
named session. The hook checks the event directory against its actual working
directory before finding a local approval. A bounded objective and revision
identify the project. Assignment, spending and acceptance remain governed by
their existing authorities.

### Explicit native provider discovery

`cellix harness discover` emits a versioned observation to stdout on request. Codex
uses a local stdio app-server with Cellix client identification. It initializes the
connection, reads the account without requesting a token refresh, and pages the visible model
catalog. An explicit limits option requests the main ChatGPT rate-limit bucket when
the client reports a ChatGPT account. The report retains declared model IDs and reasoning
efforts, capacity percentages, window durations and reset times. Each field names the
supplying method and distinguishes reported values, partial results and unavailable
information. Authentication and picker membership do not prove billing, task fitness or
remaining paid budget. [Codex app-server](https://developers.openai.com/codex/app-server/)

Claude uses the documented JSON authentication status and its exit code. This interface
does not measure model availability or capacity. Both probes discard raw diagnostics,
identity fields, provider descriptions and credentials. They use absolute native program
lookup outside project directories, a disposable working directory, bounded replies and
a time limit per client. On macOS and Linux cleanup includes the probe's process group.
Other platforms guarantee cleanup of the immediate native process. Discovery makes no login,
thread, turn, credit or scheduling request. [Claude CLI reference](https://code.claude.com/docs/en/cli-reference)

### Conditional workflow stages

Each stage resolves dependencies against the same project revision. Operator acceptance unlocks completed branches. Unresolved review findings can activate remediation or investigation. Missing proof keeps the stage waiting.

### Inspections of harness effectiveness

The evaluator reads pins, decisions and review receipts for one approved
strategy. It counts separate tasks with acceptance, groups repeated changes at
the same reviewed gate and links each observation to a task or review. Time
from the first assigned review to first acceptance is available when both
timestamps exist. Billing attribution remains unavailable without charge
records. Evaluations use historical decisions. Current evidence validity can
be inspected separately for each task.

The local MCP install command edits a single entry in a caller-selected JSON file.
It checks grants by exact executable and arguments, preserves unedited JSON values,
and refuses duplicate names. On Unix a generated entry records the workspace directory
identity. A replacement at the same path requires a new grant. The check command
verifies the saved entry and completes a handshake with the real stdio server.

An external review belongs to one workspace, existing To-do, approved task
revision, launcher-granted reviewer identity and artifact digest. The approval
history stores the assignment, claim key and result. An interrupted stdio
connection recovers its existing claim. Concurrent claim keys cannot take it.
The task scope and artifact are checked again at report time. A To-do marked
done can still receive review. An explicit share grants only the assigned bytes,
opened component by component inside the pinned workspace. Uploads and shell
commands have no role in this protocol.

One local stdio connection can carry work-request and review permissions for
the same operator-granted participant. Tool discovery follows the actual grant.
The approved harness resource reads the current head of the validated approval
history. Sharing a draft is a separate launcher option. Existing configuration,
installation, directory replacement detection and disconnection apply to the
combined entry.

### Sharing acceptance evidence through MCP

A read-only progress grant projects the same revision evaluator as the local
CLI. It summarizes up to eight accepted tasks and three review recommendations,
with bounded evidence references. File contents and proposal drafts require
their own grants. Reading the report uses the private approval history and
does not scan repository files.

### Grant access to a project document

Document grants enumerate specific workspace paths. The review evidence reader enforces workspace boundaries and file limits. Each UTF-8 page identifies the digest of the complete file, allowing a client to detect replacement between requests.

### Evidence for rendered journeys

Rendered gates open a bounded workspace artifact through the review evidence reader and decode its image before acceptance. The receipt pins the bytes. A reviewer still assesses whether the image demonstrates the requested journey.

### Task-specific methods

Guidance travels with each versioned methodology and is loaded by module identifier. The contract still defines the required gates. Instructions for other specialties stay out of the task context.

### Provider incidents and leadership fallback

An approved ordered list can transfer logical leadership atomically with a
confirmed provider-wide incident. Both the availability change and actual
successor are replayed from the same receipt. An empty list keeps transfers
manual. Model-pinned configurations require a separately reviewed change.
The work handoff retains ownership and execution uncertainty. Recovery of a
provider preserves the current leader. Worker scheduling keeps its own
authorization and fencing checks.

### Native task delivery in an existing turn

An operator binds a pinned native To-do to two named, already-running Cellix
sessions belonging to its workspace. The session that leads follows the last
explicit provider choice. The broker identifies the caller by the operating
system's Unix socket peer PID and the held process ancestry on macOS and Linux.
The provider label comes from the broker job record. The recorded generation
includes kernel process start time, socket device/inode,
and canonical checkout device/inode. A descendant running inside the chosen
native session acts with that session's authorization. Repository content and
caller-supplied names cannot choose a different participant.

The approval history owns each task attempt. The operator reviews the exact
pinned scope and declares worker capabilities, which remain separate from host
sandbox permissions. Dependencies refer to native To-do IDs and require current
outcome evidence. The first implementation allows one outstanding assignment
per workspace. Git-linked workers use the main checkout's coordination history
to prevent conflicting ownership across checked-out branches. Both participants
may be the same session for single-agent work.

Each authenticated participant can read its task IDs, attempt numbers and
next actions from a scoped inbox. The lead delegates through the workspace broker. The worker pulls, acknowledges
receipt, and reports implementation from its current native turn. The runtime
persists the offer before returning context. Retrying an uncertain pull returns
the recorded state without handing the task out again. The operator can inspect
the session and checkout and explicitly reconcile an uncertain or reported
attempt before authorizing rework. Prior transitions remain attached to their
attempt. A durable pause stops new bindings, delegations and first offers.
Acknowledgements, reports and reconciliation continue during a pause. A
resume names the exact pause it clears. A report leaves the native evidence-based acceptance policy in force.

A binding authorizes a local handoff under the existing host's permissions.
Source checks do not attest provider authentication, subscription billing or
sandbox containment. No automatic provider invocation, terminal paste or paid
overflow is needed for pull. An externally hosted client requires its own
workspace-scoped worker grant. The existing external reviewer grant retains
its reviewed artifact scope.


The native executable resolver also checks the effective provider configuration
directory, home and configured XDG directory, including symlinks and missing
leaves. A project-local override leaves discovery unavailable before the
provider starts. Native configuration outside the workspace is trusted by
the local operator. The launcher can reuse the same absolute executable and
sanitized helper search path.

### Approved harness evidence in Compass

On Unix, the background reader and CLI resolve project requirements through the
workspace's operator approval history. The approved revision supplies objectives and
gates. The editable proposal is validated separately and reported as matching,
changed, missing or unreadable. A read or trust failure on the approval record is
visible. Standard workspaces continue to use local project files.

The Brief reports the latest recorded leadership and provider changes alongside
recent historical outcome decisions. The JSON projection includes the revision,
timestamps, operator reasons and digests for checklist files, run sources and
reviewed artifacts. Earlier reviews can refer to older bytes at the same path.
Opening a path shows its current contents. The existing acceptance command can
revalidate it against the historical receipt.

The Compass worker observes the protected file's Unix change time. Both Brief
synthesis selection and recommendation actions validate against the same approved
workspace snapshot as the report. A change to the protected history invalidates
the earlier synthesis. Neither reading a report nor refreshing it starts work.

### Assign Compass recommendations to an approved revision

A recommendation request verifies the displayed revision, rechecks the recommendation, and links a shared To-do. Its pin includes the specific recommendation criteria and dependencies. A stale revision blocks admission. Worker binding, completion and operator acceptance retain separate receipts. The Brief can display scheduled work and historical acceptance.

### Parallel work in separate checkouts

The scheduler checks every live worker’s pinned limit, the current contract and the incoming strategy inside the approval lock. It enforces unique checkout ownership, stage prerequisites, required capabilities and bounded attempts. The owning lead retains responsibility for any provider-managed helpers.



### External worker participation over local stdio

On Unix an operator can grant one participant a lead, worker or combined role for
one canonical workspace, approved revision and registered checkout. Declared
capabilities constrain assignment. The local approval history stores the scope,
grant generation and revocation time. A private, single-link credential file in
the protected user settings directory carries the bearer. Setup points the
client launcher to this file. The setup command and client configuration show
only its path. Issuance installs and syncs the private file before publishing its
digest. Repeating the same issued scope recovers its path. Revocation is durable,
and a new grant with the same participant name has a different identity.

The shared task binding accepts either a native broker process generation or an
external grant generation in either role. Every action checks its caller against
the bound role and generation. Mutations check revocation under the same lock as
delivery. Both use the same pinned To-do, checkout claim, dependencies, pause
control and delivery history. The first successful pull records the offered
state before returning the scoped handoff. Reconnection cannot replay it.
The worker can finish with an immutable short result and up to three
workspace-relative artifact references. Either bound participant can read its
attempt's result after reconnecting. The response identifies the worker as the
source. Only the acceptance service verifies evidence and records approval. The external client initiates its own calls. A local grant conveys
no control of its host process, billing or filesystem sandbox. Workspace files
and MCP input cannot issue a grant. A process with unrestricted access to the
operator's Unix account can still read its credential files and change local
settings. Isolate that process with separate OS permissions when needed.


### Synchronizing reported implementation into a leaf To-do

Schema 11 records the intended native To-do update on the reported assignment
before attempting the append. The operation references the workspace, revision,
To-do ID and attempt. It witnesses the exact native journal prefix and To-do
number. The `finish_leaf` event updates a single leaf only at the witnessed
event ordinal. A new child or an intervening append leaves the project state as
the native authors recorded it. The operator can inspect `todo_update` and use
`harness native sync-todo` to recover an interrupted write. Finding the
original operation after a restart acknowledges it without appending another
closure. Releasing the attempt fences further writes.

The implementation report survives a skipped or failed To-do update. The
acceptance receipt still requires independent evidence from the configured
gates. Existing histories without an intent keep their original native To-do
state. Older readers of the native To-do log skip its new event. The current
To-dos view supplies its journal cursor for incremental replay.

### Setup you can steer, and an agent that proposes

Setup no longer prints the proposal's JSON and asks "Save? yes". It shows the harness in plain
words, in short lines a narrow side pane shows whole (`cellix::harness_setup::summary`): the
objective, the project's own criteria, the kinds of work and how many checks they add, the
workflow and its stages, and the roles it will add with their agents. Numbered changes edit the
proposal in place (`harness_setup::change`); one that leaves it invalid is undone and says why.
`yes` saves and Enter cancels, as before, so a script that piped `yes` still works. The library
module is shared with the Project setup page.

Setup on a workspace with a saved draft opens that draft, and its changes are saved over it only
while the file is still the one loaded (`harness::replace`); someone else's edit meanwhile is
refused, not overwritten. On a harness approved as it's saved, setup goes straight to its last
step, where the lead is started or restarted (`start claude`, `restart codex`); there is nothing
to review, and Manage harness is in the Agents tab. (A first version sent it to Manage, which
cut off starting the lead from setup; the lead-start tests caught it.)
Without a terminal (a script) setup says what it said before.

`harness setup --from FILE` opens a proposal written elsewhere in the same review, with the
proposer's reasons from `FILE`'s `.reasons.json` sibling shown as "why:" under each choice.
`harness offer FILE` asks the Cellix serving the folder to open that on its Project setup page's
Review (below; it opened the terminal's review in the side pane at first); the file
must be a valid proposal inside the workspace. The built-in Harness Architect role reads the
project, writes `.cellix/harness-draft.json` with `harness preview` and its reasons, and offers
it; it saves and approves nothing.

### The Project setup page

Setting up a harness is a page, a tab of its own as Settings is, laid out from the approved
Setup and Adopt boards. The server's `setup_page::Page` keeps the proposal, launch handles
and records needed to approve a change. It gives the renderer the words and choices in
`cellix_wire::setup::Shown`. The shared layout in `cellix_components::setup_page` borrows the
window's text boxes, focus and scroll position for drawing and hit testing. The frame window
handles input in `app/setup_ui.rs`. **Harness: Set
up project**, **Workspace: Adopt harness**, New Workspace's "Set up a project harness" tick
(a choice of its own beside "Start a git repository", each saying what it does, with the whole path
the folder will be made at shown under the offer) and an agent's `cellix harness offer` all open it; `cellix harness setup` stays the
terminal's way, for SSH and scripts, unchanged.

- **Where it opens.** A workspace with a saved draft opens on its Review ("Draft saved, not
  approved"); one approved as it's saved opens its Review to read, with Manage harness in
  place of Approve (changing an approved harness is Manage harness's, as before). With nothing
  saved, Set up project opens the questions and Adopt harness first offers two ways: **Scan
  with an agent**, recommended where Claude Code or Codex is installed, and **Answer the
  questions**. A `.cellix/harness.json` Cellix can't read opens nothing, and the bar says to fix
  or move it.
- **Scan with an agent** starts the built-in Harness Architect role in the side pane as the
  +'s Roles start one (`start_role`), on Claude Code, else Codex. The card says "reading…" while
  its session runs, and the page can be left; a session that ends without offering says so.
  Its `harness offer` opens the Review with the proposal and its `.reasons.json` reasons under
  each choice, a reason that starts "A guess:" in the attention colour.
- **The questions** are filled from `assessment::assess`, as the terminal's are: the kinds of
  work it suggests are on, with "Cellix saw: …" saying why. Step 1 asks the objective, the kinds
  (Engineering, UI, Science as toggles; for Science what it delivers) and the criteria; step 2
  the lead and the workflow, the one the kinds call for picked until the person picks another.
  Science's choice has **Experiments** first, as the terminal's has, beside the board's
  Publication, Production and Both: science that delivers neither is a harness of its own.
  Enter in the objective's box goes on; a criterion's box takes one at a time and closes on an
  empty Enter or Escape.
- **The Review** says the harness in words, from `harness_setup` as the terminal's summary does,
  and every part changes in place through `harness_setup::apply`, the typed change the
  terminal's numbered changes are now parsed into, so the two can't drift: the objective (Edit),
  each criterion (×, Add a criterion), the kinds, the workflow with its stages as tags and
  arrows, the lead, and each role's agent but the lead's. A change that would leave the
  proposal invalid is undone and says why, in the error's colour, under the heading; one that
  isn't possible (Engineering off while UI needs it) says so and changes nothing. The checks are
  the catalog's gates in a few words each, with the kind that adds them; a gate a project's own
  catalog adds is shown in its own words. The board's "Saved in .cellix/roles" line is left out:
  approving writes no role files yet, and the page says only what's true.
- **Its state** is a tag at the steps' end: "Draft, not saved", "Draft saved, not approved",
  "Changes not saved" (a saved draft changed here), "Proposed by Harness Architect" or
  "Approved".
- **Save draft** saves a new draft, or saves over the one it was read from only while the file
  is still that (`harness::replace`), as the terminal does. **Approve** saves first, then
  approves as `cellix harness approve` and setup's `activate` do, through the same
  `harness_setup::activate` (Compass tracking, then the revision). With **Start the lead** on,
  the lead opens as setup's `start claude`/`start codex` does (`lead_start::request`), on a
  thread, since it waits on the workspace's broker; a Recommended lead is Claude Code, else
  Codex, as installed. What the broker answers is said under the heading.
- **The foot** stays at the sheet's foot while the page scrolls: a row of air with its rule,
  the buttons, and a row under them, so neither the rule nor the sheet's edge is within 8 px of
  a button. Cancel or Back on its left, one filled button on its right. The Review's foot is
  Back for a new project's (to the team, the answers kept from what the Review changed) and
  Cancel for a draft or a proposal, which have no questions behind them; a proposal also has
  Scan again.
- **Keys.** Tab and Shift+Tab go through every control, scrolled out of sight or not, then the
  foot's, the page scrolling to the one with the keyboard; the arrows do too outside a box.
  Enter or Space presses it, and Escape closes a box opened to add or edit, otherwise the page,
  writing nothing. The mouse presses what it's on; the wheel scrolls; × or a middle click on the
  tab closes it.
- **Narrow.** Under 52 columns the Review stacks each label over its value, a role's agent
  goes under its name, a row of choices too long for its row puts each on a row of its own, and
  a foot that doesn't fit takes two rows; every control stays reachable
  (`a_narrow_page_keeps_every_control_reachable`).
- **A role's agent** is a row of three: **As lead**, Claude Code, Codex. A role that names no
  agent runs on the lead's, and with only the two the board drew, neither was lit
  (`harness_setup::AS_LEAD` clears a role's own; the terminal's change 6 still takes only
  `claude` or `codex`).
- **A guess** is in the board's peach (`setup_page::guess_colour`): the dark theme's attention
  colour is a block's red, which beside an agent's suggestion read as an error.
- **The look, after the ui-expert's review.** Labels take the dimmer of the two quiet greys in
  both themes and headings the stronger (in the light theme the gutter's grey is the darker,
  and labels read as strong as their values). Buttons of words alone (Cancel, Back, Edit, Add a
  criterion) are as wide as their words, which stand on the column, with 5 px of air only under
  the pointer; one stood three columns left, past the sheet's edge. The foot's controls are
  lowered a quarter row, midway between the rule and the sheet's edge. A workflow's stages
  wrap by their ink, not their letters, with an arrow, not the tree's chevron, leading a stage
  that wraps. Tags are half an airy row tall. The first screen's cards carry a chevron, the
  recommended one ringed as it opens so Enter takes it. A row of choices keeps Settings' style
  (a track with the chosen one filled), not the board's chips, so the two pages' choices are
  one control; on pixels a choice is never fewer columns than its letters, so the screen's
  text says it whole.
- Approving in tests writes under a home folder of the test's own (`settings::TEST_HOME`,
  per thread), never the person's.

### Starting the native lead from a reviewed survey

On Unix the operator can pair activation with a grant to open a single idle Claude
Code or Codex session through the selected workspace’s existing broker. The grant
is scoped to the canonical workspace, approved revision and chosen native client.
The first explicit choice creates the normal leadership transfer receipt. A paused
harness, an unavailable provider or a conflicting established lead stops the launch.
The CLI holds a random one-use token. The machine-local revision history keeps its
digest, attempt number, state and observed process generation. MCP callers cannot
make this grant. As with other machine-local operator settings, programs already
running with unrestricted access to the operator’s account share its trust boundary.

The broker checks the installed client’s sign-in method in a clean temporary
directory, using `claude auth status` or Codex app-server `account/read`. API login,
conflicting credential or endpoint environment settings, disabled agents, unverifiable
model pins and missing clients block opening. Cellix preserves native approval prompts
and supplies the approved revision identifier to the native session. The SessionStart
hook resolves that historical revision in the same workspace and counts its pinned
work. A missing or malformed marker produces a context-unavailable notice. The session's
first turn is its role (`roles::first_turn`), never a work package: its work comes from
what the person types to it next, or from its inbox where something was assigned. Until 8
December 2026 no prompt or model turn was submitted, which left the lead idle in a blank
tab. The login observation does not measure credits,
remaining quota or provider overage settings. User-initiated turns follow native
account and permission settings. See [Claude’s sign-in settings](https://code.claude.com/docs/en/settings-reference#forceloginmethod)
and [Codex configuration](https://developers.openai.com/codex/config-reference/).

The broker records its intent before opening the terminal. It records the actual
held socket generation and, when available, the child PID after the host opens.
Repeated setup shows the receipt. An explicit restart checks for a later machine
boot or OS-confirmed termination of the original process. A stalled preflight can
be superseded before dispatch; its old token can never open a terminal. An ambiguous
launch without a known PID stays blocked until a later boot. A disconnected broker,
confirmed process opening, and confirmed hook readiness have distinct meanings.

### Independent review before outcome acceptance

The survey chooses a single lead for ordinary engineering and visual work and adds
a separate reviewer when the selected modules require independent evidence. The
operator can choose native delegation when their provider supports it. A saved or
imported proposal retains its embedded workflow version.

The independent-review template in version 2 permits its reviewer to pull work
when the implementation stage has been reported. A report comes from the current
worker acknowledging and finishing the pinned assignment. Its witness covers the
To-do's identity and relevant history. Closing work preserves that witness.
Reopening or changing its scope invalidates it. A current operator acceptance also
satisfies the reported condition. Unconditional and completed dependencies retain
their acceptance requirement. A report authorizes the reviewer to inspect the
available evidence. The acceptance decision remains with the existing gates.

### Scheduling Brief recommendations

On an approved harness, the Brief's per-recommendation action and its bulk button
read **Schedule work** and **Schedule selected** instead of Request work. Either
opens `cellix harness schedule-brief REVISION ID…` in the workspace's terminal,
where the operator sees and confirms each step; nothing is scheduled from a click
alone. Each recommendation first becomes, or rejoins, its shared To-do under the
displayed revision, exactly as Request work does. The command then picks the
sessions: the lead's live broker session, and for a stage whose role needs a
separate session, a connected worker matching the role's provider preference in
order, skipping providers reported unavailable. A fallback to another provider is
said with its reason before confirmation. Several candidates are listed for an
explicit choice. Declared capabilities stay unverified and must be confirmed.

The confirmation shows the task, outcome, revision, acceptance checklist, binding
and routing reason, and that no additional provider turn is requested. Approval
binds and schedules in one transaction: the binding records
`operator_scheduled_at`, matched to its Delegated event, so a replay keeps who
delegated and a receipt without its handoff is rejected. The worker pulls the
assignment from its existing turn, as with other native delivery. A strategy with
a pinned model is refused, since the running session's model and effort can't be
verified. A recommendation that can't be scheduled stays a To-do and is listed as
awaiting assignment. The broker answers a `Roster` request with live sessions'
names and providers only.

### Managing a project's harness

**Harness: Manage project** in the palette, **Manage harness** on an approved project's
Brief, in the Agents tab and on the approved harness's read-only Review open **Manage
harness**, a step of the Project setup page (`setup_page::Step::Manage`, read and recorded by
`harness_revisions::manage`), in place of a terminal (decided 7 December 2026: the person
pressed Manage harness on the page and landed in a prompt to type actions into). It shows
whether work runs (or is paused, by whom and why), taken from the sessions as well as the
record (decided 13 December 2026: "Running" in green showed with no lead open and after the
lead didn't start): "Not started: open the lead", "Starting the lead…", "Lead failed to
start", "Working on #2" from the work given out and not reported, "Paused by you", and
"Running" only with the lead open and nothing out. It speaks in
plain words (since 13 December 2026, to-do #60): when the revision was approved, from its
first coordination record, not its hash; "availability unknown", not "not reported"; "Done 0
of 1", not "pinned to-dos"; no probe codes in what a failed start says. Then who leads and
the first fallback lead,
each agent the harness can use with its reported availability and the last reason given, and
the approved revision's evaluation: reviews assigned, passed, with changes asked and waiting,
pinned to-dos accepted, cost per accepted outcome, and the evaluation's suggestions.
**Pause…**, **Resume…**, **Move to …** and an agent's switch never act at once: the page's
foot asks the question, says what it does and takes the reason, which is required; its
button is the confirmation the terminal asks to be typed, and records the change through
`run_control::record` or `leadership::record` against the approved revision and the
coordination sequence it read. Moving the lead records who leads and starts nothing. An
agent nobody has reported on counts as usable, as the scheduler has it, so its switch rests
on. `cellix harness manage` stays for terminals, SSH and scripts, Unix-only like the broker.

**Now on top, settings folded** (decided 14 December 2026, to-do #61, from the approved
board `ManageNow` option A; option B, tabs with Now in front, was turned down): today's work
sat among Pause, Move lead, the agent switches and Replace/Remove, every button alike. The
page now opens, under its title, on a **Now** card: the lead with its agent's mark, name and
what its tab is doing ("working", "free", "not started", "failed to start") and **Go to its
tab**; **Doing**, the first piece of work out and for how long (`manage::read`'s `doing`, from
the binding's scheduled time); **Next**, the next to-do To assign would give and whether it's
ready, after another, or waits for the lead; and one filled button for the next press, with
what it does beside it: **Start the lead** while the lead isn't open; **Retry** with the cause
in the person's words (`lead_start::explain`) and a quiet **Start in …**, which asks
the lead's move in the foot with the reason filled in and starts the lead once confirmed;
**Give #n to …** when the next to-do is ready and its taker (the role's own tab for a stage
of its own, else the lead) is open and not working, which asks in the foot as To assign's
press does; **Resume…** while paused; none when nothing waits on the person. Under it
**Team**, one row a role: its agent's mark and name and what its tab is doing, a role of the
harness's own saying it opens once the lead starts, and a role of the person's own that isn't
open its **Open in …**; then To assign; **How it's going** on one line ("Done 0 of 2 · 0
reviews · cost not recorded", "· nothing given out yet" before anything is); and **Harness
settings**, a row that folds and unfolds, holding Work (State, Pause, Resume), Who leads, the
agent each role of the person's opens in (the picks Team's rows had), Agents it can use and
Replace or remove, each as it was. The checkboxes and **Open N sessions** went: Start the lead
opens the harness's roles after the lead, as Open did with them ticked, and a role of the
person's opens by itself.

**Team** (asked for 8 December 2026: opening each role by hand was too much work) lists the
approved workflow's roles, the lead first, then the project's, the person's and the built-in
ones but the Harness Architect; a stage the lead's own helpers run isn't a tab and isn't
listed. Each row is the role, its agent and what its tab is doing (until 14 December 2026 a
checkbox, what the role does and the agent picked beside it). The agent it opens in is Claude
Code or Codex, as installed, picked under Harness settings and kept machine-wide in
`team_agents`, first from the role file's `agent:`. The Agents pane and its + menu use the same installed
pick for the role's mark and next launch. Changing the pick leaves role files and running
sessions alone. The lead's row in both places follows the approved harness's lead:
moving the lead is what changes it. **Start the lead** (until 14 December 2026, **Open N
sessions**) opens the lead and then the harness's roles not running:
the lead through the broker as Approve starts it (`lead_start::request`, again after one that
ended, or over one whose check never finished), the others with `start_role` and their files'
words. With the lead ticked it starts first, and the others open only once it has (decided 13
December 2026: the lead failed to start and the reviewer opened anyway, to wait on work
nobody could give it). What the press came to is said under its button, where it was
pressed, not at the page's top, out of sight with Team in view: a lead that didn't start says
which roles weren't opened, the cause in plain words and the next step
(`lead_start::explain`: the credential variable that's set, by name, the sign-in that isn't a
subscription, the program not on the PATH), and the same button tries again. Who leads is
recorded before anything that stops only this start (a model pin it can't check), so a lead
opened by hand from the lead's role is given work all the same. A role already open says it's
running instead (the lead by its `harness-lead-` tab or a tab opened from the lead's role in the
Agents tab or the +, the others by their member's role, whoever started them, and the tabs Team
opened, `Agents::team_tabs`; see "A role is a label" below),
so a press never opens one twice, and Assign gives work to the lead's tab in that order. Opening sessions assigns nothing.

**A role is a label, never a right** (#198, decided 22 December 2026). The person started the
lead alone and asked it to start the harness; it started the reviewer with `cellix agent run`,
and the page didn't know it, as only Team's own Open recorded which tab was which role. The
link now lives with the agent: `cellix agent run --role STEM` records the role in its member
record (`hold::Member::role`, written with its host's notes once, as it starts), and
`cellix agent role NAME STEM|--none` says it after, in a file of its own beside the socket
(`hold::ROLE`, written whole then renamed, never the notes in place, which hold the host's
token). `hold::role_of` reads the one linked since, else the one it started as; a restarted
Cellix, a window joining a server and a resume (#199) take it with the member (`member_of`), and
it goes aside with the notes when the host stops. Manage harness's Team, its Open and Give find
a role's agents by it (`App::role_sessions`), helpers with no tab among them; two agents with one
role are both shown, "2 agents · Give picks NAME", Give taking the newest. A role started with
no task is given its role's words, as Team's Open gives them (`roles::role_words`). The lead is
told how, with the roles listed, in its first turn rather than its file
(`roles::starting_roles`), so a lead approved before is told it on its next start with no
approval again, and the files approval wrote stay its own, which taking the harness off relies
on. An agent that starts another without `--role`, where the harness has roles, is told them in
the same call's answer (`note`), and the agent starts all the same; nothing is guessed from a
name, so an agent nobody said is a role stays unlinked. The role is only what the page and
Give show an agent as: nothing an agent may do depends on it, and no grant or approval follows
from it. `--role` and `cellix agent role` refuse the lead's role (only Cellix starts the lead),
the lead on the page is never found by a role, and a native worker's membership check leaves
the role out, so a link made later never changes what it may do. The person links one on the page
as well: a harness role nobody is offers **Link an agent…** beside its Open while an agent other
than the lead runs. Its menu lists only agents a press links: each by its tab's name, as the
person knows it, with what it's doing and who started it, or the role it is now. One that's another role
moves, with no unlinking first, as a label needs none. The lead, ended agents and terminals
aren't listed: a list shows only what a press acts on. A linked role's row has Unlink, and the
agent runs on.
Whoever links one, the folder's broker for every agent's call or a window for the page, it's
kept only beside the host, so every Cellix and the broker read each agent's kept role again
about once a second (`team_core::reread_roles`): a page open while the lead linked its roles
showed nobody until the tab was joined again. A role Team opens itself is kept there too, so the
broker lists it and a restart knows it. Before the harness is approved there are no roles:
`--role` and `cellix agent role` refuse, saying to link it once it's approved and how; nothing
links by itself on approval.

A lead's start holds a lock file beside the approval record until its host is recorded, and says in it
when a host is about to be started. If Cellix ends before that, the next press opens the lead again. If
it ends after, the lead may run: none is opened, and the page says so, why, and what helps. A host that
answers by the lead's name proves nothing, as it may be another attempt's.
The broker checks the native account before passing a lead start to the desk.
Only a lead start allows for the bounded account check as well as the ordinary
reply time. Opening Manage from Review keeps that start in progress. For a
blocked start, the matching action opens a terminal on that machine, Agents
for a manual launch or inspection, or Settings for a disabled provider.
The account, model, leadership and duplicate-session checks still apply.

**Work starts two ways, both first-class** (decided 13 December 2026, replacing the 8 December
design in which the lead pinned work and waited for the person to assign it: in adpilot the
lead pinned #1 and #2, said "Assign #1 first … once one reaches my inbox, I'll start", and sat
waiting, which the person read as the harness depending on tasks, against what they had asked
for; in their words, "if I want a task to be covered I can assign it explicitly or I can prompt
the lead to work on it"). Typed to the lead in its tab, the work starts with no to-do, and the
lead hands parts to the other roles. Assigned from To assign, the session is told at once to
start on it (see To assign below). Nothing waits on a to-do unless the person chose to assign
one. For the prompt, the state of the art agrees: Claude Code's agent teams start from a natural-language
prompt to the lead, which spawns teammates and writes the shared task list itself
([agent teams](https://code.claude.com/docs/en/agent-teams)); Codex orchestrates subagents
from the prompt with no board ([subagents](https://learn.chatgpt.com/docs/agent-configuration/subagents));
the Agents SDK's triage agent takes the user's message and hands off
([handoffs](https://openai.github.io/openai-agents-python/handoffs/)); Magentic-One's
orchestrator turns the user's task into its own ledger
([Magentic-One](https://microsoft.github.io/autogen/stable/user-guide/agentchat-user-guide/magentic-one.html)).
Task-first tools (Vibe Kanban, CrewAI's crews) are the minority, and session managers such as
claude-squad have no lead at all. Cellix differs from the first group only in opening the
roles itself, from Team, so the person sees and picks each one. The broker opens the lead with
its role as its first turn (`roles::first_turn`: the role file's words, the person's if they
changed it, then to start on what's in its inbox, and with nothing there to say where the
project stands, what it would do first, and ask the person what to work on: typed to it, or
assigned). Its role names both ways and says to start on either at once: work typed to it
needs no to-do, and comes from what the person says or, left to it, from the plans, progress
notes, open to-dos and contract; a to-do assigned to it, which Cellix tells it of, goes through
its inbox. It may give the other roles parts with `cellix agent send`, `wait` and `read`, where
a separate context is worth it (since 17 December 2026 its call, not a rule: see "The harness
gets out of the agents' way" below); to-dos are optional,
pinned with `cellix harness pin` for the person to follow and assign, and it never holds back
work it was asked for until one is assigned. The other roles take work the lead sends them, the
person types or the harness assigns, and answer whoever sent it (reversing 13 December's
"through the harness, never by message", which the reviewer had used to refuse the lead's
review). A role file approval wrote with the old words is never written over: what a session
is told has them put right (`roles::prompt_first`, for the lead's first turn and Team's
roles), and a file the person changed is told how work starts now after its own words. Team
says both ways where work starts: with the lead open, "Tell the lead what to do in its tab, or
assign it a to-do below"; before, that Open starts it first. Assigned work flows through the
inbox, delegation and review stages as below.

**To assign**, optional, lists the to-dos pinned to the approved revision that nobody has (no binding,
or one let go), still as pinned and open, whose workflow stage, where one is linked, is ready
(`manage::read`'s `work`), in the order they were made, each with its number as the lead
names it ("#1"): the pins are kept by id, and on 13 December 2026 the top row was #2, which
the person assigned believing it #1. A to-do's owner doesn't keep it from the session it's given to
when it's still the owner it had when pinned (asked for 10 December 2026: the lead made its
work with `cellix todo add`, which names its agent, "Claude Code", the owner, and Assign
refused every one as having another owner): pinning gives it to the harness, whose bindings
say who has it from then on (`Pin::taken_by`, in the scheduler and in finishing a leaf). One
whose owner changed after the pin has been taken since, and is refused naming who took it.
**Assign…** asks in the foot, with no reason box (the scheduler keeps
who and what, not why), who takes it: the recorded lead's live tab (a `harness-lead-` one
first), and for a stage of its own the tab Team opened for that role, else one of the role's
preferred agents, else any other agent not marked unavailable. The question and what it came
to name each tab as the person knows it, "the Project lead tab" or a role's ("the Reviewer
tab"), never the broker's `harness-lead-ed7a41364c1b`. A lead only preferred, never
recorded, can't delegate (`leadership::permits_binding`), so the page says to open the lead
first, which records it. The foot's button is the person's confirmation that
`cellix harness native schedule` asks to be typed, the role's capabilities named in it: it reads
both sessions from this window's tabs (`scheduler::Session::observed`) and records the binding
ready to pull (`scheduler::prepare`, `schedule`), then types a note into the tab that takes it,
as `cellix agent send` would: the work itself, what done looks like, the pace and the command
that reports it done (`manage::assigned_note`; until 17 December 2026 the lead was told to read
its inbox and hand the work on, to start on it now). That
note waits up to ten minutes while the person types in the tab (it waited 120 s and was dropped
unseen until 13 December 2026), and whether it reached the tab is said under To assign, with
what to tell the lead where it didn't. What the press came to, given
out or refused, is said under To assign's rows, where it was pressed, and the question goes;
a refusal because the revision takes no more work at once names the work that's out and says
to tell the lead in its tab instead (`manage::not_assigned`). With nothing pinned and nothing out, To
assign says that the person or the lead pin to-dos there to assign: no longer that the lead
pins work for the person to give out, which read as the harness waiting on to-dos. The page reads the harness again every two seconds while it
asks nothing, so what the lead pins shows as it pins it. The Brief's **Schedule work** now pins its
recommendations (`compass::request_recommendations`) and opens Manage harness on them, in
place of a terminal tab of `cellix harness schedule-brief`, which stays for terminals.

Its last section, **Replace or remove** (asked for 8 December 2026: start from scratch, with
the agent re-reading the project or the questions, or take the harness away entirely), asks
in the foot the same way. Both take the harness off through `manage::remove`, against the
approved revision the page read: the machine-local approval record is moved, never deleted,
into `harness-revisions/removed/` beside the records, wrapped with when and the reason, so the
workspace has no approved revision, as one never set up has none; then `.cellix/harness.json`
(or the root's legacy file), the Harness Architect's draft and reasons, and the role files
still exactly as an approval of any revision wrote them are deleted. A role the person changed
is theirs and stays. Compass keeps tracking the project, and agents already started keep
running. **Replace…** then opens setup's first screen, to scan with an agent or answer the
questions; **Remove…** closes the page, and its confirm button is the one in the error's
colour (`Weight::Danger`).

In a terminal, `cellix harness manage` shows
the objective, lead, whether work is running or paused, each provider's reported
availability and the approved revision, then takes one action: pause, resume,
transfer leadership, mark a provider available or unavailable, or show the
revision's evaluation. Each goes through the existing control and coordination
commands, against the approved head and the observed coordination sequence, with
the same reason and confirmation they ask for on their own. It is Unix-only, like
the broker it talks to.

### A plan's steps given out at once (decided 14 December 2026, to-do #24)

An approved plan whose steps say which wait on which is given out to the harness's roles, the
steps that wait on nothing together and the others as what they wait on finishes: Cursor's
Build in Parallel runs a plan's independent steps at once, and Claude Code's agent teams
unblock a task "when a teammate completes a task that other tasks depend on"
([agent teams](https://code.claude.com/docs/en/agent-teams)). `crate::fanout` reads the plan
and decides; `app::fan_out` gives the steps out and follows them.

- **Which plans.** A workspace with an approved harness, a plan answered with Approve (on its
  bar, the Task page or the palette), and numbered steps (list items at the margin, or headings
  "Step 3: …") of which at least one says what it waits on ("after step 1", "depends on 2 and
  3", "waits on #2") or that it waits on nothing ("independent", "in parallel"). A number
  followed by an amount ("after 2 minutes") isn't a step, and a plan whose steps wait on each
  other round in a circle isn't given out. Where a plan has more than one numbered list, the
  first that says what waits on what is its steps. A plan that says nothing of order goes to
  its agent as before.
- **Which roles.** The tabs Team opened (`Agents::team_tabs`), but the lead's, which gives the
  work out, and the agent that sent the plan where its hooks say which it is: open, not working
  or asking, holding no step, and not resting after one it didn't take. A step goes to the role
  it suits best: one it names ("(Tester)") or whose work it's about (its stages, or its name's
  root: "review" for the Reviewer, "test" for the Tester), and such a step waits for that role
  while it's busy rather than go to another; any other step goes to a free role, the reviewer
  last. Steps suited to a role are placed first, so a general one doesn't take it.
- **Done.** A step is done when the role holding it ends a turn begun after the step went in
  (`Team::turns`, as `cellix agent wait` reads it), and stopped where that turn ended on an
  error; what waits on a stopped step stays waiting, for the lead to settle. A role whose tab
  closes gives its step back to Waiting, for the next free role; one whose message wasn't taken
  (the person kept typing there, it closed first) does the same and rests thirty seconds.
- **Never twice.** A step leaves Waiting only to be sent, is held by one role, and a role holds
  one step at a time across every plan given out: the two bugs the harness had before were work
  handed out twice and assignments stuck on nobody. A paused harness gives nothing out until
  it's resumed. Nothing is kept past the window: a step out when Cellix quits stays with its
  role, and the lead knows of it.
- **Who's told.** Each role is typed its step, where the approved plan is kept
  (`.cellix/plans/NNN.md`) and how it works with the others. The agent that sent the plan is
  answered with what went where and not to do those steps itself: `cellix plan` prints it after
  `Approved.` (the socket's `approve` line carries it after a tab, `Decision::Handed`); through
  a hook, whose answer can't carry it, it's typed into the agent's tab. The lead hears, in one
  note per change, which step finished (and `cellix agent read NAME` for its report), which
  started, and where the rest stand; at the end, that all are done and to have the work
  reviewed. The status bar says it in plain words: "Steps 1 and 3 started together: they don't
  depend on each other." The lead's role tells it how to write such a plan.
- **Where it shows.** The plan's bar, while the plan waits, grows two rows: what approving does
  ("Approving starts steps 1 and 3 at once on free roles.", or to open roles in Manage harness
  first) and the choice below. Manage harness's Now card has the steps under **Doing**
  (until the Now design merged, a **Plan** row under Work's State): which tab holds which
  step and what waits on what, then quietly what started together and how the roles work. Both are lines of their own, apart from the page's layout.

### Subagents or a team, per piece of work (decided 14 December 2026, to-do #25)

Claude Code draws the line this way: "Use subagents when you need quick, focused workers that
report back. Use agent teams when teammates need to share findings, challenge each other, and
coordinate on their own"; teams cost more, as each teammate reads more, and suit research,
review and work whose parts meet rather than sequential steps
([agent teams](https://code.claude.com/docs/en/agent-teams),
[Addy Osmani](https://addyosmani.com/blog/claude-code-agent-teams/)). Cellix offers both for each
piece of work it gives out (`fanout::Mode`), subagents unless the person picks a team, and the
next piece starts from subagents again:

- **Subagents**: each role reports only to the lead and doesn't message the others. A plan's
  step tells its role so, and to end its turn with a short report, which Cellix tells the lead.
- **Team**: the roles message each other through Cellix's agent messaging (`cellix agent
  send`). A plan's step names the roles holding the other steps, and as a step starts, the
  roles already on the plan are told who joined. They still tell the lead when they're done.

The choice stands where work is given out, with a line saying what it changes: on the plan's
bar, beside its line ("Each role reports only to the lead." or "Roles message each other
directly."), the bar as wide as its words paint and two cells clear of the sheet's sides, its
two rows over a rule and the verdict under it; and in Give's question (Assign…'s until #58), as **Run as**, left
of its buttons on their row, since giving work out takes no reason; what the question says it
does ends with what the choice changes, and the question's button keeps the keyboard once a
choice is picked. On Manage harness, Now's **Doing** lists a step a row ("Step 1 · Tester tab", "Step
2 · waits on 1"), and State says "Working on steps 1 and 3" while steps are out, lead open or
not (the review of the first pictures: "Not started" stood over a Plan whose steps had
started). Assigned work is handed on by the lead, so the lead's note says how to run it: as
subagents, that the role reports only to it; as a team, the roles open here by name, to message
each other.

### Where a harness is set up (decided 6 December 2026)

A harness is how the agents work in a project, so it's set up and managed where they are: the
HARNESS group in the Agents tab, and the palette. Compass's sidebar offered **Adopt harness** and
**Review harness proposal** beside its views; the person asked whether that was the right place,
and agreed it belongs in the Agents tab. Compass keeps only a fact on the Brief: under its
freshness line, **No harness yet** or **Harness drafted, not approved**, with **Set up** or
**Review** beside it. An approved harness says nothing there; the Agents tab shows it. On the
Brief of the project the workspace is in, the button sets up the workspace's own harness, where
its agents run, as the sidebar's link did. Both it and the Agents tab's **Set up a harness** open
the Project setup page on an existing project's first screen (scan with an agent, or answer the
questions); New Workspace's ticked "Set up a project harness" opens it on the questions.
Approving on the page writes the harness's roles, as `cellix harness approve` does.

A finished catch-up closes its tab once its agent's turn on the Brief's summary is over, written
or not; the tab stays only while that turn runs.

### A harness writes its project's roles (decided 6 December 2026)

Approving a harness (`cellix harness approve`, the survey's `activate` or `start`, and
`activate-strategy` or `rollback`, which approve a strategy) writes `.cellix/roles/<role>.md` for
the lead and each role the approved strategy's workflow names; a strategy with no workflow gets
the lead's alone, `lead.md`. Each is an ordinary role, so the Agents tab and the + list it as the
project's and start it as any other:

- `agent`: the role's first preferred provider that Cellix starts (`claude`, `codex`, `gemini`),
  else the lead's: the recorded logical lead, else the proposed one. With none, it's left out,
  which is the first agent installed.
- `name`: "Project lead" for the lead, otherwise the role's id in words ("Reviewer", "Designer").
- `description`: its stages in a line ("leads the harness: implement, remediate", "harness stage:
  review").
- The body: whose part it is and the approved revision (with `cellix harness revision ID` to
  read it), how it runs (a session of its own, or handed work by the lead), each of its stages
  with when it comes and its outcome, how work reaches it, and the two commands it needs:
  `cellix harness done N` to report assigned work done and `cellix harness report` for what stops
  it, with `--workspace` from a linked worktree (until 17 December 2026, `inbox`, then `delegate`
  for the lead, and `pull`, `ack` and `finish` in order, which still work). It names no task, so
  it stays true as the work changes.

A file already there is never written over, edited or not: approving again writes only what's
missing, so the person's edits survive and a deleted role comes back. Files are written with
`create_new`, which never follows a link at the name, into a `.cellix/roles` made one folder at a
time that refuses a link on the way, so nothing lands outside the project. The approval stands
whatever happens to the roles: one that can't be written is said on stderr, not an error.

### The harness gets out of the agents' way (decided 17 December 2026, to-do #123)

The harness was built for models that needed telling how to work: a lead that had to hand
every part to a role ("Don't start helpers of your own to do another role's part", "Don't do
those steps yourself"), a review of every change before it was called done, five bookkeeping
commands in a fixed order (inbox, delegate, pull, ack, finish), and "at once" in place of a
pace. Anthropic's [Unhobbling agent harnesses](https://claude.dev/blog/unhobbling-agent-harnesses/)
(8 December 2026) measured what such structure costs newer models: required delegation 55% more
per task with no gain, a reviewer on every step 89% more, a booster 11% more, and a hidden,
undersized budget finishing 41% of late tasks where a visible, fitting one finished all of
them. Its advice is to give the goal, the reasons and what done looks like, check finished work
once, show the resources, give a way to report a broken setup, and keep only the structure that
enforces a real boundary or that measurement shows helps. Cellix's harness now does that, and
the person keeps every approval they had (plans, accepting outcomes, pinned models).

- **What agents are told** (`harness_revisions::roles`): how work reaches them; that doing the
  work yourself is usually cheapest, and when another session is worth its cost (parts that
  split cleanly and can run at once, a long search that would crowd its context, a check by
  someone who didn't write the change), its own subagents included; to check finished work once
  against its criteria. A contract that asks for an independent review (science, publication)
  has it once, on finished work, with at most two rounds of fixes before the lead tells the
  person what's open: the stage's cap, kept. Otherwise a fresh read is recommended, not
  required, for a large or risky change (a protocol or file format others read, data or money
  that can be lost, many files at once): by the reviewer role where there is one, which is also
  there for work the person asks to have reviewed, or by a subagent of the lead's own. Dropping
  the required review cost nothing on the eval's small tasks, but an independent review of a
  batch of 0.39.0 found 13 bugs its authors and tests missed, three able to lose work (claude-1,
  18 December 2026); the eval's ledger task, with a bug seeded where the visible tests don't
  look, measures it. No step lists, no boosters,
  and each rule says when it applies and why. `/claude-api prompt-audit` was run on these, the
  assignment note, the plan's fan-out words and the skills, and what it found was acted on.
- **Role files written before** stay as they are, edited or not. A session started with one is
  told the words of now in place of the old (`roles::prompt_first`, which knows each earlier
  text word for word, those of 13 to 17 December in `roles/before.rs`), and taking the harness
  off still recognises them as approval's.
- **One way in, one command out.** Assigned work reaches a session as a message typed into its
  tab, carrying the work (`manage::assigned_note`), the same way the person and other agents
  reach it; work for a role's own session goes to it directly, not through the lead.
  `cellix harness done N --summary … [--artifact …]` reports it done, Cellix taking it through
  the pull, acknowledge and finish the record keeps. The old commands stay, for one release, for
  scripts and role files that name them.
- **Pace** (`harness_revisions::pace`, Manage harness's Harness settings): Take the time needed
  (the default) or Finish fast, and a time limit of none, 1, 2 or 4 hours. Agents are told it
  with their work, and while a session holds harness work, its prompt hook (Claude Code, Codex,
  Gemini) adds the to-do, the pace and the time gone, at most every quarter of an hour
  (`Request::Pace`); Claude Code's hook after a tool call does too, as a long stretch of work
  has no prompt.
- **Reporting a broken setup**: `cellix harness report "what's wrong" [--task N]` records it
  (`harness_revisions::problems`, schema 13 of the approval record) and Manage harness shows it
  under Now, with who said it, when and about which to-do, until the person clears it. A report
  is words, never an instruction: it changes no work, pin or approval. With no harness approved
  there's nowhere to show it, and the agent is told to say it in its reply.
- **Measured**: `harness/eval` runs real Claude Code sessions on the words before and now, on
  the same tasks, and its results are in `docs/PROGRESS.md`.

### A page keeps the file behind it from being edited (0.40.1)

Settings, Compass, Review, Project setup and Task stand over the file, which can't be seen while
one does (`App::file_hidden`). Until the page closes, nothing typed, pasted, pressed or run changes
that file, saves it or runs its code, and the palette and the Comments pane offer nothing that
would. What the person asked for before the page opened still finishes, and Review's own Undo and
building a PDF work, as they are asked for there. One place has the keyboard at a time: a page
opened over the project search takes it.

### What Cellix keeps is the person's alone (0.40.1)

A machine can have other accounts. None of them may read what Cellix keeps for the person, or
choose where it's written.

- **The fence.** Every `cellix` process first closes Cellix's own folders (`cache`, `data` and
  `config`'s `cellix`, both config folders where XDG names another) to 0700, making those whose
  parent is there. The parent, `~/.cache` and the like, is the person's and is never changed. Only
  permissions are taken away, only from a real folder of this user's; one that can't be closed, as
  on a disk that keeps no permissions, is still used, and noted once in `server.log`. Desktop does the same with its own. Because the
  folders are closed, files an earlier version left at 0644 in them aren't swept.
- **One way in.** `private::folder` makes and `private::write` writes what goes below: 0700 and
  0600 whatever the umask, a file as a new one renamed into place. `private::create` is for what's
  written as it goes, as a log. A link below is followed only where this user made it, to a folder
  of this user's, and what it leads to is never changed: a cache on another disk still works.
  Another account's folder or link is refused.
- **The shared temporary folder.** On Linux `/tmp` is every account's. Nothing goes there at a name
  that can be known beforehand, but for `cellix-<uid>`, where the sockets are. Whoever makes that
  first owns it, so it's used only where it's a real folder of this user's. Cellix closes it to 0700 before
  it binds or writes there (`private_beside`), and asks a server in it only where nobody else can
  write to it (`cellix_agent::connect`, and Desktop's own check): one others can only look into
  holds no socket of theirs, so a running server isn't lost for it. A refusal says why and what to
  do (`sockets_refused`), never that no server runs. A scratch folder is `private::scratch`, as `tempfile` alone leaves a folder
  as open as the umask does (0755), unlike its files.
- **Under `sudo`** with the person's home, their folders are used as before, and what's made in them
  is given to their owner, by the open file: left root's and closed, their own Cellix could never
  use it. The start makes no folder there. In a folder everyone can write to, whose they are still
  counts.
- **What can't be read isn't nothing**: a list that's read, changed and written back
  (`private::rewrite`) is left alone where reading it failed.
- **Windows** keeps all of it in the person's profile, which is theirs already: nothing here applies.

### Whose work keeps the machine busy (to-do #381)

`crates/cellix/src/machine` joins a reading of every process with what Cellix knows it started, and
gives what each workspace, agent and job costs. Two rules stand over it.

- **A number is shown only where it was measured.** Processor time is known between two readings of
  the same process, told by its number and its start, and is each process's own: what one used that
  started and ended between two readings is in neither. So a job of many short programs, as a build
  is, is shown too low, and what they used is in the rest of the machine's. What the system doesn't
  say is counted beside the number, which is then a part; where nothing is known there's no number.
- **Work is one session's only where that's seen.** The process that answers at a host's socket is
  the host, as the system says of the connection, and what it runs is its own child in the table of
  processes. A number in a file beside the socket may be another's by now. Where the two don't
  agree, where one process answers for two, or where a host is busy and doesn't answer, that session
  is named as not known, and its work is given to no other. A busy host or server is known by what
  its own process was started as (`cellix session-host <socket>`), never by the file. One
  rule says that something has ended (`found::Look::ended`): it wasn't seen, and the look missed
  nothing. Every process of the table was read, every Cellix process of this user said what it is,
  and every folder of sessions could be listed. Else it isn't known, and is asked for again at the
  next reading. Two limits are fine for showing, and are never proof for a stop: Cellix's processes
  are known by names that begin with `cellix`, and a look for workspaces stands for ten seconds.

Every way a server or a host can be seen, and what's said for it (`machine/seen_tests.rs`, a test a
row). *A part* means that the page says so, and that it's all asked again at the next reading. A process is accounted for only where it's the one that answers:
any other that says it serves the same folder or socket makes it a part. Whose cache a server has is
told once for each process in a look (`Caches`), by what it said itself, else by `HOME` and
`XDG_CACHE_HOME` in its environment; a host's by its socket's path. Links are followed, and where a
path can't be, it isn't known.

| Seen | A workspace's server | A session's host |
|---|---|---|
| Answers, and is in the table | Its cost, with what it started | The session and its cost, where what its notes name is its own child; else named as not known, a part. With nothing under it, the workspace's own |
| Answers, and is another cache's | Not this workspace's, and no doubt | None is asked: its socket is in no list of ours |
| Answers, and whose cache it has isn't known | None shown, a part | The same |
| Answers for two | Neither's, both a part | Both named as not known, a part |
| Answers, and isn't Cellix's | Its socket is in a folder of this user's alone, so it's taken as the server | Named as not known, a part |
| Answered, and is gone from a whole table | Ended | Ended |
| Answered and is gone, and another says it's there | None shown, a part | Named as not known with the other's cost, a part |
| Answers, and another of this cache, or of one not known, says it's there | The first's cost, a part | The session's cost, and the other named as not known with its own, a part |
| Answers, and another cache's says it's there | Its cost, and no doubt | Its socket is another path |
| Another cache's answers, and ours says it's there | None shown, a part | Its socket is another path |
| Hangs, or who answers isn't said | A part, unless all that say they're there are another cache's | Named as not known, a part |
| Refuses or has no socket, and says it's there | None shown, a part | Named as not known with its cost, a part |
| Refuses or has no socket, and only another cache's says so | Not this workspace's, and no doubt | The same |
| Refuses or has no socket, and none says so in a whole table | Ended | Ended |
| Not seen, in a table or by a word that has a part missing | A part | Named as not known, a part |
| Says it's there, and its folder or socket is in no list | A part | A part |
| The same, of another cache | No doubt | No doubt |
| The sockets can't be listed | A part | The folder of sessions can't be: a part |
| Started by a path that leads to this cache by a link | As by the path itself | The same, and what the session started and let go of is its own by either path, where it isn't older than the session |
| A process whose environment names a session that isn't known | | The workspace's alone, however old it is: never a session's or a job's, and never proof for a stop |
| Started after the look | Looked for once more, and then a part | The same |

**Every process has one owner, and what's said to be nobody's is only what's known to be** (#390).
Each that the table has is counted once (`machine::whose`), by the first of these that says:

1. the Linux box it is or is under, the outermost of them;
2. the nearest server, host or held program, itself or over it, in a workspace or in none;
3. whom it, or the nearest over it, was seen to be under at an earlier reading;
4. the session that its environment names, or that of the nearest over it, where it's no older than
   that session;
5. the workspace whose folder it's in, the deepest that holds it.

Where none of them says, and what's at the top of its line was started by a process that's there and
couldn't be read, it can't be told whose it is. All others are Everything else.

- What's in no workspace that's known has one row: the hosts and servers that run and are in none,
  with what they run, and what can't be told. Its name says what it holds, "Cellix sessions not
  placed", or servers, or processes; with any that can't be told it's "Processes not placed", as
  nothing says those are Cellix's.
- What was seen under a session is its workspace's after the session or its host has gone, for as
  long as that workspace is in the list, and else in none. What was under a host in no workspace is
  its workspace's from when that has one.
- A name in an environment is less: another session can have the same socket later. The environment
  is read once for each process, and which session its socket means is asked anew at each reading,
  by the oldest that was seen to hand the name on. Kept are the socket, that oldest, and where the
  name last put the process. This is for showing, and never proof for a stop.
- What's known of a process is kept till a list of all processes lacks it, or its number is
  another's. One that couldn't be read is still there. One that can never be read, as a hidden one
  on Linux, keeps nothing of those that are gone.
- Everything else adds up resident memory for its own readable processes. Shared pages count
  once per process, so the sum can exceed physical RAM. Unreadable processes leave a lower bound. Its CPU is what's left of the machine's, so programs that ran only a
  moment are in it, whoever's they were. It isn't known where something couldn't be read, nor where
  the two, read a moment apart, don't fit.

**A Linux box on this machine**, a Mac, has a row and an area of its own, with what its virtual
machine costs here, and no Stop. It's told by what its process was started as, and by all of its
marks at once (`machine/boxes.rs`): Vitrine's by the path in this user's Vitrine folder it was
started by, its program and its first argument; OrbStack's by its program and its first argument.
The marks count only where the process is still the same one after they were read. Nothing is run in
a box or asked of it.

**What's open here and isn't in the reading** is listed too, in Desktop (`desktop/src/away.rs`): each
with why it has no numbers, and none in any sum. A workspace on this machine that the reading lacks
stands after the workspaces; one on another machine under "On other machines"; and one in a box here
under that box, only where the box's ID says so. Desktop asks its own Vitrine for the ID of the
machine by name (`vitrine inspect --json`, which only reads, 3 s at most), once for each host as a
bookmark spells it, its user too, each time the page is opened, and only where a Vitrine box shows.
No name is proof. Open on its row brings its tab forward; a press on the row picks it.

The Machine page ranks processes, draws areas and reports memory by resident bytes. On macOS
the reader gives both RSS (`resident`) and the macOS footprint (`memory`), which can include
compressed or swapped memory. A much larger footprint is shown separately. The chart compares
shares of measured RSS alone because shared pages can appear in more than one process. A
Linux box shows its host process here. The guest has its own counters.

The Mac headline counts non-purgeable internal pages, wired pages and the compressor.
Alongside it, btop's view counts active and wired pages, with available equal to total less
those pages. Free pages are reported separately. Both calculations use the same sample.
The memory pressure warning and job admission keep their existing rules.
All hosts and servers are asked side by side, a host given half a second and a server at most two
halves, one for what it says and one for who it is. Cellix ends nothing
by itself.

**A job can be stopped from the terminal's page**, once the person has said yes to what would end
(`machine/offer.rs`, `machine/stop.rs`). In doubt nothing is offered, and nothing is sent.

- Stop… stands only where the reading is whole, the job's host has proven itself by its token, the line
  of parents up to the session's program is there now, and each process of the job is this user's and
  a known tool, by the file it runs and where that's installed. One host anywhere that can't be proven
  turns every Stop off. An interpreter, a program cargo built, its tests too, or anything of Cellix's
  turns it off for the whole job, and the job says why in its place. A Linux without pidfd offers none,
  and neither does Desktop, whose reader takes no orders.
- A job is offered whole or not at all, never one of its commands, and all of it has to pass before the
  first signal. That's no promise that all of it ends: once the top was asked, a process that has
  changed is skipped, and what's left after 10 seconds isn't asked. Both are counted in what's said.
- The question names what's asked to end by the files that really run, and is tied to them by a digest:
  where the job runs something else by the time of the answer, nothing is sent, and the person is told
  to press Stop again. The compilers under a build are the exception: they're agreed to as a group,
  "cargo's compilers", and which of them run can change between the question and the answer.
- The first signal goes within 5 seconds of the answer or not at all. It's SIGTERM, to one process at a
  time, the top first, each looked at again right before; never to a group, never SIGKILL, and with no
  second try. What was seen to end, still runs, was skipped or can't be told is counted apart. What
  isn't known to have ended stays in Notifications.
- **What stays open:** between that last look and the signal a process can become another program by an
  exec. On Linux a pidfd holds the process, not what it runs. macOS has no such handle, so in that moment
  the number could be another process's. What a job starts after the last look isn't asked to end.

On frames, and with an older server, the terminal reads the page. From wire 1.107 a workspace
server reads it once for all its state windows that have the page open. The reader runs on a
thread of its own (`machine::Watch`), so one that hangs holds up neither drawing nor quitting. All is read as
the page opens and every two seconds while it's up, and nothing while it's shut. There's never a
second reading beside one that runs, and a slow one skips those that fell due meanwhile. Where the
last was done six seconds ago, however late it was taken, or the thread is gone, the numbers go with their rows and what can be done to
them, and the page says it can't be read; the next reading puts it right, and a thread that's gone is
started again, one at a time. Each time the page comes up is told from the one before, so a reading asked
for before it was left isn't shown as new. The page only looks: the list Workspaces' cards are of, which asks every
project's folder and puts aside what a restart ended, is never read on Machine, whose Workspaces tab has no
number till another was up. The
workspaces are looked for anew at once where a program of Cellix's runs that the last look didn't
know, as a new agent's host, and where one more starts meanwhile
the page is partial till the next reading. The sign in the bottom bar is the App's, which draws the bar in its
server or in its own process: it reads the machine's totals alone, every 30 seconds, and no process
for them (`machine::Gauge`). For the sign, memory runs short, and
stops doing so, once two readings in a row say. The page says at first what its first reading does,
and from then on goes by two as well. A reading that doesn't know counts for neither.

Desktop's page is given the same readings by `cellix --desktop-sessions machine`, a program of its own
that Desktop starts with its own CLI while the page is up. Its first line says the lines' form, and each
after it is one reading as JSON (`cellix_components::machine`), with what the
page shows and what its buttons go by, a session's socket and a job's number: no arguments, and what
isn't known left out. It takes no orders, so nothing can be
stopped through it, and it ends at once as its input closes, which it does however Desktop goes. It's
no word of its own because an older Cellix would take that for a file to open; this it refuses.

Of a command line only this is shown: the program's plain name, what it's told to do where that's on
a list, and the plain name of a script. No option, address or setting. The name of a script, its
file's or the one npm runs it by, is free text the person chose, and is shown as it is: nothing is
promised about what they put in one. Of a process's environment `CELLIX_HELD` alone is looked for, and
of a Cellix server's those two names; nothing of the rest is kept, shown or logged.

## Desktop host

The Rust desktop package is a separate Cargo workspace for macOS, Linux and Windows.
Its window owns machines, workspace selection, appearance and system clipboard actions.
Each project runs the existing client through a PTY. The client keeps its editor,
agents, in-project layouts and local notifications. Standalone Cellix retains its
workspace bar and theme picker. In Desktop, the window bar owns notifications,
settings and close actions. The embedded status bar keeps file and project details.
The gear beside each machine targets a live editor on that machine even with
the shell focused. The window gear opens global Desktop preferences.
Close applies to the selected workspace, machine or window. A verified client
reports running jobs, persistence and unsaved changes. Desktop waits for the
client to resolve save prompts and acknowledge its choice before removing
the workspace. Cancellation stops the sequence.
Shell prompts accept Option plus Left, Right and Backspace as word editing commands.
Agents and full-screen terminal applications retain modified arrow sequences.
Desktop on Unix receives Cellix's compressed RGB tiles over
the PTY and composites them as textures. Pointer events use the same pixel scale.
Shells and Windows ConPTY use terminal cells. The CLI has no dependency on a desktop or graphics library.

Finder and the Dock start an app with launchd's PATH, `/usr/bin:/bin:/usr/sbin:/sbin`, which
reads none of the startup files that put nvm, fnm, asdf, pnpm or `~/.local/bin` on PATH, so
0.36.0 found no agents in Desktop on a Mac where the person's terminal ran Claude Code and
Codex. As VS Code does, Cellix asks the person's login shell for its PATH (`shell_path.rs`):
`$SHELL -l -i -c` printing PATH between two unique markers, so whatever the startup files print
around them is ignored; from the home folder, not a project, so direnv and the like don't act;
with stdin empty in a session of its own. If an interactive prompt exits before the markers,
Cellix tries the login profile alone within the same five seconds. Desktop starts the probe off
the window thread. A workspace opened before the answer is available can ask in its own CLI
process just as a workspace over SSH does. Quoted `~/` entries are expanded against that
machine's home before use. The Agents list shortens the home back to `~` for display only.
Folders an inherited PATH has beyond the system's come first, then the shell's in its order,
then the rest, then guessed folders (`~/.local/bin`, `~/bin`, npm-global, Volta, Bun, Cargo,
mise and asdf shims, pnpm, nvm, fnm and asdf Node versions newest first, Homebrew,
`/usr/local/bin`, MacPorts). Desktop compiles the CLI's
`shell_path.rs` by its path, so both ask the same way. The client is told what came of it in
`CELLIX_SHELL_PATH` (`read`, or `failed:` and why), which its broker, hosts and agents inherit.
A broker started with a thin PATH (nothing but system folders, the guesses and Cellix's own
folder) and no `CELLIX_SHELL_PATH`, as launchd starts one, asks the shell itself. A Cellix
started from a terminal already has the shell's PATH, and a host's program gets PATH from its
job. Where the shell couldn't be read, the guesses stand alone and the Agents tab says so under
Start, in plain words; where no agent Cellix knows is on PATH at all, Start says what it looked
for and where in one row, which a press copies whole for a report. Remote commands and custom
programs are left alone.

A workspace over SSH runs its Cellix as `ssh host 'exec sh -c …'`, a shell that is neither a
login nor interactive, so `~/.profile`, `~/.bashrc` past its interactive guard and `~/.zshrc`
never run, and 0.36.0 listed no agents in a new SSH workspace. One opened through a guest's
console found them: its line is typed at an interactive login shell's prompt, and the channels
it starts later inherit that shell's environment. So a Desktop client (`--desktop`,
`--desktop-pick`, `--desktop-attach`) started with a thin PATH and no `CELLIX_SHELL_PATH` asks
the login shell itself, first thing, and runs with the merged PATH; the broker and hosts it
starts inherit it. A remote client started from a terminal's prompt isn't slowed.

A Unix broker has a random identity for its lifetime. A restored desktop client
requests that exact identity on the attach socket before becoming the front window
(a Vitrine workspace reopened at launch is the exception: see Desktop navigation).
No process starts when a reconnect cannot find that broker. A new interactive open
may start a broker. The client emits a ready report after its first frame. Windows
uses a nonpersistent marker and cannot reattach to a vanished local ConPTY session.
An independent shell has its own lifetime. Reconnect never replays input.

While embedded, the inbox mirrors a hundred entries at most to Desktop, what needs the
person before any news and the newest of each, using a bounded OSC report. It omits command details and comment bodies. The desktop keeps
read and dismissed state locally, labels stale sources and coalesces background
system notifications without putting project content in a system banner. Returning
to a workspace still requires a separate action to answer a prompt.

Over the wire, a summary's rows carry their keys, which Desktop keeps but never draws
or says. A row that still waits has Go to Tab, or what a press does where no tab is known
for it: Show Agents, where the row's target names no agent, and Show Question for an agent's
wish to start another, whose card asks. Pressed, it brings its workspace forward and
sends `Attend` with that key to that workspace's own server, which opens the tab in
Desktop's view only. Pressed while the workspace is away, the key is held until it is
back and a summary since the press still has it; otherwise the workspace opens and says
the request has gone. A held key is dropped once the person goes to another tab or
presses another row. A terminal's report has no keys, so its rows keep Open workspace.
The App's own Notifications page in Desktop lists only its workspace's rows, because
Desktop sends no `Chrome`, so it never routes another workspace's key.

## Side pane layouts

A session belongs to one of at most four groups. Each group has a tab strip and a
front tab. Only the focused session receives typing. Drag a tab to the right or
bottom edge to divide a group, or to the middle of another group to join it.
Dragging a divider changes its percentage of the available space. Zoom shows
one group until toggled again. Splitting a sole tab leaves room to start another
session. Moving the last tab to another group removes its old group.
In a selected split layout, including a saved one, closing a tab or letting
an agent exit leaves the empty group ready to start another session. The
dividers stay in place even when the last agent exits. In the single-strip
layout, closing the last tab of a manually created split removes that group.

Workspace state records the cuts, sizes and front tabs by session host. Resume
replaces a stopped host's identity in place. Compact windows, the pane below
the file, a left-hand pane and the pane inside Claude Code show one strip of
tabs until the regular geometry returns. A group too small for its controls
also falls back to one strip. All geometry is in Grid cells.

**Code and agent** has a single strip. **Code and agents** puts two groups
beside the file. **Agents** has a two-by-two grid. Switching fills groups in
reading order and extra tabs share the last group. Ctrl+Alt+L goes forward
and Ctrl+Alt+Shift+L goes back. Without the Kitty keyboard protocol, the
crossterm Unix parser reads ESC followed by form feed (0x1b 0x0c) as Alt
plus Ctrl+L. Those bytes carry no Shift bit. If the terminal sends them for
both chords, use the layout menu or command palette to choose by name.

Agents replaces the file area with the session grid. Workspaces and agents
share the left column. Agents are grouped by project and ordered by urgency,
with working ahead of finished. Files, Changes and the file name return to
code. The workspace chips and their plus leave the foot while the list is
visible. At 80 columns and 12 rows, Agents can still show four groups. The
header hides secondary actions first. Below that size or inside Claude Code,
Agents shows a single group with tabs. Empty groups offer Start session.

Narrow windows give room back. The left list is 38 columns where there is room and
shrinks to 30% of the window, never under 26; in the terminal's cells its state words
("needs you") need 28, and the order's words ("by what needs you") give way where they
would touch the title. Panes keep 40 columns at the least (`PANE_LEAST`): where the
grid's width is under two panes of that and their line, every cut lies down in halves
and the groups, with their numbers, stand in one column, one above another, and
dragging a divider does nothing there. A 150-column window keeps the grid, its panes
about 55 columns by 20 rows, since strips of nine rows hold no permission prompt.
Panes stand one gap apart down as across, a column's width in pixels: where a row is
taller, the sheet above takes back what is more. A pane's program is drawn, sized and
mouse-mapped as far in from the border as the side pane's terminal is, one column (more
where a column is under 16 px), at both sides. The strip's + and maximize button stand
from the right end, the last where the header's layouts icon is. A lone tab has no
divider after it, an unfocused pane's tab no line under it, and an idle agent's tab shows
the dot its row in the list has. The status bar never cuts "An agent needs you": it drops
what Cellix waits on, then the line count, the indent width and the encoding, and says
"1 needs you" only where even that does not fit.

Save Current Layout keeps the pane dimensions, partitions and optional starter
programs in `~/.config/cellix/layouts.json`. It starts programs only for groups
empty after existing tabs have been placed. Built-in layouts stay in the binary.

Settings under Appearance lists the layouts after Side pane. Filtering for
layout finds the same choices. Rename and Delete apply to saved layouts only.
The radio choice applies on first opening a workspace without saved state.

### Desktop version management

Desktop hosts the CLI shipped with the application and checks for stable updates
at launch. Settings can disable automatic updates. SSH, Vitrine and Linux
connectors can provision the matching Linux CLI for the remote user. A generic
interactive command never receives setup text. Reconnection still checks the
original broker identity. See [the decision record](desktop/ARCHITECTURE.md).

A workspace's server may be older than Desktop's CLI: one started before an update keeps
running. A newer server's bar offers the Cellix installed since (#116), but an older one has
no such offer, so Desktop draws it there itself (#109): "Cellix <Desktop's> is ready · Restart
Server", naming the machine over SSH, in the bar's colours and font with Restart Server in the
accent. It goes only on what the server left blank, just left of the items at the bar's right
end as they're painted, and shortens to the version where there's less room. Where nothing
fits, or the bar offers a restart itself, there's none. A press goes to Desktop, not the server,
and runs Restart Workspace Server, which asks first where the server doesn't answer. Once the
workspace follows the new server, which is Desktop's own, there's nothing more to offer. This
works for any old server, since Desktop paints the grid it receives and needs nothing from it.
The press's restart runs `cellix server restart --start`, which starts Desktop's server for the
folder before it asks the old one to step down. That server waits on the folder's broker lock
and takes it as soon as the old one lets go. The old one is asked only once that server is in line for the
folder. The restart waits up to 30 s for that, and says after 3 s that it's waiting. A new server
that ends first, or isn't in line by then, is ended. The time is read after each look, and
goes first: a restart held up past the 30 s, as on a machine that gave it no time, takes
nothing it finds then as in time, so a server in line only after them is ended too. Ended means
seen gone within 10 s, its in-line file with it; one that can't be ended is named with the
command that ends it. The old one is left running, and the
restart fails with the reason, which Desktop's failure banner shows with the command to run. An older Cellix's window reconnecting only tries the
lock, so it finds it taken and joins Desktop's server. Without `--start`, with nothing kept running,
the first window to reconnect chose the version. If an older server still comes back after the
offer's restart, the bar says "An older Cellix window started <version> again" in the offer's
place, with nothing to press, since pressing again would only race that window again. Servers
began in 0.38.0, able to step down, so a server reporting an older version gets no offer.

A workspace's broker or server lets the folder go once it has had no window, nothing busy, for
2 s (`IDLE`), but only after a window has reached it: one attached, or a view. Until then it
waits for its first as long as the window that started it waits to reach it (`START_MOST`,
60 s). A window held up past 2 s between the broker's bind and its hello found the socket gone,
and waited its minute for nothing (claude-1's Linux check of batch 13). One nobody reaches, as a
start that lost its window, goes after the minute.

### Desktop navigation

The launcher groups session recovery, three primary ways to connect and saved
bookmarks. The workspace sidebar groups projects by machine. Cmd+1 through Cmd+9
(Ctrl+Shift on Windows and Linux) select open workspaces in that same order, top to
bottom, skipping folders that are only saved or running elsewhere.
Ctrl+1 through Ctrl+8 show the focused pane's tab with that number, and Ctrl+9 its last
tab, as VS Code does on a Mac (the file's tabs, or the side pane's while it has the keys;
a number past the last tab does nothing, and a shell or agent in front never gets the digit).
In a terminal only a Ctrl+digit the terminal reports as itself counts (the Kitty keyboard
protocol or CSI u, `Key::Number`, wire 1.28): legacy terminals send control bytes for some of
them (Ctrl+3 is Esc, Ctrl+4 and Ctrl+7 are Ctrl+\\ and Ctrl+/), which keep their meaning. Each
tab's hover names its key, and the palette lists View: Open Tab 1 to 8 and Open Last Tab.
Desktop checks the matching remote CLI and lists running workspaces in the
background when a machine is added or selected. Discovery never takes focus.
It names the machine's home folder too, and a Cellix running there is listed
only through a workspace that names home: home becomes a workspace only when
chosen. A workspace is known by its folder with every link resolved, as the CLI
names a running one's: discovery also resolves, on the machine, each folder
Desktop has open or saved there, the picker names folders that way, and a
session already open under another name (its identity) is that workspace. So a
folder opened through a link (~/workplace to /workplace/user) is one row, by the
name it was opened by, and opening its other name selects it. Closing one with
Stop forgets its session, so no row offers to join what ended. While discovery runs, every workspace row under
the machine shows a spinner and Connecting…; an open workspace's row follows its
own connection: Connecting…, Reconnecting… (reattaching, or waiting to retry),
Waiting for network…, then its usual words, or Couldn't connect in amber with
Retry where the trash or dot ends and the reason in its tip. The spinner is in
the quiet text colour; amber is kept for what went wrong. A remote workspace
whose connection has nothing back yet shows the same words, where it's going
and Details centred in its pane instead of the last connection's picture, with
Try now while an automatic retry waits; one that couldn't connect and printed
nothing shows Couldn't connect, the reason, Retry (filled) and Details there,
and one that printed something keeps it under the banner. A row's Retry retries
that workspace, or the machine's discovery for a row not open.
Saving a machine persists its transport and optional name without creating a
workspace. Folders determine workspace names. Bookmark names are separate. Each machine has a folder picker.
Search spans all machines. Global Compass opens the All projects view of a connected
editor on each machine. Only tracked folders appear in its timeline.
The selector includes saved and open machines even before they send a report.
Choosing one without a live editor opens that machine's workspace list.
Manage exposes tracking actions. Escape or another click returns to the editor. Desktop split panes have separate PTYs
and independent session identities. A divider switches from horizontal placement
to stacking as the window narrows. A workspace shell docks beneath the client.
One full-width bar combines window controls, the current host and workspace, and
the application actions. macOS uses the native traffic lights. Other platforms
request window moves, resize and state changes from the window manager.
Focus mode keeps the window controls and Exit focus above the active workspace.

Select a machine heading to scope search to that machine. The local list includes
recent folders and discoverable sessions. Close confirmation and connection
details overlay the workspace. Closing the docked shell returns input to the editor.
Desktop and Cellix share text sizes, action icons, spacing and light and dark
palettes. An appearance change also refreshes the terminal colors in agent panes.

Vitrine prefers the interactive console for a terminal, a new workspace or
a folder picker. Command execution and SSH remain available for background
discovery, broker-specific reconnects and guests without a console. Desktop
waits for sign-in and a fresh shell integration prompt or an explicit click at
an empty shell prompt before sending the bounded version and checksum check.
Vitrine console and SSH logins have separate system keychain entries.
The console entry holds both guest credentials. Desktop compares the guest
ID saved at setup with the one Vitrine reports at launch. Only the local
wrapper on the console route can acknowledge the fresh per-connection
challenge. At a live login prompt the user can request the saved username,
then send the password with a separate click at the password prompt.
Manual input, a timeout or a reconnect cancels the offer. SSH uses an
explicit account and the existing one-use askpass exchange after host
verification. Settings outside the keychain hold only a guest ID or SSH
username for this purpose.

On Vitrine, the guest CLI draws the folder picker before opening a workspace.
It suggests live sessions and paths, completes names and can create a folder.
One Vitrine console carries all the workspace terminals for that machine.
After sign-in and the version check, a small Python 3 helper runs in the
guest without writing files. It answers a fresh challenge before Desktop
sends framed input. A picker keeps its own PTY through the editor handshake.
For a known folder, a guest that speaks the view protocol opens one
armoured bridge directly to the folder’s server. Its Welcome identifies the
runtime. This avoids starting a second editor just to discover that identity.
A plain prompt such as › or ❯ requires a click on Start Cellix. Only an
empty prompt confirmed by shell integration allows automatic launch. Setup
reports its stage, then either a Welcome or a specific failure. Details keeps
only recognised categories, never shell output.
Saved folders, broker attachments and shells get separate PTYs. Child input,
output, resizes and exits stay on their original channel. The last close
restores the guest terminal. An idle timeout releases it if Desktop disappears.
A guest without the helper can still open one workspace directly. If a
standalone terminal or a direct workspace already holds the console, Desktop
tries a command connection or SSH when available. It leaves other console
owners alone. Esc cancels only the temporary picker. Home becomes a workspace
only when chosen. Local and command-based pickers list folders separately
and require an explicit action to create one.

A connection that is being made and has gone 20 seconds without an answer says whom it waits for
("Cellix on Linux hasn't answered for 20 s. It may still be starting.", the seconds counted in
tens) beside a Cancel button, instead of sitting silent until its 150 s deadline. It keeps
trying meanwhile and opens by itself when the answer comes; Cancel ends the attempt and the
pane shows Retry, as after any ended attempt. `cellix attach` prints its 'starting' marker, with no line ending, when a server takes
over a second to start; on a console's PTY the armored Welcome follows it on one line, and
Desktop passed that line over and never opened the workspace. A new CLI prints the marker only
where the stream is not armored, and Desktop takes the exact marker out of a console's stream,
wherever a read ends inside it, for the CLIs already out.

The same console carries pages. A helper that says `grid2` also opens a channel to a port on the
guest's own loopback: Desktop asks for the port, and the helper connects to 127.0.0.1 and then
::1 and to nothing else, whatever a message names. This is what the browser forwards over when a
Vitrine workspace has no SSH process: forward.rs gives each forward a loopback listener of the
window's own and carries each connection through a channel (`door.rs`), where SSH had `-O
forward`. The rules above it are the same as over SSH: only loopback addresses, only ports a page
or the person asked for, and the same approvals. The approval is Desktop's. The helper cannot
check it, so nothing here claims it does.

The shared line is fair by design. Terminals, workspace channels and the helper's own lines go
ahead of port bytes, which wait their turn, and a port channel sends no more than its credit
window (256 KiB), which Desktop renews as it writes to the page, so a stalled reader stops a
download, never typing in another workspace on that machine. At most 32 sockets are live at once and
the rest wait for a slot, as a page opens sixty. A guest's end is told in two ways, closed and lost:
a lost connection, a refused port or a reset reaches the page as a reset, so a file that was cut off
never looks whole. Each side can half-close. The helper ends its sockets when Desktop goes, and
Desktop its listeners when the helper goes. Desktop also keeps each channel's credit itself: a helper that sends more than it was given has that connection ended as bad. A console carries at most 64 page connections (the next is reset at once), and the helper keeps at most 2 MiB in all of what waits for a socket. An older helper (`grid`) still draws the workspace and
has no browser forwarding.

The helper arrives in two steps because the typed bootstrap line must stay under 4000 characters
(a longer one silently falls back to a launch with no console). `console.py` is a small loader on
that line (about 2600 characters): it prints the greeting, then reads one frame, `#0:L` and the
helper proper (`console_main.py`, zlib and base64), which Desktop sends right after the greeting
and before any channel. Output goes through a writer thread with blocking writes, because a
non-blocking write loop moved only about 115 KB/s on macOS. When Desktop itself knows why pages
cannot be carried (no python3 on the guest, a helper older than `grid2`), it says so in a banner
once per connection; the server's own words stay for everything else.

Retry keeps the session identity. Direct Desktop connections remember the
physical folder from the accepted Welcome together with that identity. Retry
and the saved session use it even if the original link goes away. The bookmark
and workspace name stay as entered. When a local, SSH or Vitrine session is
gone, Reopen folder explicitly joins the current session for the directory or
starts a new one. A successful brokerless open has no identity to pin. Its
Retry and launch restore open the same folder again. A fresh launch failure
reports the failing setup step, folder access or server error. It cannot
establish that a previous session ended.

Losing the last remote Desktop transport unexpectedly keeps the workspace
server available even with no jobs. It releases language servers as usual
after ten minutes. A returning remote Desktop takes responsibility for the
session again. Explicit Detach, Stop and Keep Running retain their usual
behaviour. Each SSH tab retries with the physical folder and runtime from
its own Welcome. A signal that kills a live SSH process, an expired
unattended connection attempt and temporary network failures all allow a
retry. Host key and authentication failures still need attention.

Keep Running saves the open workspaces with their session identities, and the next
launch opens them again. A local or SSH workspace asks for that identity. A local one
whose session ended meanwhile (nothing was left running in it, so its broker stopped
once Desktop let go) opens its folder again without asking, as Reopen folder would:
the person asked for it back. At launch a direct SSH connection to the saved
folder can also reopen once if the bridge reports that its old server is gone.
That includes home-relative paths, ~ and aliases. A live server refusing the
identity still blocks reattachment.

After a network drop, a missing SSH server leaves the last frame read-only.
Retry checks the original identity once more. Start again opens the same
folder without the old identity, using the physical path from Welcome when
available. The new server restores the folder’s saved working state including
unsaved edits. Desktop never replays input into a replacement session.
A Vitrine workspace comes back through the guest's
console, as a Vitrine workspace opens, not by its identity, which would take SSH or a
command connection a guest may not have; the Cellix the console starts joins the
session still running in the folder.

After installing an update, Desktop offers Restart now or Later. A background
worker also watches the local CLI and Desktop executable for replacement and
checks the version of a changed file, even when automatic downloads are off.
Later dismisses the prompt for that version. Restart now uses Keep Running,
saves the session and starts the installed Desktop. The prompt warns about
separate terminals and disables restart while a job cannot be kept.

### What a client owns (#102)

A window owns its appearance, keyboard, clipboard, screen and notifications.
The workspace owns files and unsaved edits, undo, agents, terminals, Review,
comments, to-dos and Compass. All attached windows share those. The machine
running the server owns installed agents and their logins, toolchains,
language servers and git. A client on another computer uses the same boundary.

### Settings by owner (#103)

Settings keeps its category tabs. Selecting a scope instead lists matching
controls from every category. Search narrows that list. Escape clears a search,
then leaves the scope. Desktop's own Settings shows This window, with direct
links to the current workspace and its machine on a compatible connection.
Those links use OpenSettings in protocol 1.8, so switching between scopes
keeps Settings open. A disconnected window can still change its appearance.

| Scope | Choices | Where a change goes |
|---|---|---|
| This window | Theme, type, interface size, row height, motion, scrolling, cursor blink, tier, keymap, shortcuts, VS Code import, system notifications, browser | The client's preferences. Desktop imports its initial appearance from local terminal settings and sends cursor blink with the rest of the display. A terminal uses its account's settings.json. |
| This workspace | Side pane position, minimap, wrapping, reading width, page line numbers, sticky scroll and its depth, bracket colours, inlay hints, spelling, auto save and delay, formatting on save, default agent, team roles, Review agent, Compass summaries | The workspace server writes .cellix/settings.json under the open folder. All views share the change. |
| This machine | Agent runners and which are enabled, integrations, language servers, declined offers, formatters, LaTeX engine, remote docs MCP, comment order, saved starting layouts | The server account's settings.json, layouts.json and integration files on that host. |

Existing account choices still supply defaults in projects without an override.
Legacy project preferences for a window or machine last until the owner sets
that key. The account file records those explicit keys in _cellix_owned_keys.
This preserves the old value on upgrade without rewriting a checkout or
copying its commands into the account. The first change to a project's
default agent also replaces the old default_agent spelling with ask_agent.
A shared file update holds the settings lock through read, edit and atomic
rename. A symbolic link in place of the project directory .cellix or its
settings file is refused on write.

### One notification across windows (#105)

Every connected window sees the inbox. The server orders windows by their
last input. Typing, clicks, scrolling, pasting, dropping files and issuing
commands count. Hover, focus messages, resizes and acknowledgements do not.
A new window without input ranks behind one the person used. A disconnected
window falls out of the order. The most recent surviving window gets the
notification. If it is in front or has notifications off, the inbox suffices.
The server never posts an operating system banner on the person's behalf.
A window that's slow to read is still the last one to act: a Notify it may not
have had yet passes to another only once it surely never went, and only while
its item stands in the inbox as it was (#411).

A window that attaches is no client until its greeting has been written whole
(`Core::arrive`). Until then it takes nothing from an earlier connection of its
own, no other window counts it, and the workspace's stand-in view stays. Of two
comings of one window the newer connection stays, whichever `Hello` or greeting
comes first. One that has gone again never takes the place of one that hasn't,
there or still coming (#411), and what it had sent isn't heard: the live one is
the one the person has (`Client::rank`). A client that goes after it was let in
is heard to its end.

Wire 1.10 sends Notify to that connection and marks the corresponding
keys in its next Summary. Terminal clients use Notify. Desktop coalesces
the marked inbox entries, including on the embedded terminal path. Other
windows see an empty list. A missing list retains older servers' behaviour.
Desktop applies its own Settings and keeps remote text off the lock screen.
A terminal supplies its preference on attach and persists changes locally.

### A writer for each client (#411)

The server's loop writes to no client. Each connection the folder's route hands over has a
thread that only writes (`cellix_wire::Writers`), with one queue in the order sent. The loop
encodes a message, so a remote link's grid history sees that order, puts it in and goes on.
A picture waits by reference, and the writer deflates it for a remote link.

A client with 1 MiB unsent is behind. Nothing that can be made later is begun for it: no
frame, no state batch, no summary. One that's begun goes in whole. As it comes under the mark
the loop is woken, and it's drawn for as things are then, its summary before its screen. What's said once (a clipboard, an
answer, a file's reply) always goes in. Past a largest message and 1 MiB of it the client is
let go of, and nothing more it sent is done. The state route's answers and changes that wait
for a batch count too, before each thing it asks is done; what programs copied for it joins
them as its batch is due.

A write fails if it takes no byte for 5 s, so a slow reader that gets on is kept. `Conn::gone`
knows it at once, before a receipt says so. A question's 300 ms on a window that can't say how
long it showed it start once the message that first named it is written. One let go of is still written what it's owed, as the stdio bridge shuts its
writing half and reads on, for 5 s at most however it gets on; then its socket is shut from
outside the write. A stop hands every client its goodbye, and `serve::run_after` waits for all
writers together, 2 s at most and 1 s for a signal. No writer begins after that count.

In-process pipes and a window's own side write as they did.

### Desktop draws the workspace grid (#79)

Desktop uses the server's grid and the same software rasterizer as the terminal's
pixel backend. A texture holds one horizontal band of a row at the window's
device scale. Its key includes the paint, cells and extra space under the last
rows. Scrolling reuses each unchanged band. Changing cell size discards the old
textures. Oversized bands split at the texture limit and all corners land on
whole device pixels, including at fractional scales. A 96 MiB cache evicts the
least recently drawn bands first and always keeps the current frame.

### Controls drawn by Desktop (#80)

The grid sets the geometry, wording, type, colours and input targets. For
a control it recognises, Desktop paints the shape with egui in its original
place among the layers of ink. Cards, menus and dialogs have progressively
deeper shadows. Buttons have a radius of about seven points and menus and
cards twelve. Desktop’s local rasterizer draws the label into a transparent
texture. The area below the first such control on each row stays in the band
cache. Rows of code, terminal output, pages and minimaps keep their ink.

Desktop can highlight controls under its pointer and show a press on the
current frame. Scrolling stays immediate. Each menu takes 100 ms to appear
unless Motion is off. Since protocol 1.7 each view supplies its own appearance.
The old broadcast of Motion meant that one person changing a preference
could start animations on another person's screen. Only the window making
a change now receives that change. Older clients can still present the
original drawing of every control.

### Desktop connections

A directly drawn Desktop tab owns one `CellixView`. Its child runs `cellix attach
--stdio` locally or through SSH without a pseudo-terminal. When installing the
CLI over SSH, the installer keeps diagnostics on stderr and gives only the bridge
the original stdout. Each connection owns its reader, queued writer and generation.
A new connection must welcome the requested runtime and supply a whole frame
before Desktop accepts input. Desktop keeps the last good grid dimmed meanwhile.
The window reports its actual cell dimensions and draws the caret and spinners
on its own clock.

Desktop handles its window shortcuts first. Workspace keys retain their modifiers
through the bridge, including Ctrl+J. Committed text, pointer positions and wheel
steps go to the server in order. Pointer positions follow the painted rows even
when spare pixels separate the rows at the foot of the grid. Desktop sends local
paths or, for a remote machine, file contents up to 20 MB per file. A server may
request a clipboard picture once within five seconds of a press in the focused
tab. Leaving that tab or reconnecting cancels permission.

For a directly connected Desktop window, the server holds All Projects and the
workspace notification list in that window's view. It draws them with the same
layout as the terminal. The Desktop sidebar, machine switcher and quit dialog
read the server's summary. Keeping or stopping a session still gives the editor
the last word on unsaved files. Alerts use bounded titles and stable opaque ids.

On Unix, Desktop draws local and SSH workspaces directly by default. Draw
Cellix directly in Settings applies to the next workspace opened. Desktop
checks for the attach command with stdin closed to the probe. An older CLI
that supports the Desktop terminal handshake can keep using it. Once the
server welcomes the window, connection failures follow the usual reconnect
path. A signed-in guest on a shared Vitrine console keeps its picker open
until the replacement channel has a grid. The bridge uses armoured frames
there. Shells, custom commands and guests without that channel keep the
terminal widget.

### The macOS browser runtime

Desktop bundles a pinned Chromium Embedded Framework for its target architecture.
The helper initializes the Chromium sandbox before loading the framework. Each
helper app has its own identifier. The packager signs the libraries, versioned
framework, helpers and enclosing application in that order. On the host
architecture a fresh temporary profile must load a page and run JavaScript
in a renderer, then close cleanly. The Chromium release check compares the
pinned build with the latest stable Mac patch and warns on a gap over four weeks.

The Mac package carries English browser controls, ICU for multilingual
page content and the Metal shader cache. The packager strips symbols from
Desktop and the helpers before signing. It omits the optional Vulkan and
SwiftShader files. Canvas 2D still works without GPU acceleration. WebGL
requires a supported GPU in this configuration.

CEF uses the Chrome runtime. Its macOS API requires Alloy style when the
application supplies a parent view or renders off screen. Desktop keeps the
AppKit event loop. Browser work runs on the main thread.

### A page in a Desktop workspace

Desktop can offer a surface of its own where the terminal keeps a fallback.
On macOS a direct local or SSH window advertises its Chromium browser in the
greeting. A terminal, an older client or a console transport keeps its
existing browser path. An explicit browser setting still wins. The workspace sends a page
request to one window. It never streams page pixels to the other views.

View › Show Browser and Cmd+Shift+B reveal the browser beside the editor.
Hiding it keeps its tabs, including each page’s history, zoom, unfinished
comment and inspection state. A web link opens a new tab. Cmd+T adds a
tab, Cmd+L edits the address and Ctrl+Tab cycles through tabs. Chromium
handles page search, context menus and sign-in popups. Find shows the match
count. Secondary-click Back or Forward to choose a history entry. Shift
Reload bypasses the cache. Cmd+P prints from the page. A download waits
for the person to choose a destination.

The Extensions button in the local browser opens the Web Store manager.
Paste an item link or choose Install on the item page. Desktop downloads
the CRX3 using the item ID, verifies the developer and Store publisher
signatures and checks that the signer matches the ID. It stages the
verified archive in a private folder and lists site access, content script
matches and optional permissions before asking the person to install it.
The unpacked Manifest V3 extension keeps its signed key and a stable
folder under the local Chromium profile. Only the person can approve it.
No browser action available to agents can approve an installation.

Desktop checks for updates on launch and daily. Review update shows
the new permissions. Desktop keeps the previous version until Chromium
confirms the ID, version and enabled state. Remove also asks for
confirmation in Chromium. Browser options › Extensions opens Chromium’s
own manager for enabling, disabling or loading a trusted local folder in
Developer mode. Reload affected pages after changing extensions.

After installing from the Store, new local tabs use a Chrome-style child
window. For an existing page or an unpacked extension, choose Open this
page with the extension toolbar. It opens a copy and keeps the original
tab intact. Cellix clips the window to its page and the native extension
actions. Chromium owns pinning, per-tab badges, activeTab grants and
action popups. A click reaches the actual action button. The agent input
channel still addresses only the web document. The toolbar is outside
the page’s coordinate system and screenshots. This integration depends
on the macOS Chrome layout in the pinned CEF build. Test the toolbar
and popups on an unlocked display when updating Chromium.

Local tabs use Chromium’s persistent default profile. Desktop leaves out
the spare renderer and built-in background apps. A user extension’s service
worker can still run when a page calls it. Remote tabs never load the
local profile’s extensions. A console transport without a native browser
keeps browsing on the guest. Its Desktop shortcuts cannot open a local
browser pane. Visual tests use temporary storage.

An SSH destination uses its own in-memory Chromium request context.
Desktop requests its snapshot over the authenticated workspace connection
before opening the first page. Only the random installation ID persists
on the Mac. The destination contributes to the derived key. An older
server without private storage gets a temporary session and a notice.
At first launch Desktop removes the previous named SSH WebKit stores,
development Chromium stores, old Chromium log and remote approval files.
It keeps the default local stores and Keychain SSH credentials.

Only web addresses and a blank page are accepted. When an agent uses `cellix open` the window identifies
who is driving. The active tab shows a mark next to its site icon. A native
layer over Chromium follows each agent action with a pointer, click ring
and outline of the field being edited. It ignores pointer hits and stays
out of page captures. Motion off removes the movement and fades.
A person’s click, scroll or key in the page cancels queued input before
AppKit delivers the event to Chromium. Take over stops the load and blocks
later agent requests until the person gives control back or closes the pane.
Stop also ends the document grants. Persistent approvals remain available
until the person resets access.

In an SSH workspace a localhost page lives on the other machine. The SSH
process carrying the workspace owns a private control socket. Desktop asks
it for a loopback-only forward for each requested port and waits for an
answer before opening the page. A failed forward leaves the address and a
reason in the pane. Closing the last tab releases the ports. A new connection
gets new forwards. The address, comments and evidence keep the original
URL. Relative links use the same tunnel. On macOS an SSH preview can also
reach an absolute loopback URL on a second port through fetch, XHR, WebSocket
or EventSource. Only the main document of a forwarded preview may request
a new loopback origin. The page sends that origin alone to Desktop. Chromium
makes the request, applies CORS and checks the certificate. HTTPS keeps
localhost as the host so a certificate for localhost can be used. The Mac
must trust its issuer. No workspace can turn off those checks.

A Chromium resource handler blocks unforwarded loopback loads, including
static resources outside the script bridge. Worker WebSockets bypass that
handler, so the SSH profile also uses Chromium’s proxy rules. Direct access
excludes loopback except for the profile’s reserved ports. A local listener
returns a refusal for the other loopback requests. The bridge runs before page
scripts so a WebSocket or XHR constructor can ask for its forwarded address
before it starts a request. Desktop reserves up to 16 local port numbers on IPv4 and IPv6
before loading a preview. Reservations bind without listening. SSH takes
over a reservation when a request needs it. Stopping a load keeps shared
routes available to other tabs. Closing the last tab releases them all.

Comment and Inspect element read one selection in Chromium’s isolated script
world. A numbered pin and an editable card sit over a private snapshot of
the page until Send or Discard. Only the screenshot button saves evidence.
The dock below the page shows Console messages, Network timings from the
page and the selected element’s selector, size, font and colours. These
diagnostics stay in the window unless an approved agent requests them.
A comment goes to the workspace agent or waits with the other
comments for a prompt. Screenshot takes the visible page as a PNG and keeps
it with the workspace’s evidence. The page address in comments and evidence
omits the query string and fragment.


### Remote browser storage

Wire 1.12 gives a remote Desktop with a browser a private request and
reply channel on its existing connection. The agent command set has no
profile operations. The server only replies to the requesting view and
omits the contents from diagnostics. It scopes each snapshot to an
installation key under the remote user’s ~/.local/share/cellix/browser
with a 0700 directory and a 0600 file. No path comes from the client.

A worker reads and writes the opaque snapshot off the input thread.
A write compares the previous revision under a lock shared across
workspace servers and replaces the file atomically. A stale copy cannot
overwrite a newer one. Clearing removes the file. The snapshot limit is
16 MiB. Downloads use separate acknowledged chunks of up to 256 KiB,
with a single filename in the remote user’s Downloads folder. Only a
complete transfer publishes the file and it never replaces another one.

The in-memory profile is shared across windows for one SSH destination.
Desktop keeps up to 500 navigation addresses, origin and project permissions,
session and persistent cookies, local storage and JSON-compatible
IndexedDB databases. Cookie requests target the page’s Network domain
because the browser-wide Storage default can refer to the local profile.
An isolated main-frame script copies storage. For localhost it keys the
snapshot by the original address and checks the actual forwarded origin
before restoring. Service worker caches and non-JSON structured clones
remain in memory. The embedding has no password or autofill export.

Closing a tab cuts off its network access. Desktop keeps the hidden
renderer and profile until the final read and write finish. Closing a
workspace or quitting drains all affected profiles together for up to
three seconds, with a progress dialog after half a second. If a machine
is unreachable, Desktop keeps the changes in memory for the rest of the
run and retries when that machine reconnects. A matching snapshot hash
identifies a write whose acknowledgement was lost. A different remote
revision pauses saving to protect both copies. Quitting with pending
changes offers a choice to stay open or discard them.

Clear site data on a remote machine closes that machine’s tabs and
removes its snapshot, including permissions. Reset access alone leaves
sign-ins intact. For an attachment response the default save choice
streams the original body to the remote machine. Only an explicit Save
to this Mac opens the local save panel. A response that cannot be
streamed fails closed. Agent screenshots travel back to the requesting
CLI on its machine. The shared runtime disables Chromium logging and
crash reporting to keep private addresses out of local output.

### Browser actions and permission

`cellix browser --help` lists the commands. Wire 1.6 routes each typed
request to the window handling input for the workspace. A reply belongs to
that window and request number. One request can wait at a time. Changing
tabs, disconnecting, taking over or timing out cancels the request. Older
windows can still display pages. The new actions require both ends to
support them.

`cellix browser open URL` opens a new tab and reports its number. `tabs`
lists the numbers, with the origin only for approved pages. Use
`--tab ID` before an action to bring that tab into view. `read` returns
visible text. `tree` builds an outline from HTML semantics, ARIA roles,
names and states. `find TEXT` returns matching elements with selectors for
`click`, `type` and `fill`. The client can navigate, scroll, select or close
a tab, read console and network diagnostics, or save a screenshot to a
new local file. `preview URL -- PROGRAM ARG ...` runs the program in the
calling directory, waits for a loopback listener and opens its page.
The program stays in the foreground until stopped. Neither the command
line nor the destination filename goes to the window.

Desktop asks before the agent opens or uses a site. Once lasts for the
approved document. Always records the scheme, host and effective port
under the machine’s profile until Reset access in Browser options. The
SSH grant uses the original address before forwarding. A refusal goes
back to the caller. Selected identity, financial and password services
are blocked. Leave credentials and signing in or out to the person.
A command worker uses the tab’s private DevTools channel. AppKit handles
the Chromium calls and dispatches replies outside the observer. Taking
control or closing a tab invalidates the channel before the next input.
Desktop opens no debugging port.
There is no general script or storage command. The reader omits form
values. The agent should treat page text and console output as untrusted
content, which may include personal information displayed by the site.

In a graphical Unix terminal, the same commands use the side pane’s
terminal-browser. Cellix matches the running program’s controlling
terminal and Cellix pane in the browser registry. A shared daemon may
report only the Cellix tab. The terminal must still match exactly.
The tab list gives numbers and selection without disclosing addresses.
Cellix selects the requested tab and sends fixed page operations to
that tab’s loopback debugging endpoint. No command accepts a script or
a debugging address. Console output comes from the main document and
network timings omit queries and fragments.

Browser input uses the viewport’s CSS pixels. A screenshot is one image pixel
per CSS pixel and a zoomed region is two. The shared Chromium driver in
`cellix-components` checks the approved tab, origin, loader and document before
acting, and checks again before returning page content. An isolated world checks
targets and resolves accessibility references. Click, drag, scroll, key and text
input go through Chromium’s input domain. The older selector commands resolve a
position and use the same input path. File paths stay in the calling CLI.

The site prompt defaults to refusal. A one-time approval follows one
document in one tab. For a loopback address, Allow for this project
remembers the scheme, host and effective port for this workspace folder.
SSH uses the machine profile and the original address before forwarding.
Changing ports, projects or machines requires a new decision. Always allow
remains available across workspaces on the same machine profile. Reset
access removes both saved choices. Desktop stores the decisions outside
the project in its own profile. Terminal approvals live under the user’s
`~/.config/cellix/browser-sites` on the machine running the terminal
workspace. Click the browser status at the foot of the window to cancel
or take over. Click Site access there to reset permissions or return
control. The globe still shows and hides the pane.

### A window's keyboard (#104)

Each terminal reads its own settings.json. Desktop takes an initial copy of
that account's shortcuts, editing mode and VS Code import flag, then saves
changes in the Desktop profile. Tabs in that client share these preferences.
A Mac window shows Command even on a Linux workspace. A terminal shows Ctrl.
The parser, command names and VS Code converter live in cellix-components.

Wire 1.9 adds an optional keyboard to the greeting. A view keeps its bindings,
pending Vim input and Neovim mirror when another window takes focus. When the
editor has focus the client resolves primary shortcuts to named actions. A
program, prompt or recorder receives its keys unchanged. If focus moved while
an action was travelling, the contextual handlers can take the equivalent
primary key. Older peers keep their existing key event path.

The client reads its own VS Code folder on request. Only converted preferences
cross the connection. The workspace accepts a fixed list of editor preferences.
Cursor blink, editing mode and bindings are saved by the client. A changed
keyboard goes back only to its window, which can update its other tabs.

**Ports.** The Ports tab of the side pane lists what the workspace's programs listen on and
what this window forwards to its own computer. The server finds the listeners, as the port
clash check does, and draws the list; a window that forwards over SSH (Desktop) reports its
forwards with `Forwards`, and Stop forwarding comes back to that window alone as
`StopForward`, because forwards belong to the window and its machine, not the workspace. Both
messages are sent only to a peer that has them (1.24). A row is `PortRow` in
`cellix-components::ports`: the remote port is its id, and a press is (id, action), so a
client that draws from state sends the same Acts. A row's address, `localhost:PORT` (where
it's forwarded, the local port), is the link, as VS Code's Ports view has it: a press opens
the browser's own open of it, which the window forwards where it must. Stop forwarding is a
quiet stop square at the row's end, on a forwarded row only. Where the row is short the program
and tab go first, then "localhost:", and the port is never cut; the stop square keeps its place.
The tab's icon is a plug of its own (`Icon::Ports`), not the browser's globe.

### Opening happens on your computer (#106)

A file's Open, Reveal and Download run where the person sits: the server offers the file, Desktop pulls it in 512 KiB chunks into a cache it cleans, then hands it to the system. Uploads go the other way, one at a time, private until Commit. The server only reads inside the workspace and never follows a link. Terminal clients are not offered any of it.

#### Desktop: the split button's menu (#184)

Decided 2026-12 (option A of the split board, after the 0.39 feedback that the icon's press took
"the next tab" and gave the person a split they had not chosen). The workspace toolbar's split
button is the split icon and a caret. With no split on, its press opens a menu: a header
"Beside {name}", every other open workspace (its name, its machine and, for one that is not
connected, "Retry first" with the row disabled), a rule, and "Open another…" (the Home picker).
With one workspace open the menu says "No other workspace is open" and offers "Open another…".
With a split on the menu says "Split" and offers "Change left side…", "Change right side…",
"Swap sides" and "Close split"; a side's chooser lists the workspaces with a ✓ on the current
one, and choosing the one on the other side swaps them. Esc leaves everything as it was. The
icon's own press never picks a workspace: the first press (nothing remembered) opens the menu;
with a split on it undoes it and remembers the pair; the next brings the last pair back. The
pair is remembered by bookmark, not by tab place, so moving or closing tabs does not shift it,
and it is forgotten when one of the two closes. The agents-from-all-workspaces row and page
come with #148 (0.41). Tests: `split_menu.rs`.
