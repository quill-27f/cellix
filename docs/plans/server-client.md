# Cellix as a server (to-dos #77, #78, #79, #80)

Plan written 14 December 2026 against `3df312e0` (release/0.37.0). It is the brief for the
builders who build 0.37.0's server and clients in parallel. Where it and the code disagree once
building starts, the code wins and this file is corrected in the same commit.

**The decision (the person's).** One headless Cellix per workspace owns everything the
workspace is: agents, open files and unsaved edits, comments, Review, Compass, the harness. The
terminal app and Desktop are clients that attach and detach at any time, as tmux clients do, or
as Neovide draws Neovim's grid from `nvim --embed`. Three steps, built together and released
together in 0.37.0; the person starts testing after the third:

- **#78** Split workspace state from each window's view: a server process, the terminal app as a
  thin client, several clients at once.
- **#79** Desktop draws Cellix's grid itself over a structured protocol, with no terminal
  emulator between: keys, paste, clipboard, drops, resize and focus are events.
- **#80** Tagged regions in the grid (button, tab, card, image, text run…) so Desktop draws
  richer (shadows, native hover and menus, motion) while the terminal still draws cells: one UI
  code path, two renderers. Its look is designed on the Claude Design canvas and approved before
  its renderer is built.

Words used here: the **server** is the process that holds a workspace's `App`; a **client** is
a terminal window or a Desktop tab attached to it; a **view** is what the server keeps for one
client (its size, pointer, open menu); a **frame** is the server's grid for one view, sent as
the change from the last one; a **region** is a tagged part of a frame.

## 1. What exists and is reused

Most of the machinery is already here. 0.37 moves the `App` from the window process into the
process that already outlives windows, the folder's broker.

| Piece | Where | What it gives the server |
|---|---|---|
| Session hosts | `hold.rs`, `hold/host.rs` | Every program in the side pane already runs under `cellix session-host <socket>`, which owns its PTY, keeps 4 MiB of output and replays it to whoever connects. A viewer can `WATCH` without sizing the program, and the host tells it the program's size (`SIZE`). Framing there is a kind byte, a big-endian `u32` length and the payload (`send_frame`/`read_frame`); the new protocol frames the same way. Agents keep running whatever happens to the server, which is what makes restarting a server for an upgrade cheap. |
| The folder's broker | `broker.rs`, `cellix-agent/src/route.rs` | `cellix workspace-broker <folder>`, started apart from any terminal (`apart.rs`: a launchd job on macOS, a systemd scope with lingering on Linux, else `setsid`). It holds the folder's socket (`cellix_agent::socket_path`, `<sockets>/<fnv>.sock`), runs the agents' team (`team_core`), answers harness requests, passes every other request to the window in front, and ends when no window is attached and nothing runs. It has a random identity for its lifetime (`State::runtime`, 32 hex), checked by `attach-runtime`. It retires a broker whose program an upgrade deleted (`route::retire`: SIGTERM, then a new one watches the same hosts). This process becomes the server. |
| Window attach | `cellix_agent::attach_runtime`, `route::Attach`, `route::PROTOCOL = 1` | A window attaches with one JSON line and gets `Request`s, `Front` and `Note`s back; it answers with `Reply` and says `Word`s. The server's own `App` will attach to its own route exactly this way, in-process, so every request path (hooks, `cellix open`, plans, IDE calls, the team) keeps working untouched. |
| Desktop identity and discovery | `--desktop`, `--desktop-attach TOKEN`, `--desktop-sessions`, exit code 78 and `OSC 777;cellix;1;missing/mismatch/ready;id` in `main.rs` and `terminal.rs`; `desktop/src/recovery.rs`, `remote_sessions.rs` | The token is the broker's runtime. A restored Desktop tab asks for that exact one and never starts a replacement; Retry keeps it; only Reopen Folder lets it go. All of this stays: the token becomes the server's identity, and `--desktop-sessions` keeps listing folder and identity pairs. |
| Remote CLI provisioning | `desktop/src/bootstrap.rs` | Desktop installs the exact CLI version it was built with into a per-user cache on SSH, Vitrine and Linux-connector machines, checking the release digest, and probes `--help` for the modes it needs. The new modes are probed the same way. |
| Desktop's connection supervisor | `desktop/src/recovery.rs` (`State`, generations), `terminal/console.rs` | One owner per transport generation, single-flight reconnect, stale callbacks dropped, input disabled while reattaching, Vitrine's one console carrying many framed channels (`#id:op base64`). The protocol rides on these channels unchanged. |
| A headless App | `pane.rs` (`cellix pane`) | Proof that the whole `App` runs with no terminal: it sizes from what the mod says, draws into a `Grid`, rasterizes and writes frames out. |
| The grid and its paint | `cellix-render` (`Grid`, `Paint`, `Bounds`, `Bitmap`, `Icon`, `Font`) | All UI draws into a `Grid`: styled cells for the cell tier, a paint list (panels, text runs, icons, spinners, images, hairlines, washes, corners, minimap strips) for the pixel tiers. `App::draw(&self, &mut Grid)` takes `&self`, so drawing a view is a pure function of state and size. `Grid` is `PartialEq`, which lets every test check that a client's grid equals the server's. |
| Backends | `cellix-term` (`Backend`, `CellBackend`, `PixelBackend`, `row_key`/`band_key`, `TileFiles`) | The terminal client presents grids exactly as today. `band_key` (cells, caret and the paint seen from a row, `Paint::on_row`) is also the unit Desktop caches its textures by. |
| Input | `cellix-input` (`Event`, `KeyEvent`, `MouseEvent` with `fine_x/fine_y`) | The server takes the events it takes today. The wire's input type is a superset (Cmd, typed text, key repeat) converted to these on arrival. |
| The terminal loop | `terminal.rs::run` | What it does around the `App` (detection, tiles, wake, pace, clipboard and paste events, kitty file transfer, notifications, pointer shape) is exactly the client's job. What it does to the `App` (`handle`, `poll`, `serve`, tick, `draw`, the `take_*` hand-offs) is the server's. The split runs along that line. |
| Desktop's tile compositor | `desktop/src/graphics.rs` | Textures for row bands, a 96 MiB cache, wide rows split for `max_texture_side`. Kept; the tiles are made in Desktop now instead of arriving as Kitty graphics. |
| Picture paste | `desktop/src/terminal/pictures.rs`, `App::paste_picture`, `paste_copied_files`, `clipboard_answered` | The rules (pictures only unasked, 20 MB cap, a read only within 5 s of a press) stay; the transport becomes a message. |

What goes: for a Cellix workspace tab, Desktop no longer runs a PTY, alacritty's parser, DECRQM
5522 negotiation, OSC 777 reports or Ctrl+Alt+Shift+G/U keys. Desktop's shell tabs, the docked
workspace shell and the folder picker keep the terminal widget.

## 2. The shape of it

```text
 terminal window (ssh or local)            Desktop (on the person's machine)
 ┌──────────────────────────────┐          ┌───────────────────────────────┐
 │ cellix  (terminal client)    │          │ CellixView widget (egui)      │
 │  Workspaces: bar, layer,     │          │  grid → band textures, cursor,│
 │  chooser, one Remote each    │          │  regions drawn natively (#80) │
 │  Backend: cells / pixels     │          └──────────────┬────────────────┘
 └──────────────┬───────────────┘                         │ stdio of a child:
                │ unix socket, "view 1"                   │  local: cellix attach --stdio
                │                                         │  ssh:   ssh host cellix attach --stdio
                │                                         │  vitrine: console channel, --armor
                ▼                                         ▼
 ┌─────────────────────────────────────────────────────────────────────────┐
 │ cellix serve <folder>   (was workspace-broker; started apart)          │
 │  route socket: hooks, CLI, IDE, team  ──►  App (attached in-process)   │
 │  views: one View per client, frames diffed per client                  │
 └───────────────┬─────────────────────────────────────────────────────────┘
                 │ hold sockets (unchanged)
        session-host × n  (agents, shells: outlive everything above)
```

One server per folder, as there is one broker per folder today. The terminal client keeps the
machine-wide parts (the workspace bar, the layer above the workspaces, the first screen's
chooser) and attaches to one server per open workspace. A Desktop tab attaches to one server.

## 3. The state split

### 3.1 The rule

**One workspace, one screen state, many windows onto it.** Everything the workspace *is* lives
once in the server and every client sees it the same: files, tabs, cursors, selections, scroll
positions, the side pane's tabs and layout, comments, Review, pages, Compass, inbox, settings.
What describes *the window itself* is per view: its size and display, its pointer and the
gesture under way, the menu or picker it opened, where its last press landed, its clipboard and
paste channel. Two clients of different sizes each get a frame laid out at their own size; they
show the same file at the same line with the same caret.

This is Neovim's multi-UI model with per-UI sizes, and tmux's with `window-size latest` for the
one thing that can't have two sizes (a PTY). Per-client editor scroll and cursors (two people
in two places of one file) are not in 0.37: they need `Editor` split into a document and a view,
which is a release of its own (see §9).

