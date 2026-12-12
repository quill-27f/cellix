# Layouts: several agents in view at once, as herdr does

Approved by the person on 11 December 2026 from the design canvas; to be built by Codex.
Read `AGENTS.md` first and follow it exactly. This file is the brief; `docs/DESIGN.md` gets the
decisions as they're built.

## Why

Today the side pane shows one session at a time behind its tabs, and files split side by side
only. herdr's strength is several terminals in view at once, a tab being a layout of panes. This
brings that to Cellix's side pane, while keeping what Cellix is for: the agents stay connected to
the project's files, which are one press away in every layout. The person's rule, 10 December:
an Agents list in the sidebar of the code layouts was rejected, because the left side belongs to
the project's files and the side pane's Agents list already shows the agents; copying herdr's
whole UI isn't what Cellix is for.

## The design (read these boards before writing code)

The canvas is https://claude.ai/artifact/PLJ1YE4pkaPSHEfKwBv42N (the person's; ask them for a
picture of a board if you can't open it):

- `#artboard-LayoutCodeAgents`: **Code and agents.** The file, with the side pane split down in
  two, each split with its own tab strip; the line between them drags; the split with the
  keyboard has an accent line at its top. The layout button stands in the pane's top-right
  icons, before Maximize.
- `#artboard-LayoutAgents`: **Agents.** The pane takes the window as a 2×2 grid of splits, each
  with its own tabs and a Zoom button. The left pane holds **Workspaces** (a coloured letter,
  name, branch, a dot for uncommitted changes, the agents' state mark; + makes one) over
  **Agents** (grouped by workspace; mark, name, time since it last did something, state; by
  urgency: needs you, working, finished, idle). A row of the layout's own across the top: its
  name and "layout · <workspace> · N sessions", then **Files** (opens the Explorer) and
  **Changes** with its count (opens Source Control), the file you came from as a chip that goes
  back to it, and the layout button. In this layout the foot bar drops its workspace chips and
  + (the left pane lists them) and the left pane doesn't repeat the machine's name.
- `#artboard-LayoutChoose`: choosing and customizing, six panels:
  1. the layout button's menu: LAYOUTS (each drawn small, the current one checked), YOURS, then
     Save Current Layout… and Manage Layouts…;
  2. drag a tab to a split's edge: a drop zone says Split Right / Split Down, the middle puts it
     back among the tabs;
  3. a tab's right-click: Rename…, Split Right, Split Down, Move to Split ›, Zoom Split, Close Tab;
  4. Save Current Layout…: a name, "Start the same agents in it" (on), "Use for new workspaces"
     (off), Cancel / Save;
  5. Settings → Appearance → Layouts, under Side pane: every layout drawn small, built-in ones
     marked, Rename / Delete on your own, a radio for the one new workspaces start in;
  6. the palette: "Layout: <name>" for each, "Layout: Save Current Layout…",
     "View: Split Side Pane Right", "View: Split Side Pane Down".
- `#artboard-AgentsView` is a rejected idea (an Agents view in the code layouts). Don't build it.

Follow the canvas's look (`docs/DESIGN.md`, Look; `crates/cellix/src/measures.rs`) and the
person's standing rules in `docs/PROGRESS.md` and DESIGN.md: VS Code's behaviour where it has one,
nothing within 8 px of a line, words centred in their boxes, every surface works on the cell tier
too (all UI draws to the `Grid`), lists show only what a press acts on.

## Decisions taken (the person approved the boards; these were the drawn defaults)

- The layout button is in the side pane's top-right icons (code layouts) and at the end of the
  Agents layout's top row. Not on the foot bar.
- Agents layout: the left pane becomes Workspaces over Agents, as drawn. Code layouts keep the
  Explorer and the sidebar's views as today.
- A saved layout keeps the splits, their sizes and the file's share; with "Start the same agents
  in it" on, switching to it starts the same kinds of agents (Claude Code, Codex, a terminal…) in
  each split that has none running. It never stops a session.
- At most four splits in the side pane.
- **Switching key: Ctrl+Alt+L** goes to the next layout (Ctrl+Alt+Shift+L the previous), shown
  in the palette and in the button's tip. Ctrl+Alt is free in terminals (herdr's research);
  Ctrl+Alt+L is unused in `crates/cellix-input/src/keymap.rs` (Ctrl+Shift+L is Select All
  Matches). Without the Kitty keyboard protocol, check what arrives and say so in DESIGN.md.
- Switching a layout never closes or restarts a session: sessions move into the new layout's
  splits in order; ones that don't fit stay as tabs of the last split.
- Layouts are kept machine-wide in `~/.config/cellix/layouts.json` (built-in ones aren't written
  there). Which layout a workspace is in, its splits, sizes and which session is in which split,
  is kept with the workspace in `state.json`, as the pane's size and maximize already are, so a
  restart (and Resume after a reboot or Stop and Quit) brings it back.
- Narrow windows (the compact layout under `CROWDED_WIDTH`), the pane stacked under the file,
  Side pane: Left, and inside Claude Code's pane: splits stack or fall back to one split with
  tabs; the Agents layout falls back to one split. Say what each does in DESIGN.md.

## Where it lands in the code

- The side pane: `crates/cellix/src/dock.rs` (`Dock`, its sessions, tabs, `active`, drawing,
  presses, drags), and how `app.rs` places it (`dock_area`, `main_area`, `pane_width`,
  `pane_on_left`, maximize, `dock_under`, the compact drawer). A split is a group of sessions
  with its own active tab; the dock becomes a small tree or list of splits with sizes.
- Tabs dragged between places already exist for files (`DESIGN.md`: "a tab dropped on a file
  splits left or right"); reuse that drop-zone idea for sessions.
- The left pane for the Agents layout: the sidebar (`sidebar_area`, `SidebarView`) gains a view
  shown only in that layout; the agent rows come from what the side pane's Agents list already
  knows (`agent_rows`, urgency, marks), and the workspaces from `Workspaces` (`workspaces.rs`).
- The foot bar (`draw_status_row`, workspaces' row in `workspaces.rs`): no workspace chips in the
  Agents layout.
- Settings: `crates/cellix/src/settings.rs`, `settings_page.rs` (copy how Side pane and Interface
  size rows are built: `Control`, `Values`, filter rows, `appearance_place`), `app.rs`'s
  `Control::…` handling with `store(...)`.
- Commands: `crates/cellix-input/src/lib.rs` (`Command`), `keymap.rs`, `palette.rs`
  (`COMMANDS`, its length, `keys_of`), `app/available.rs`.
- Persistence: wherever `state.json` is written and read for the pane (search `dock_under`,
  `maximized`, "state.json").

## Order of work (one feature per commit, each with its test and its gate)

1. **Splits in the side pane**: split right/down from the tab menu and the palette, drag a tab to
   an edge, drag the line, close a split when its last tab goes, Zoom Split, keyboard focus per
   split, cell tier. Kept in `state.json`.
2. **Built-in layouts and switching**: Code and agent, Code and agents, Agents (without its new
   left pane yet); the layout button and its menu; palette entries; Ctrl+Alt+L / Shift.
3. **The Agents layout's left pane and top row**: Workspaces over Agents, Files / Changes / file
   chip, the foot bar without workspace chips.
4. **Saved layouts**: Save Current Layout…, `layouts.json`, starting agents in a layout, the
   YOURS section.
5. **Settings → Appearance → Layouts**: rename, delete, default for new workspaces; the filter
   finds it ("layout").
6. README (layout section and the feature list), CHANGELOG under a new version only if the
   person asks for a release, DESIGN.md throughout.

## How each is proven (AGENTS.md: a feature is done when a test proves it)

- `App` tests that send real presses and keys and assert on the rendered `Grid`: splits appear
  where expected, a drag moves the line, a tab dropped on an edge makes a split, Ctrl+Alt+L
  cycles, the menu lists the layouts, the Agents layout's left pane lists workspaces and agents
  by urgency, the foot bar has no workspace chips there, Settings' rows rename/delete/default.
- PTY tests in `crates/cellix/tests/pty.rs` with stand-in agents (never a real agent) for a
  layout surviving a restart and Resume.
- New `harness/features.json` entries for each, `"passes": true` only when its test exists and
  passes.
- Tour scenes in `harness/live/tour.py` for each surface (code and agents, the Agents grid, the
  menu open, a drop zone, Save dialog, Settings' Layouts, narrow, light theme), `SCENES_IN_ALL`
  raised; take them with `TOUR_ONLY=... harness/x tour`, look at every PNG, then have the
  `ui-expert` agent review them against the boards and fix what's real.

## Gate rules that have bitten recently

- Never run cargo directly: `harness/x` or `harness/guard.sh -- <cmd>`.
- Run `harness/x check`/`verify`/`test` with `CELLIX_HELD`, `CELLIX_NAME` and `CELLIX_AGENT`
  unset (`env -u CELLIX_HELD -u CELLIX_NAME -u CELLIX_AGENT harness/x verify`) when inside a
  Cellix pane, or unrelated `cli.rs` tests fail.
- `harness/x verify` stamps only a staged tree: stage, verify, commit; don't edit during a verify.
- CI's clippy is newer (Rust 1.100) than this machine's: no `for i in 0..n { v[i] }` loops and
  similar patterns local clippy lets through.
- CI's git makes new repositories on `master`: never let a test depend on the branch's name, or
  on how many columns the foot bar has left.
- Don't push or release; leave that to the person. Don't touch `.cellix/` at the repo root.

## When you stop

After each commit, add a short `docs/PROGRESS.md` entry (what was done, what's unverified, what's
next). If you run out of budget mid-step, leave the tree clean (stash or commit only what passes)
and write where you stopped at the end of this file under "Progress".

## Progress

12 December 2026. Steps 1–6 implemented. All seven ledger tests passed,
including the PTY restart and Resume case. Tour evidence is in
`target/tour-layouts` (245–252). The lead owns the integrated verification
required before commit.