### 3.2 Which `App` fields go where

`App` (`app.rs:1762`) has about 250 fields. Builder B1 moves the per-view ones into
`app/view.rs::View`, reached as `self.view.<field>`; everything else stays on `App` and is
shared. The full list, so the move is mechanical:

| Per view (`View`) | Why |
|---|---|
| `size`, `measure`, `theme`, `terminal_look`, `desktop`, `over_ssh`, `wheel_lines`, `compact_width`, `in_pane` | The display: grid size, cell pixels and fonts, light or dark from that client's terminal, whether its link is remote. `theme` is worked out per view from the shared setting and the view's look. |
| `hover`, `pointer`, `ctrl`, `rest`, `hover_info`, `hover_at`, `glance` | The pointer and what rests under it. |
| `drag`, `autoscroll`, `tab_drag`, `preview_press`, `pdf_drag`, `file_drag`, `box_drag`, `last_click`, `last_toggle`, `card_selection`, `dock_guide`, `sidebar_guide` | Gestures under way: a drag started in one window is never continued by another's pointer. |
| `overlay` (all but `Confirm`, below), `todo_under`, `suggest`, `signature`, `signature_at` | What a window opened and is typing into: palette, prompt, menu, find, pickers, forms, completions. |
| `focus`, `show_sidebar`, `drawer`, `sidebar_view`, `sidebar_asked`, `maximized`, `hid_maximized` | The window's arrangement. A new view starts from the workspace's saved arrangement (`state.json`); the view that acted last is what's saved. |
| `wheel`, `scrolled`, `blink`, `strip_first` | Motion and the wheel's position in a strip. `scrolled` feeds the frame's scroll hint. |
| `status_room`, `status_paint`, `status_zoom`, `above`, `inbox_shared`, `workspaces`, `in_front` | What the client's chrome asks of the status bar: the shared row with the workspace bar, the layer's tab, every workspace's inbox for the bell. Set from the client's `Chrome` message. |
| `outgoing_clipboard`, `outgoing_terminal`, `terminal_clipboard`, `asking_clipboard`, `transfer`, `fetching_pasted`, `smooth_change`, `row_height_change`, `interface_size_change`, `attention`, `outgoing_prompt`, `outgoing_fill` | What goes back to *this* client: a copy, kitty transfer packets, a display setting to act on. |
| `pane_pressed`, `tree_pressed`, `keys_placed` | Where this window's last press landed, which Find and Esc follow. |

Everything else is shared, including `editors` (with each `Editor`'s `top`, `left`,
`selections`, `found`), `panes`, `dock`, `threads`, `review`, `task_page`, `settings_page`,
`compass*`, `setup_page`, `inbox`, `settings`, `servers`, `team`, `message` (a word on the bar
is for everyone), and every cache.

### 3.3 The hard cases

**Dialogs that decide something about the workspace.** `Overlay::Confirm` (Save or Don't Save,
Stop or Keep Running, Delete, Overwrite or Reload, Discard a worktree, Remove an agent…) moves
out of `Overlay` to `App::asking: Option<Confirm>`, drawn over every view. Any client answers
it; the first answer wins and closes it everywhere. The broker already does this for an agent's
consent card (told to every window, answered once, `Note::Unasked` to the rest), so the rule is
the same in both places. Each client's own overlay (a palette, a menu) stays up under it.

**Overlays one window opened** are that window's: the palette open on a laptop is not on the
Desktop, and the Desktop's keys don't go into it. Keys a view sends go first to that view's
overlay, then to the shared `asking`, then to its focus.

**Input from two clients at once.** Events are taken in the order they arrive, each under its
own view (`App::with_view`). Two people typing into one file interleave, as two tmux clients do.
The view that sent the last key or press is the **sizing view** (`App::sizing_view`); see the
side pane.

**The side pane's terminals.** A PTY has one size. A session is sized by the sizing view's
layout of its pane, as tmux's `latest`; when another client takes over, the next frame drawn for
it resizes the session. A view whose pane is a different size draws the session's screen from
its top left, clipped where the pane is smaller and with the sheet's colour where it is larger.
`Dock` resizes sessions only while drawing or handling under the sizing view (one gate in
`Dock`'s resize path), so two clients never fight over a PTY's size each frame. The host's
`WATCH` mode is unchanged and still used by the team's watchers.

**The dock** (side pane): its tabs, groups, front tabs, side and percentage are shared and kept
in `state.json` as today. Shown or hidden and maximized are per view (§3.2).

**Pictures.** `Paint::Image` carries a `Bitmap` with an `id` that stands for its content. Bitmap
bytes cross once per client (§4.5) and are then named by id. A PDF page, a formula, a pasted
picture or a terminal-browser frame costs the same as today's first sending of that tile, and
nothing after.

**Theme and appearance.** Light or dark is per view, from each client's terminal background or
Desktop's appearance. A pasted diagram is drawn for the sheet it lands on (`Editor`'s dark
flag); with two views of different appearance it is drawn for the sizing view's.

**Status bar and the workspace bar.** The terminal client draws the bar and the layer above the
workspaces, from each server's `Summary`. Where the bar shares the status bar's row
(`Workspaces::share_row`), the client tells the server the columns to leave
(`Chrome::bar = BarPlace::SharedRow { left, right }`) and draws the bar into them after applying
the frame; the server's `Summary::status` says how much room its status bar needs, so the client
can choose. With the layer up, `Chrome::above` is set and the server draws only the foot
(`App::draw_foot`). In the Agents layout the left column is the client's, as today.

**Caches keyed by width.** A typeset page (`Editor::page`), the comment rows (`threads::Laid`)
and the minimap are cached for one width. Two views of different widths would lay a page out
afresh every frame. Each of those caches keeps the last two widths (a two-entry cache), which
B1 adds where it moves the fields.

**Notifications.** The terminal's notification and Desktop's system banner go out when no
attached client says its window is in front (`ClientMsg::Focus`). The server sends `Notify` to
every client; each decides as today (the terminal client's 10 s coalescing, Desktop's alerts),
so one person with two windows gets one banner per client at most.

### 3.4 Lifetimes

- **Start.** A client finds the folder's server on its socket, or starts one with
  `broker::launch` (renamed `server::launch`), apart from itself as the broker is now. It never
  starts one when asked for an identity (`--runtime`), as today.
- **Detach.** Closing a terminal, a hang-up, a dropped SSH link, closing a Desktop tab: the
  client goes, the server and everything in it stay. Nothing is asked.
- **Quit** in a client with others attached detaches that client and asks nothing. Quit in the
  last client asks what Quit asks today (unsaved files, Stop or Keep Running), and its answer is
  the workspace's: Stop ends the sessions and the server; Keep Running detaches and the server
  stays while anything runs.
- **End.** The server ends, as the broker does, when no client is attached, no request is under
  way and no session it looks after runs. It writes `state.json` first (`App::finish`), so
  unsaved edits are kept as on a hang-up today. A server with no client for 10 minutes stops its
  language servers, which come back on the next attach; a server holding agents with no window
  shouldn't hold two gigabytes of rust-analyzer as well on a shared machine.
- **Crash.** A panic in the server ends it; its sessions run on in their hosts. Clients see the
  stream end, say "The workspace's server stopped" with Restart, and restart it once on their
  own. The new one joins the hosts and reads `state.json` (at most one tick, half a second, of
  typing lost). Today the same panic ends the window.
- **Upgrade.** See §4.7.

## 4. The protocol

The crate is `crates/cellix-wire`. It depends on `serde`, `rmp-serde` (MessagePack, named
fields), `serde_bytes`, `flate2` and `cellix-render` with a new `serde` feature, and nothing
that needs a terminal or a window, so Desktop depends on it by path as it already compiles
`shell_path.rs` by path. It is published to crates.io with the rest.

### 4.1 Transport and framing

- **Locally**, the folder's own socket. A connection whose first line is `view 1\n` is handed
  by the route (`route::connection`, beside `attach` and `attach-runtime`) to the server's view
  listener, and the binary protocol begins. One socket keeps one identity, one permission check
  and one place for `--desktop-sessions` to look.
- **Desktop** always talks to a child process's stdin and stdout: `cellix attach --stdio
  [--runtime TOKEN] [--armor] FOLDER`, run locally, as `ssh host 'exec … cellix attach --stdio
  …'` (an exec channel without a PTY, so the stream is clean binary), or on a Vitrine console
  channel. The bridge (`bridge.rs`) starts or finds the server as the terminal client does, then
  copies bytes both ways. On a PTY (the Vitrine console) it puts its terminal in raw mode and,
  with `--armor`, writes each frame as one base64 line, a third larger and never mistaken for a
  console control sequence. One code path for every machine kind: Desktop never opens a socket
  itself.
- **Framing**, as the session hosts frame: `[kind: u8][length: u32 big-endian][payload]`, at
  most 64 MiB. Kind `b'm'` is a MessagePack message, `b'z'` the same deflated (used for payloads
  over 1 KiB when the view's link is remote, never locally), `b'b'` raw bitmap bytes following a
  `Bitmap` header. An unknown kind is skipped by its length.

### 4.2 Handshake and versions

```text
client → Hello    { major, minor, version, client, runtime?, display, caps }
server → Welcome  { major, minor, version, runtime, view, folder }
      or Refused  { reason, major, minor, version }
```

`major` and `minor` are `cellix_wire::MAJOR` and `MINOR`, separate from Cellix's version.
`Hello`, `Welcome`, `Refused`, `ClientMsg::Shutdown` and `ServerMsg::Bye` are frozen: their
shape never changes in any version, so any two Cellixes can always say who they are and ask
the other to step down.

- Same major: they talk. A message or field the reader doesn't know is ignored: messages are
  enums with a `#[serde(other)] Unknown` arm, new fields carry `#[serde(default)]`, and paint
  items are decoded one by one so an unknown `Paint` variant costs that item, not the frame (the
  client then draws that row's cells plain, which every painted row still holds). Anything a
  newer side wants to rely on is a `caps` flag the older side doesn't set.
- Different major: `Refused { reason: TooOld | TooNew }`. What the client does is §4.7.
- A change to a type `cellix-wire` sends (including `cellix-render`'s `Paint`, `Style`, `Font`,
  `Icon`) bumps `MINOR` when it only adds, `MAJOR` when it changes or removes. A test holds the
  encoding of a fixed grid against a checked-in file (`crates/cellix-wire/tests/golden/`), so a
  change that alters the bytes without a bump fails CI.

### 4.3 Client to server

```rust
enum ClientMsg {
    Input(Input),            // keys, typed text, mouse
    Resize(Display),         // size, cell pixels, interface size, row height, tier, link
    Focus(bool),             // the window is in front or not
    Look { light: bool, background: Rgb },
    Paste(Paste),            // Text | Picture { mime, bytes } | Files(Vec<FileItem>) | Paths(Vec<String>)
    Drop { x: f32, y: f32, items: Vec<Dropped> },   // Path | File(FileItem) | Text
    ClipboardAnswer { id: u32, picture: Option<Picture> },
    Transfer(String),        // a kitty OSC 5113 message, from the terminal client only
    Chrome(Chrome),          // the terminal client's bar and layer; Desktop never sends it
    Command(WireCommand),    // ShowCompass(bool), RequestQuit, KeepRunning, Stop, Detach, OpenFile(path)…
    Ack { seq: u64 },
    Shutdown { keep_sessions: bool },   // frozen
    Unknown,
}
```

`Input::Key` carries the key, `Mods { ctrl, alt, shift, cmd }` and whether it repeats;
`Input::Text` carries what the keyboard typed, an IME's commit included, taken as typing (one
character after another, not as a paste, so auto-indent and pairs behave as typed);
`Input::Mouse` carries the kind, the position in columns and rows with their fractions, and
the mods. The server converts these to `cellix_input::Event` (`server/input.rs`): Cmd with a
press counts as Ctrl, as `cmd_left` does now; Ctrl+J is Ctrl+J, never a line feed.

### 4.4 Server to client

```rust
enum ServerMsg {
    View(ViewFacts),         // changes to the view's chrome and transfer state
    Frame(Frame),
    Bitmap(BitmapHead),      // id, width, height, kind; its bytes follow as a b'b' frame
    ForgetBitmaps(Vec<u64>),
    Pointer(Pointer),        // default, pointer, text, grabbing, ew-resize, ns-resize…
    Title(String),
    Clipboard(String),       // put this on the person's clipboard (OSC 52's job today)
    ReadClipboard { id: u32 },          // Paste from Clipboard: a picture, if one was just pressed for
    Notify { title: String, body: String, kind: NotifyKind },
    Summary(Summary),        // for the client's chrome and Desktop's sidebar
    Transfer(String),        // kitty OSC 5113 packets, to the terminal client only
    Said(String),            // a line for a client that shows no status bar (Desktop's banner)
    Bye { reason: ByeReason },          // frozen: Stopped | Upgrading | Replaced | Shutdown
    Unknown,
}
```

`Summary` carries what the terminal client's bar, layer and Agents column and Desktop's sidebar
read from a workspace without drawing it: its title and branch, the tile's state, the agents'
rows, the inbox's items (ages in milliseconds, not `Instant`s), how many sessions stopped, what
it asks, the room its status bar wants, and Desktop's quit state (today's `ClientState`: can
keep, has jobs, dirty, the quit's result). It is sent when it changes, at most twice a second.

The server sends changed `ViewFacts` before the frame they describe. The terminal client
reads the status bar's paint range and item positions, the Agents layout, overlay and settling
state, and whether a file transfer is active. Only an active transfer calls for reading kitty
OSC 5113 replies. Older peers omit `transfer`, which defaults to false.

### 4.5 Frames

A frame is the change from the last grid sent to that client to the one just drawn for it.

```rust
struct Frame {
    seq: u64,
    base: u64,                    // the frame it applies to; 0 means from a blank grid
    size: (u16, u16),
    scroll: Option<ScrollHint>,   // { area: Rect, rows: i32 }: applied to the base first
    styles: Vec<Style>,           // this frame's style table
    runs: Vec<CellRun>,           // { x, y, cells: Vec<(symbol, style index)> }, from Grid::diff
    paint: PaintEdit,             // { keep_front: u32, keep_back: u32, put: Vec<Paint> }
    meta: Option<GridMeta>,       // cursor, caret, bands, edge, roomy, row_air, foot, row_bands,
                                  // turning, kept, cursor_shape, cursor_blinks, term_cursors
    regions: Option<Vec<Region>>, // #80; None means unchanged
}
```

- **Exact.** `cellix_wire::grid::apply(&mut base, frame)` makes the client's grid equal to the
  server's, field for field (`Grid::to_parts`/`from_parts` in `cellix-render` expose the private
  fields). The tests assert `==` after every frame.
- **Scrolling.** The view's `scrolled` (what `App::take_scroll` hands the terminal loop now)
  becomes a `ScrollHint`. Both sides first move the base's cells in the area, its columns only so a
  sidebar beside it isn't sent again (`cellix_wire::grid::shift`), and its paint that starts in the
  area (`Grid::scroll_paint`, new, dropping what leaves the
  area), then the diff is taken against that. A scroll then sends the rows that came into view,
  as tiles do today. The terminal client also hands the hint to its backend's `scroll`, so the
  glide on the direct tier is unchanged.
- **Paint** is edited, not resent: the list is kept in draw order, and the frame says how many
  items at the front and back stay and what replaces the middle. Typing a letter changes the
  items of one row; the rest stay.
- **Pictures.** The server keeps, per client, which bitmap ids it has sent and their bytes
  (`ledger::Sent`), sends a bitmap before the first frame that names it, and tells the client to
  forget the oldest past a budget (256 MiB locally, 64 MiB over a remote link). The client never
  evicts on its own. Coverage bitmaps (formulas) are a byte a pixel; pictures are RGBA,
  deflated over a remote link.
- **Idle sends nothing.** The caret's blink and spinners' steps are the client's: views drawn
  for a client are drawn with the caret shown and spinners at step 0 (`View::steady`), and the
  client takes its copy through `Grid::blink_to` and `Grid::turn_to` on its own clock, as the
  terminal loop already does between frames. A frame whose diff is empty isn't sent. An idle
  workspace sends nothing at all, as an idle window sends nothing now.
- **Flow.** Frames go as fast as the link takes them and no faster: at most three unacknowledged
  frames per client (`Ack { seq }`), and while three are out the client is only marked as
  wanting one. When an ack comes, the server draws the state as it is then and sends that. The
  server never queues frames; a slow link sees fewer, newer frames, never old ones arriving late.
  This is what ends the frozen screen while SSH catches up: there is no backlog to catch up on.
- **Pace.** At most one frame per client every 16 ms, except a key's echo, which goes at once
  (the terminal loop's rule today, moved per client). The tick, the disk look and output out of
  sight work as now, once for the workspace.

### 4.6 Regions (#80) on the wire

`Grid` gains `regions: Vec<Region>` (§7, chunk E). They travel as `Frame::regions`, the whole list
when it changes (there are a few hundred at most). The terminal client ignores them; `band_key`
doesn't hash them, so no tile changes because of them.

### 4.7 Versions in practice, and the VT fallback

Today any Desktop works with any Cellix because a terminal stream is stable. The structured
protocol trades that for typed events, so the cases have to be named:

1. **Desktop and the CLI it starts.** Desktop installs its own version of the CLI on every
   machine it reaches (bootstrap), so a bridge always matches Desktop.
2. **A client and a server started by an older Cellix**, still running with agents in it after
   an upgrade. This happens on every upgrade, for the terminal client and for Desktop alike.
   - Same major: attach. The status bar says once, quietly, "This workspace runs Cellix 0.37.0;
     Restart Workspace updates it".
   - Different major: the client says "This workspace runs Cellix 0.37.0, older than this one.
     Restart it to update: agents keep running." with **Restart Workspace**. That sends
     `Shutdown { keep_sessions: true }`: the old server writes `state.json`, says `Bye
     { Upgrading }` to its other clients and ends; the client starts a new server, which joins
     the hosts and reads the state back. Edits, tabs, comments and agents are kept; language
     servers start again. Nothing is restarted without that press, since other windows may be
     attached to the old one.
   - A server whose program an upgrade deleted is retired as brokers are now (`route::retire`),
     but by `Shutdown` rather than SIGTERM, so it writes its state first. SIGTERM also writes it
     (a handler that sets the loop's stop flag), for anything else that ends it.
3. **A 0.36 broker** still holding a folder with agents in it when 0.37 first opens the folder.
   It has no `App`, so retiring it loses nothing: the 0.37 client retires it as `retire` does
   (its program was replaced) and starts a 0.37 server, which watches the same hosts. The route's
   `PROTOCOL` goes to 2, so a 0.36 window still open somewhere is refused by the new server and
   says so.

**The VT fallback stays, for 0.37 only, and only where it's needed:** Desktop opens a workspace
over the terminal widget, as today, when the remote CLI has no `attach` mode (the `--help` probe
fails; a person's own older CLI on a machine Desktop may not install on), when the person turns
off Settings › Desktop › Draw Cellix directly (on by default; for comparing and for a way out
while 0.37 settles), and on Windows. The terminal client of 0.37 runs in that widget unchanged,
attached to the server like any terminal client, so the fallback costs nothing to keep and
needs no special server. Shells and the docked shell are terminals by nature and stay on it.
The fallback is removed in 0.38 if nothing has needed it.

### 4.8 Who may attach

- The socket lives in Cellix's private sockets folder (0700, checked as now by
  `private_folder`), and the server also checks that the peer's user is its own (`getpeereid` on
  macOS, `SO_PEERCRED` on Linux; `route::peer_pid` already reads the peer). Nothing listens on
  TCP, ever.
- Over SSH, SSH's own authentication is the gate; the bridge runs as the person and connects to
  the socket like any local client.
- `runtime` in `Hello` is not a secret and not authentication: it makes sure a reattach reaches
  the same server and never a stranger's replacement, as `--desktop-attach` does.
- The clipboard rules carry over exactly: `ReadClipboard` is answered only with a picture and
  only within 5 s of a press in that tab; a program's OSC 52 reaches `ServerMsg::Clipboard` only
  under `Session::copy_follows_a_press`. A paste or drop of files carries at most 20 MB a file
  and is kept in `.cellix/pasted` as pastes are.

### 4.9 Latency and bandwidth over SSH

- **The terminal client over SSH** runs on the far machine beside its server, and sends its
  terminal what it sends today. Nothing changes on the link.
- **Desktop over SSH**: a key goes up the link once and its frame comes back once, the same round
  trip as typing into a terminal over SSH today; the bridge adds a local hop on the far machine
  measured in microseconds. What changes is what comes back: words and shapes instead of
  rasterized tiles. Targets for 0.37 (to be measured by chunk A's `wire_sizes` example and then by
  `harness/x perf` with a remote-link case):

| Case | Today (pixels over the PTY) | Target |
|---|---|---|
| A key's echo in a file | about 4 KB, one row's tile | under 1 KB |
| A wheel notch in code | 6 KB a line of new tiles | under 3 KB |
| A first frame at 1080p | 194 KB of tiles | under 60 KB deflated |
| Idle, caret blinking | a placement each half second | 0 bytes |
| A spinner turning | 83–91 B a step | 0 bytes |

  If pages (Markdown and LaTeX, which are mostly paint) or terminal-browser's frames miss these,
  that is found in the first days (§7.4), not at release.
- **Reconnecting** shows the last frame, marked stale and taking no input (recovery's
  `Reattaching` state), then the first frame from the server is a whole one from blank. Nothing
  typed is replayed.

## 5. The clients

### 5.1 The terminal client

The terminal client is today's `terminal.rs` loop with the `App` taken out of it:

- `Workspaces` (`workspaces.rs`) keeps a list of workspaces, each now `Workspace { space: Space,
  server: Option<cellix_agent::Server> }` with `enum Space { Local(Box<App>), Remote(client::Remote) }`.
  `Space` answers the 50-odd calls `Workspaces` and `above.rs` make on an `App` today (§7, chunk
  C, lists them); `Local` calls the `App`, `Remote` sends a message or reads the last `Summary`
  and frame.
- A frame applied to `Remote`'s grid is what `Space::draw` copies into the client's grid; the
  bar, layer and Agents column are drawn over it as now; then the **existing backend** presents
  it. Cells, Kitty direct and placeholders, tiles as files, the glide, the blink, the tour's
  screen text (`CELLIX_SCREEN_TEXT`): all as they are, because what reaches the backend is a
  `Grid` exactly like the one `App::draw` makes today. That is why the tour, `harness/x mux`
  and every PTY test still mean what they meant.
- Terminal I/O stays in the client: detection, mouse modes, paste events and the clipboard
  reader, kitty file transfer (relayed as `Transfer`), notifications (from `Notify`), the
  pointer shape (from `Pointer`), OSC 52 (from `Clipboard`).
- `Local` stays a first-class mode, not a leftover: `cellix --wait` (an editor for another
  program, gone in a moment), `CELLIX_NO_BROKER=1`, Windows (no broker there yet), and the unit
  tests that build `Workspaces` over real `App`s.

### 5.2 Desktop

A Cellix workspace tab becomes `CellixView` (`desktop/src/cellix_view.rs`) beside the
`Terminal` widget, which shells keep.

- **Link** (`desktop/src/wire_link.rs`): spawns the bridge (local, `ssh`, or a console channel
  through `terminal/console.rs`), reads frames on a thread, pokes egui to repaint, and owns the
  generation as `Pty` does now, so a stale stream can't touch a newer view. Reconnect, Retry and
  Reopen Folder keep `recovery.rs`'s states and identities; only the command changes from
  `--desktop-attach TOKEN THEME FOLDER` to `attach --stdio --runtime TOKEN FOLDER`.
- **Drawing for #79** (`desktop/src/grid_paint.rs`): keep a `Grid` by applying frames; cut it
  into bands as the pixel backend does (`band_key`, moved from `cellix-term` to `cellix-render`
  so both can use it); rasterize each band with `cellix_render::SoftwareRasterizer` at the
  window's cell size in device pixels, only for keys not already in the texture cache; upload as
  egui textures through what `graphics.rs` does now. This is the pixel tier's own drawing, done in
  Desktop, so Desktop and Ghostty show the same pixels, measured by the same fonts the server
  measured with. The caret, the terminal panes' cursors, the blink and the spinners are drawn
  and turned locally. A scroll hint moves textures as the direct tier's glide moves placements.
- **Input**: egui's keys, text, IME commits, pointer, wheel and modifiers become `Input`.
  Desktop's own shortcuts (Cmd+Q, Cmd+W, Cmd+C/V/X, Cmd+K…) are handled first, as
  `desktop_palette_and_layout_shortcuts_preserve_modifiers` holds now; everything else goes
  through. No byte encoding, no application-cursor mode, no bracketed paste.
- **Paste and drops**: text is `Paste::Text`; a picture (egui's `PasteImage`, read again from
  the clipboard as `pictures.rs` does) is `Paste::Picture`; a Finder copy is read as its file
  list and sent as `Paste::Files` where the server is remote (as `Paths` where it is on this Mac);
  a file dropped on the window is `Drop` at the pointer, with its bytes for a remote server.
- **Clipboard**: `Clipboard` puts text on the system clipboard with `arboard`; `ReadClipboard`
  is answered as `pictures.rs` answers the passwordless read now.
- **Resize** in pixels becomes columns and rows of the chosen cell size; focus, appearance and
  the window's scale go as `Focus`, `Look` and `Resize`.
- **What Desktop read from OSC 777** (ready and identity, the quit state, the inbox mirror) comes
  from `Welcome` and `Summary`; Compass's show and hide is `Command::ShowCompass(bool)`.

### 5.3 What stays as it is in 0.37

- `cellix pane` (inside Claude Code) keeps its own headless `App`, attached to the route as a
  `pane` window as now. Making it a client of the server is 0.38.
- The folder picker (`--desktop-pick`) stays on Desktop's terminal widget: it is short-lived,
  runs before any workspace exists, and already keeps its own PTY through the handshake.
- Windows: the bridge runs the server inside itself, so a Desktop tab there talks the protocol
  but its workspace ends with Desktop, as it does today.

## 6. Migration with a green tree

Each step below is commits that pass `harness/x verify` on their own.

1. **Types first.** `cellix-wire` with every type in §4 and Appendix A, compiling, with no logic
   beyond framing. Merged first, within a day, so everyone codes against the same types.
2. **Views inside the App.** `View` moved out of `App` with no change in behaviour: one view, id
   0, in every existing test. Then `App::add_view`, `with_view`, `draw_view`, `asking` and the
   sizing view, with new `App` tests for two views.
3. **Server and client in one process.** `server::Core` owns an `App` and its views and makes
   frames; `client::Remote` applies them; they talk through `cellix_wire::Pipe` (bytes in memory,
   through the real encoder and decoder). `CELLIX_SERVER=inproc` makes the terminal client use
   it for every workspace. CI's Linux check runs the PTY tests once more under it; the tour runs a
   subset under it. Default is still `Local`.
4. **Out of process.** `cellix serve FOLDER` (with `workspace-broker` as an alias, for brokers a
   0.36 window launches during the upgrade) runs `Core` over the folder's socket;
   `client::Remote` connects to it. The default flips to `process` where a broker could run
   (Unix, not `--wait`); `CELLIX_SERVER=local` keeps the old way for a release. The whole PTY
   suite, the tour and `harness/x mux` run in this mode from here on.
5. **The bridge.** `cellix attach --stdio` and its tests.
6. **Desktop draws directly.** `CellixView` behind Settings › Desktop › Draw Cellix directly,
   default on, with the fallback of §4.7. Desktop's existing tests that drive a real CLI
   (`cli-smoke`) run against the bridge.
7. **Regions.** `Grid::regions` and the tagging (terminal unchanged, tests prove it), then
   Desktop's native renderer once the canvas is approved.

### 6.1 Keeping the existing tests meaningful

- **`App` tests** (the bulk) build an `App` and drive it with events and read its `Grid`. They
  go on doing exactly that: the `App` is the same, with one view. Nothing about them changes
  except where B1's field moves touch a test's direct field access (`app.size` becomes
  `app.view.size`).
- **PTY tests** in `crates/cellix/tests` start the real binary in a real terminal. From step 4
  that binary is a client that starts a server, apart; they test the real thing. Their HOME and
  sockets folder are already their own. A server start must take under 150 ms, measured, so the
  suite's time doesn't grow.
- **The tour** drives the terminal client and photographs what its backend drew. Same pictures,
  plus one scene group for two clients (§6.2).
- **Desktop's tests** that start the real CLI keep doing so, through the bridge.

### 6.2 New tests (names are the ledger's)

| Test | Where | Proves |
|---|---|---|
| `a_client_grid_equals_the_server_grid_after_every_frame` | cellix-wire | Random grids and edits, scrolls included: `apply(encode)` is exact. |
| `a_scroll_sends_only_the_rows_that_came_into_view` | cellix-wire | The scroll hint works; bytes bounded. |
| `a_picture_crosses_once_per_client` | cellix-wire | The bitmap ledger. |
| `an_unknown_message_or_paint_from_a_newer_peer_is_skipped` | cellix-wire | Minor-version tolerance. |
| `the_encoding_of_the_golden_grid_is_unchanged` | cellix-wire | Shape changes need a version bump. |
| `two_views_draw_the_same_file_at_their_own_sizes` | app tests | Per-view size, shared caret. |
| `a_menu_opened_in_one_view_is_not_in_the_other` | app tests | Per-view overlays. |
| `a_save_question_shows_in_every_view_and_one_answer_closes_it` | app tests | `asking` is shared. |
| `the_side_pane_takes_the_size_of_the_view_that_typed_last` | app tests | The sizing view. |
| `pty_detach_and_attach_keeps_unsaved_edits_and_the_agent_running` | PTY | Type, kill the client, start it again: same text, same agent, no question. |
| `pty_two_terminal_clients_show_one_workspace_at_their_own_sizes` | PTY | Two clients, a key in one shows in the other. |
| `pty_a_server_with_no_client_and_nothing_running_ends` | PTY | Lifetime. |
| `pty_an_outdated_server_is_restarted_without_losing_edits` | PTY | Upgrade path (`CELLIX_WIRE_MAJOR_FOR_TEST` makes a server claim another major). |
| `pty_a_crashed_server_is_restarted_by_its_client` | PTY | `CELLIX_SERVER_PANIC_FOR_TEST`. |
| `the_bridge_relays_a_whole_session_over_stdio` | PTY | `attach --stdio`, with and without `--armor`. |
| `desktop_draws_the_grid_the_server_sent` | Desktop (`cli-smoke`) | Real CLI through the bridge; the drawn texture's text matches the server's grid text. |
| `ctrl_j_reaches_cellix_from_desktop_as_ctrl_j` | Desktop | The bug class is gone. |
| `a_picture_pasted_into_cellix_over_ssh_arrives_as_a_picture` | Desktop | Rewritten for the protocol (test kept, transport changed; said in PROGRESS). |
| `desktop_keeps_the_last_frame_while_reconnecting` | Desktop | Stale view, no input, whole frame after. |
| `desktop_falls_back_to_the_terminal_for_a_cli_without_attach` | Desktop | The fallback. |
| `regions_change_nothing_the_terminal_draws` | cellix-term | Tiles hash and cells unchanged with regions present. |

Tour: a scene group `two_clients` (a second client attached at another size, a menu open in one
only, a save question in both) taking pictures from both clients.

## 7. Work breakdown

Five chunks, each a builder in its own worktree off `release/0.37.0`, rebased onto it after A's
first commit lands (isolation worktrees start at the session's first HEAD, so each builder resets
onto the integration branch before starting). One feature per commit, `merge --no-ff` per
branch, one verify per merge.

### 7.1 The chunks

**A. `cellix-wire`: the protocol** (crate `crates/cellix-wire`, plus small additions to
`cellix-render`). Owner of every type in Appendix A.

1. Types-only commit (day 1, merged first): messages, `Display`, `Summary`, `Frame`, `Input`,
   framing, `Pipe`; `cellix-render`'s `serde` feature and `Grid::to_parts`/`from_parts`;
   `band_key` moved into `cellix-render` as `cellix_render::band_key` (re-exported from
   `cellix-term` so nothing else changes).
2. `grid::encode`/`apply`, `ScrollHint`, `PaintEdit`, `Grid::scroll_paint`.
3. `ledger::Sent` (server) and `ledger::Held` (client) for bitmaps.
4. The golden encoding and the property tests.
5. `examples/wire_sizes.rs`: drives an `App` through recorded inputs (a file, a page, a scroll,
   the tour's surfaces via `harness/x snapshot`'s scenes) and prints frame bytes beside
   `PixelBackend`'s bytes for the same grids. First numbers by day 3.

**B1. Views in the App** (`crates/cellix/src/app.rs`, `app/*`, new `app/view.rs`). While B1 is
open, nobody else edits `app.rs` beyond one-line hooks; E's call sites wait for it.

0. Day 1, merged with A's types: the pinned methods of §7.2 as stubs (one view, id 0;
   `with_view` runs the closure; `summary` fills what it can), so B2 and C code against the
   real signatures without touching `app.rs` themselves.
1. Move the fields of §3.2 into `View`; one view; all tests green.
2. `App::add_view(Display) -> ViewId`, `remove_view`, `with_view`, `draw_view`, `set_chrome`,
   `sizing_view`; `Overlay::Confirm` to `App::asking`; per-view theme; `View::steady`.
3. The sizing gate in `Dock`'s resize path; two-entry width caches for pages, comment rows and
   the minimap.
4. The four `App` tests of §6.2.

**B2. The server** (`crates/cellix/src/server.rs`, `server/input.rs`, `bridge.rs`, `broker.rs`,
`main.rs`, `cellix-agent/src/route.rs`).

1. `server::Core`: owns the `App`, attaches it to the route in-process, drains requests as
   `Workspaces::poll` does, ticks, polls, and per client draws, encodes and sends with the flow
   rules of §4.5. Coded against B1's pinned methods, which are stubs on one view until B1's
   later steps fill them in.
2. The headless loop: `wake` without a terminal (`wake::start_headless`, waiting on the pipe
   alone), SIGTERM writing state, `Shutdown`, `Bye`, idle language servers stopped.
3. `cellix serve` (and the `workspace-broker` alias); the route's `view 1` hand-off
   (`route::Desk::views`); peer user check; `PROTOCOL = 2`; graceful `retire`.
4. `cellix attach --stdio [--armor] [--runtime]`; Windows in-process.
5. The server-side PTY tests of §6.2.

**C. The terminal client** (`crates/cellix/src/client.rs`, `workspaces.rs`, `above.rs`,
`terminal.rs`).

1. `enum Space { Local, Remote }` with today's behaviour on `Local` (pure refactor, green). The
   calls `Space` must answer, from `Workspaces` and `above.rs` now: `handle`, `run`, `draw`,
   `draw_foot`, `poll`, `serve`, `tick_mark`, `take_printed`, `update_deadline`, `soon`,
   `set_measure`, `set_window_focused`, `workspace().root()`, `home`, `desktop`, `size`, `say`,
   `open`, `tab_for`, `inbox`, `inbox_shared`, `above`, `above_card`, `agent_rows`,
   `agents_rail`, `agents_layout`, `rail_width`, `layout_session_active`, `stopped_count`,
   `asking`, `answerable`, `revive_all`, `status_room`, `status_paint`, `status_tail`,
   `status_full_room`, `status_bell`, `command_for`, `can_run`, `overlay_is_open`,
   `agents_elsewhere`, `workspace_request`, `set_branch`, `use_compass_hit`, `unpoint`,
   `schedule_brief`, `request_desktop_quit`, `open_project_compass`, `look_at_agent`,
   `compass_looked`, `closing_workspace`, `theme`, `background`, `has_session`, `measure`,
   `compass`, `quit`, `in_front`. Test-only helpers stay on `Local`.
2. `client::Remote` over `Pipe` with `server::Core` in-process (`CELLIX_SERVER=inproc`).
   Until B2's `Core` lands, against a fake `Core` that sends recorded frames from A's fixtures.
3. Over the socket: connect, start the server, `Welcome`/`Refused`, version messages and
   Restart Workspace, reconnect after a crash.
4. Relays: clipboard and paste events, kitty transfer, notifications, pointer, the theme on
   focus regained, `Chrome` from the bar and the layer.
5. Default flip to `process`; tour group `two_clients`.

**D. Desktop draws directly** (`desktop/src/cellix_view.rs`, `wire_link.rs`, `grid_paint.rs`,
changes in `terminal.rs`, `workspace.rs`, `recovery.rs`, `bootstrap.rs`, `preferences.rs`).

1. `grid_paint` first, offline: draw a `Grid` loaded from A's fixture files into an egui texture
   cache and compare with `harness/x snapshot`'s PNG of the same scene, pixel for pixel. No
   server needed; can start on day 1 against A's types.
2. `wire_link` over a child's stdio, generations, reconnect; `CellixView` showing frames.
3. Input, Cmd shortcuts, IME and text, the wheel; paste, pictures, files, drops, clipboard.
4. `Summary` into the sidebar, alerts and the quit flow; Compass show and hide.
5. The probe for `attach` in `bootstrap.rs`, the fallback, the setting.
6. The Desktop tests of §6.2.

**E. Regions (#80)** (`cellix-render/src/region.rs`, `grid.rs`; then call sites in `app.rs` and
views; then `desktop/src/native.rs`).

1. `Region`, `RegionKind`, `Grid::tag_since`; tagging inside `Grid`'s own helpers (`button`,
   `row_button`, `large_button`, `large_button_between`, `chip`, `row_chip`, `panel`, `popup`,
   `exact_popup`, `field`, `wash`), which covers most buttons, chips, cards and popups with no
   change in `app.rs`. `regions_change_nothing_the_terminal_draws`.
2. After B1 merges: explicit tags where the helpers don't reach: editor and side-pane tab
   strips, menus and their items, the palette, dialogs, tooltips, list rows (Explorer, Agents,
   Source Control, Notifications), scroll areas, sashes, images, the status bar's items.
3. After the canvas is approved: Desktop's renderer for the region kinds the design gives
   native treatment (§8), drawing them with egui in place of their paint range, with hover from
   Desktop's own pointer.

### 7.2 Interfaces pinned between chunks

These names and signatures are fixed now; a chunk that needs to change one says so to the lead
before changing it, since another chunk is coding against it.

- **A ↔ everyone**: the crate `cellix_wire` and its public items in Appendix A; `cellix_render`
  gains `serde` (feature), `GridParts`, `Grid::to_parts`, `Grid::from_parts`,
  `Grid::scroll_paint`, `band_key`.
- **B1 ↔ B2**: in `crates/cellix/src/app/view.rs`:
  ```rust
  pub type ViewId = u32;
  impl App {
      pub fn add_view(&mut self, display: &cellix_wire::Display) -> ViewId;
      pub fn remove_view(&mut self, view: ViewId);
      pub fn with_view<R>(&mut self, view: ViewId, f: impl FnOnce(&mut App) -> R) -> R;
      pub fn draw_view(&mut self, view: ViewId, grid: &mut Grid);
      pub fn set_display(&mut self, view: ViewId, display: &cellix_wire::Display);
      pub fn set_chrome(&mut self, view: ViewId, chrome: &cellix_wire::Chrome);
      pub fn take_outgoing(&mut self, view: ViewId) -> Outgoing; // clipboard, transfer packets, pointer, display asks
      pub fn summary(&self) -> cellix_wire::Summary;
      pub fn sizing_view(&self) -> ViewId;
  }
  ```
  `with_view` swaps the parked `View` into `self.view` and back; `ViewId` 0 is the view every
  existing test has.
- **B2 ↔ C**: in `crates/cellix/src/server.rs`:
  ```rust
  pub struct Core { /* App, clients, route link */ }
  impl Core {
      pub fn new(app: App, server: Option<cellix_agent::Server>) -> Core;
      pub fn connect(&mut self, conn: cellix_wire::ServerConn) -> io::Result<()>; // reads Hello, answers
      pub fn step(&mut self, now: Instant) -> Step; // Step { next: Option<Instant>, ended: bool }
  }
  pub fn launch(root: &Path) -> io::Result<()>;          // was broker::launch
  pub fn run(root: &Path) -> io::Result<()>;             // `cellix serve`
  ```
  and in `crates/cellix/src/client.rs`:
  ```rust
  pub struct Remote { /* conn, grid, summary, version */ }
  impl Remote {
      pub fn connect(root: &Path, display: &Display, runtime: Option<&str>) -> io::Result<Remote>;
      pub fn in_process(core: Rc<RefCell<server::Core>>, display: &Display) -> Remote;
      pub fn send(&mut self, msg: ClientMsg);
      pub fn poll(&mut self) -> Polled; // frames applied, summaries, outgoing for the terminal
      pub fn grid(&self) -> &Grid;
      pub fn summary(&self) -> &Summary;
  }
  ```
- **B2 ↔ D**: the command line `cellix attach --stdio [--armor] [--runtime TOKEN] [--theme
  dark|light|auto] FOLDER`, its exit codes (0 detached, 78 the folder or the identity is gone, as
  `--desktop` now, 75 refused for version with the server's version on stderr as `cellix: server
  0.37.0 major 1`), and that it speaks nothing on stdout but frames.
- **A ↔ E**: `cellix_render::Region` and `RegionKind` (Appendix A) and `Frame::regions`.

### 7.3 Order of merging

1. A's types-only commit and B1's stubs (day 1).
2. B1 step 1 (the mechanical move), as soon as it's green: it touches the most lines, so it goes
   in early and everyone rebases once.
3. A's encode/apply and ledger; B1's remaining steps; E step 1.
4. B2 steps 1–3 and C steps 1–2: the in-process mode, with `CELLIX_SERVER=inproc` in CI.
5. B2 steps 4–5 and C steps 3–5: the default flips to the server.
6. D, steps 1–6.
7. E step 2, then E step 3 after the canvas is approved.

Then the release review: the whole tour (this touches what every surface shares), the
`ui-expert` on it, `harness/x hand` for Desktop, and `harness/x perf` against 0.36.0.

### 7.4 The risks, and how each is taken down early

1. **The view move touches most of `app.rs`** (53,000 lines, and 62,000 more in `app/`; `self.overlay`
   alone is read 178 times in `app.rs`, `self.size` 102) and
   could leave a per-window field shared, which shows only with two clients. Taken down by doing
   it first and mechanically, by the table in §3.2, with app.rs closed to other chunks while it's
   open, and by the four two-view tests. Anything found later moves with a test of its own.
2. **Frames bigger than tiles over SSH**, for pages (mostly paint) and pictures. Taken down by
   A's `wire_sizes` in the first three days on the tour's own surfaces, before Desktop's link
   exists. If pages are too big, the fallbacks in order: per-row paint keys (send a row's paint
   as `on_row` slices keyed by `band_key`, which the client caches as tiles are cached), then
   letting the server rasterize bands for Desktop and send them as bitmaps (today's cost,
   structured).
3. **Server lifetime and upgrades with agents running**: a server that never ends, or one that
   ends and loses edits. Taken down by B2 building `Shutdown`, SIGTERM and the end rule before
   the client exists, with `pty_an_outdated_server_is_restarted_without_losing_edits` and
   `pty_a_server_with_no_client_and_nothing_running_ends`.
4. **Desktop's fidelity**: keys, IME, dead keys, Cmd, the wheel, Retina and fractional scale.
   Taken down by D drawing offline from fixtures on day 1 and comparing pixels with
   `harness/x snapshot`, and by moving the existing key tests
   (`option_word_keys_preserve_modifiers_for_client_and_full_screen_apps`,
   `desktop_palette_and_layout_shortcuts_preserve_modifiers`) to the protocol first.
5. **The test suite's time and flakiness** with a server started per test. Taken down by
   measuring the server's start (under 150 ms) in B2 step 3, and by `CELLIX_APART=session` in
   tests, which skips launchd.
6. **Two clients at different sizes** thrashing width caches or a PTY's size. Taken down by the
   sizing gate and the two-entry caches in B1, and by the `two_clients` tour group.
7. **Text measured on the server and drawn in Desktop** drifting apart, which would put carets
   between letters. Not a risk for #79, since Desktop draws text with the same rasterizer and
   fonts the server measures with; it becomes one if #80's design wants Desktop's own text
   drawing (§8).

### 7.5 Effort

In builder-days (one agent, working through the guard), with the uncertainty said:

| Chunk | Days | Notes |
|---|---|---|
| A | 3 | Types day 1; encode/apply and tests 1.5; measurements 0.5. |
| B1 | 3–4 | Mostly mechanical; the length of `app.rs` is the cost. |
| B2 | 4–5 | The loop is `terminal.rs`'s without the terminal; lifecycle and upgrade are the work. |
| C | 4 | `Space` refactor 1; relays and versions 2; flip and tour 1. |
| D | 6–8 | Input fidelity and the reconnect paths are most of it. |
| E | 2 + 4 | Tags and wire 2; the renderer 4 after approval. |
| Integration and release review | 3 | Whole tour, ui-expert, hand checks, perf. |

About 30 builder-days; with five builders at once and the merges of §7.3, about two weeks to a
build the person can test, the renderer of #80 last.

## 8. What the #80 canvas must decide

The boards should show Desktop beside the terminal's pixel tier for the same screen, light and
dark, so the difference is judged where it's seen. What the design has to settle:

1. **Which regions are drawn natively in Desktop** (the rest keep the pixel tier's drawing). The
   proposal to react to: buttons (primary, secondary, quiet, danger, icon), tabs (editor and side
   pane), chips and badges, cards and panels with their shadows, menus and context menus,
   dialogs, tooltips, list rows' hover and selection, scrollbars, sashes between panes, focus
   rings. Not native: code and its gutter, terminal panes, typeset pages and PDFs, the minimap.
2. **Text.** Whether Desktop keeps the server's fonts and rasterizer (Inter and JetBrains Mono,
   cosmic-text, the same widths the server measured: no drift) or draws some text natively. The
   recommendation is to keep them: they are real fonts at the display's own resolution already.
   If native text is wanted anywhere (menus?), where, and that a run may be cut short by its
   measured width.
3. **Sizes stay** 13 pt words and 16/13/24 icons (0.9.2's VS Code sizes), and the 8 px air rule
   holds in Desktop as in the terminal; the boards show both.
4. **Hover.** For each native kind: what hover looks like (wash colour and strength, border),
   pressed, selected, disabled and keyboard focus; whether hover appears at once or fades (and
   for how long); the pointer's shape. Desktop shows hover from its own pointer at once, without
   waiting for the server.
5. **Menus.** Cellix-styled menus drawn in Desktop (the same on every OS and close to the
   terminal's) or the system's own menus (NSMenu on macOS). Separators, shortcuts on the right,
   submenus, checked items, disabled items, the width rule.
6. **Shadows and elevation.** How many levels (card, menu, dialog), blur, offset and opacity in
   light and dark; whether a dialog dims what's behind it.
7. **Motion.** Opening and closing of menus and dialogs (none, or a short fade), tab drag, a
   button's press. Scrolling stays immediate, as decided (like Claude Code and vim, no ease to
   wait for); the board should say whether trackpad scrolling moves by pixels between lines in
   Desktop. Everything still honours Settings' Motion off.
8. **Scrollbars.** Always shown, shown while scrolling, or overlay; their width and hit area.
9. **Corners and borders.** Radii per kind (the grid's panels use percentages of a row today),
   hairline weight at 1x and 2x.
10. **Drag and drop feedback.** A dragged tab's ghost, where it would land, a file dragged in from
    Finder.
11. **The status bar and the workspace foot** in Desktop, where Desktop's own window bar already
    holds notifications and settings (Desktop host section of DESIGN).
12. **What stays the same on purpose**: layout, measures, colours and words are the terminal's,
    so a person moving between the terminal and Desktop finds everything in its place.

## 9. Left for after 0.37

- Per-client editor scroll and cursors (two people in two places of one file): split `Editor`
  into a document and a view.
- `cellix pane` as a client of the server.
- The folder picker on the protocol.
- A server per machine that holds several workspaces, if attaching to many folders from Desktop
  turns out to cost too many processes.
- Removing the VT fallback.

## Appendix A. The pinned types

```rust
// crates/cellix-wire/src/lib.rs
pub const MAJOR: u16 = 1;
pub const MINOR: u16 = 1;
pub const GREETING: &str = "view 1";       // first line on the folder's socket
pub const MAX_FRAME: u32 = 64 << 20;

pub mod frame {                             // [kind][u32 BE length][payload]
    pub const MSG: u8 = b'm';
    pub const DEFLATED: u8 = b'z';
    pub const BYTES: u8 = b'b';
}
pub fn write<W: std::io::Write, T: serde::Serialize>(w: &mut W, msg: &T, deflate: bool) -> std::io::Result<usize>;
pub fn read<R: std::io::Read>(r: &mut R) -> std::io::Result<Incoming>; // Incoming::Msg(Vec<u8>) | Bytes(Vec<u8>)

pub trait Conn<Out, In> {                   // a socket, a child's stdio, or a Pipe's end
    fn send(&mut self, msg: &Out) -> std::io::Result<()>;
    fn send_bytes(&mut self, bytes: &[u8]) -> std::io::Result<()>;   // a bitmap's bytes
    fn try_recv(&mut self) -> Option<In>;
    fn closed(&self) -> bool;
}
pub type ServerConn = Box<dyn Conn<ServerMsg, ClientMsg>>;
pub type ClientConn = Box<dyn Conn<ClientMsg, ServerMsg>>;
pub struct Pipe;                            // Pipe::pair() -> (ServerConn, ClientConn): in memory, through the real codec

#[derive(Serialize, Deserialize)]
pub struct Hello {
    pub major: u16, pub minor: u16,
    pub version: String,                    // Cellix's CARGO_PKG_VERSION
    pub client: ClientKind,                 // Terminal | Desktop | Test
    pub runtime: Option<String>,            // 32 hex: reattach to this server only
    pub display: Display,
    pub caps: Caps,
}
pub struct Caps { pub regions: bool, pub bitmaps: bool, pub clipboard_read: bool, pub files: bool }
pub struct Welcome { pub major: u16, pub minor: u16, pub version: String, pub runtime: String, pub view: u32, pub folder: String }
pub struct Refused { pub reason: RefuseReason, pub major: u16, pub minor: u16, pub version: String }
pub enum RefuseReason { TooOld, TooNew, WrongRuntime, Busy }

pub struct Display {
    pub cols: u16, pub rows: u16,
    pub cell: Option<(u16, u16)>,           // device pixels; None on the cell tier
    pub scale: f32,                         // device pixels per point (Desktop), 1.0 in a terminal
    pub interface_size: u16,                // percent
    pub rows_tall: f32,                     // lines per row (Settings' Row height); 1.0 = the terminal's line
    pub tier: Tier,                         // Cells | Placeholder | Direct | Desktop
    pub light: Option<bool>,
    pub background: Option<Rgb>,
    pub theme: Option<String>,              // Desktop's dark | light | auto
    pub link: Link,                         // Local | Remote
    pub wheel_lines: u8,
}

pub enum Input {
    Key { key: Key, mods: Mods, repeat: bool },
    Text(String),
    Mouse { kind: MouseKind, x: f32, y: f32, mods: Mods },  // columns and rows with fractions
}
pub enum Key { Char(char), Enter, Tab, BackTab, Backspace, Delete, Esc, Left, Right, Up, Down,
               Home, End, PageUp, PageDown, F(u8) }
pub struct Mods { pub ctrl: bool, pub alt: bool, pub shift: bool, pub cmd: bool }
pub enum MouseKind { Left, Middle, Right, Up, Drag, Move, ScrollUp, ScrollDown, ScrollLeft, ScrollRight }

pub enum Paste { Text(String), Picture(Picture), Files(Vec<FileItem>), Paths(Vec<String>) }
pub struct Picture { pub mime: String, #[serde(with = "serde_bytes")] pub bytes: Vec<u8> }
pub struct FileItem { pub name: String, #[serde(with = "serde_bytes")] pub bytes: Vec<u8> }
pub enum Dropped { Path(String), File(FileItem), Text(String) }

pub struct Chrome {
    pub bar: BarPlace,                      // None | OwnRow | SharedRow { left: u16, right: u16 }
    pub above: Option<AboveTab>,            // Workspaces | Projects | Notifications
    pub workspaces: u16,
    pub inbox_shared: Vec<InboxItem>,       // every workspace's, for the bell
    pub agents_column: Option<u16>,         // the Agents layout's left column, drawn by the client
    pub front: bool,                        // this workspace is the one shown
}
pub enum WireCommand { ShowCompass(bool), RequestQuit, KeepRunning, Stop, Detach, OpenFile(String), Unknown }

pub enum ClientMsg { /* §4.3 */ }
pub enum ServerMsg { /* §4.4 */ }

pub struct Summary {
    pub title: String,
    pub folder: String,
    pub branch: Option<String>,
    pub tile: TileState,                    // NeedsYou | Working | Done { ago_ms } | Stopped(n) | Idle | Nothing
    pub agents: Vec<AgentRow>,              // icon, name, urgency, ago_ms, detail, session, parent
    pub inbox: Vec<InboxItem>,              // kind, key, title, detail, ago_ms, target, answerable
    pub stopped: u32,
    pub asking: bool,
    pub status: StatusRoom,                 // { tail: u16, full: u16 }: what the status bar needs
    pub quit: QuitState,                    // can_keep, has_jobs, dirty, result (Desktop's ClientState)
    pub version: String,
    pub context: Option<u8>,
    pub changes: bool,
}

pub struct Frame { /* §4.5 */ }
pub struct ScrollHint { pub area: Rect, pub rows: i32 }
pub struct CellRun { pub x: u16, pub y: u16, pub cells: Vec<(CompactString, u16)> }
pub struct PaintEdit { pub keep_front: u32, pub keep_back: u32, pub put: Vec<rmpv::Value> } // each a Paint
pub struct GridMeta { /* every GridParts field but cells and paint */ }
pub struct BitmapHead { pub id: u64, pub width: u32, pub height: u32, pub kind: Pixels, pub deflated: bool }

pub mod grid {
    pub fn encode(base: &Grid, next: &Grid, scroll: Option<ScrollHint>, sent: &mut ledger::Sent)
        -> (Frame, Vec<BitmapHead>);        // bitmaps to send first, with their bytes
    pub fn apply(grid: &mut Grid, frame: Frame, held: &ledger::Held) -> Result<(), ApplyError>;
}

// crates/cellix-render/src/region.rs (#80)
pub struct Region {
    pub id: u64,                            // stable while it's the same thing: kind and its owner's key
    pub kind: RegionKind,
    pub bounds: Bounds,                     // paint units
    pub paint: (u32, u32),                  // the range of grid.paint drawn for it
    pub state: u8,                          // HOVER | PRESSED | SELECTED | DISABLED | FOCUSED | DIRTY bits
    pub label: Option<String>,
}
pub enum RegionKind {
    Button(ButtonStyle),                    // Primary | Secondary | Quiet | Danger | Icon
    Tab { closable: bool },
    Chip, Badge, Card, Panel, Dialog, Tooltip, Field, ListRow, StatusItem, Spinner,
    Menu, MenuItem { shortcut: Option<String>, separator_before: bool, checked: Option<bool> },
    Toggle { on: bool },
    ScrollArea { content_rows: u32, top: u32 },
    Sash { across: bool },
    Image { bitmap: u64 },
    TextRun,
}
impl Grid {
    pub fn tag_since(&mut self, from_paint: usize, kind: RegionKind, bounds: Bounds, key: u64);
    pub fn regions(&self) -> &[Region];
}
```
