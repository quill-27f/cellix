//! What the `App` keeps for each window onto the workspace: its size and display, its pointer
//! and the gesture under way, what it opened, where its last press landed, and what goes back
//! to its client. Everything the workspace *is* stays on `App`, shared by every window
//! (docs/plans/server-client.md §3).

use super::*;

/// One window's own state. The `App` holds the view it draws and handles for in `App::view`.
pub struct View {
    // The display.
    pub(super) size: (u16, u16),
    pub(super) measure: Rc<dyn Measure>,
    pub(super) theme: Theme,
    pub(super) terminal_look: (Option<bool>, Option<(u8, u8, u8)>),
    /// What the terminal said of itself, kept for when the theme changes.
    pub(crate) desktop: bool,
    /// Cellix runs at the far end of an SSH connection, so everything it draws crosses a link.
    pub(super) over_ssh: bool,
    /// Lines a wheel notch moves. Set by the terminal loop for the tier in use.
    pub wheel_lines: isize,
    /// Below this width the sidebar becomes a drawer. A pane beside an agent sets it higher.
    pub compact_width: u16,
    /// Running as a pane inside Claude Code.
    pub in_pane: bool,

    // The pointer and what rests under it.
    /// Where the pointer is, for hover highlights.
    pub(super) hover: Option<(u16, u16)>,
    /// The same, with the fractions of a cell, for what's painted past its cells.
    pub(super) pointer: (f32, f32),
    /// Whether Ctrl is held, as the last key or mouse event said: the pointer shows the hand
    /// over a link only with Ctrl held, where a press needs it. A terminal sends nothing for
    /// Ctrl pressed alone, so the shape changes at the next event that comes, a move or a key.
    pub(super) ctrl: bool,
    /// Where the pointer rests, since when, and whether the server has been asked about it.
    pub(super) rest: Option<((u16, u16), std::time::Instant, bool)>,
    /// What the server said about the symbol there, and the cell it's about.
    pub(super) hover_info: Option<(String, (u16, u16))>,
    /// The cell a hover was asked for, so its answer lands there.
    pub(super) hover_at: Option<(u16, u16)>,
    /// The comment whose words the pointer rests on while the Comments pane is shut, which
    /// shows on a card under them.
    pub(super) glance: Option<glance::Glance>,

    // Gestures under way.
    pub(super) drag: Drag,
    /// A selection's drag held past an edge, while it is.
    pub(super) autoscroll: Option<Autoscroll>,
    /// A tab pressed, and perhaps being dragged.
    pub(super) tab_drag: Option<TabDrag>,
    /// A press in the Preview, until it's let go.
    pub(super) preview_press: Option<PreviewPress>,
    /// The PDF a press in the pages belongs to, until it is let go, so a drag that leaves
    /// the pane still moves the right pages.
    pub(super) pdf_drag: Option<PdfWhere>,
    /// A file pressed in the Explorer, which may be dragged onto an agent as context.
    pub(super) file_drag: Option<context_drop::FileDrag>,
    /// A press in the text box with the keyboard is held: a drag selects in it.
    pub(super) box_drag: bool,
    /// The last press in text, with where it was and how many it made in a row.
    pub(super) last_click: Option<(std::time::Instant, u16, u16, u8)>,
    /// The folder a click last opened or closed in the explorer, and when, so the second
    /// press of a double click doesn't close it again.
    pub(super) last_toggle: Option<(std::time::Instant, PathBuf)>,
    /// What's selected among the cards' words in the Comments pane: where it was begun, where
    /// it reaches, and the mark of the rows it was made on, which it holds for.
    pub(super) card_selection: Option<(threads::Spot, threads::Spot, u64)>,
    /// Where the pane's edge would stand if it were let go now, and the width or height
    /// that asks for, while it's dragged over such a link.
    pub(super) dock_guide: Option<(u16, u16)>,
    /// Where a dragged sidebar's edge would land, while it's dragged over an SSH link.
    pub(super) sidebar_guide: Option<u16>,

    // What this window opened and is typing into.
    pub(super) overlay: Overlay,
    /// The to-do dialog a tool of its description's toolbar opened a menu, a picker or a
    /// question over: what they write goes in its description, and it comes back when they
    /// close.
    pub(super) todo_under: Option<TodoForm>,
    pub(super) suggest: Option<Suggest>,
    /// The call being typed, as the server describes it, over the place it opened.
    pub(super) signature: Option<Signature>,
    /// Where signature help opened, while it's wanted: the file and the place after the `(`.
    pub(super) signature_at: Option<(PathBuf, usize)>,

    // The window's arrangement.
    pub(super) focus: usize,
    pub(super) show_sidebar: bool,
    /// In the compact layout, whether the sidebar is open over the code.
    pub(super) drawer: bool,
    /// What the sidebar shows, as in VS Code's activity bar.
    pub(super) sidebar_view: SidebarView,
    /// The sidebar's width, once its edge is dragged: None takes a quarter of the window,
    /// within its bounds.
    pub(super) sidebar_asked: Option<u16>,
    /// The side pane or the editor taking the window.
    pub(super) maximized: Option<Maximized>,
    /// The pane had the window when it was hidden, so it takes it again when it's shown.
    pub(super) hid_maximized: bool,

    // Motion.
    pub(super) wheel: crate::wheel::Wheel,
    /// What the wheel has moved since the last frame.
    pub(super) scrolled: Option<(Rect, i32)>,
    /// Where the caret's blink stands.
    pub(crate) blink: blink::Blink,
    /// Where the wheel turned the strip of tabs to, as (its first tab, the tab in front then),
    /// which holds while that tab stays in front.
    pub(super) strip_first: std::cell::Cell<Option<(usize, usize)>>,

    // What the client's chrome asks of the status bar.
    /// Columns of the status bar's row that the bar of workspaces has, where the two share
    /// one: at the row's start, for the workspaces, and before the bell, for the machine's
    /// name. Nothing of either where that bar has a row of its own.
    pub(crate) status_room: std::cell::Cell<(u16, u16)>,
    /// What the status bar painted, as a run of the grid's paint: the bar of workspaces
    /// raises it with its own where the two share a row.
    pub(crate) status_paint: std::cell::Cell<(usize, usize)>,
    /// Where the status bar last drew its "Zoom 125%", its words' left and right edges in
    /// columns with their fractions, for a press on it to open its menu. Where it goes is
    /// the bar's to work out as it lays its details out, beside a message or not.
    pub(super) status_zoom: std::cell::Cell<Option<(f32, f32)>>,
    /// The tab of the layer above the workspaces, while it's up over this one: the bar's
    /// item for it shows it's open.
    pub above: std::cell::Cell<Option<crate::above::Tab>>,
    /// What waits in every workspace, as the workspaces around this one share it. Without
    /// them, the inbox lists only what's here.
    pub inbox_shared: Option<Vec<Listed>>,
    /// How many workspaces the window holds, this one among them. An app can't see the
    /// others, so `Workspaces` says.
    pub workspaces: usize,
    /// Whether this workspace is the one on screen.
    pub in_front: bool,

    // What goes back to this client.
    /// Text for the terminal's clipboard, sent with OSC 52 by the terminal loop.
    pub outgoing_clipboard: Option<String>,
    /// OSC 5113 packets and cancels for the terminal, written by its loop.
    pub outgoing_terminal: Vec<String>,
    /// The terminal hands over a picture on its clipboard when asked, as Desktop does with
    /// paste events on: Paste from Clipboard asks it there, since over SSH the clipboard a
    /// tool here reads is the far machine's.
    pub terminal_clipboard: bool,
    /// When Paste from Clipboard asked the terminal for its picture, until the picture comes.
    pub(super) asking_clipboard: Option<std::time::Instant>,
    /// A file going to or coming from the terminal, kitty's OSC 5113.
    pub(super) transfer: crate::transfer::Transfer,
    /// Files copied on the person's machine and pasted here, being fetched by kitty's file
    /// transfer one at a time, to be pasted by their paths here once all have come.
    pub(super) fetching_pasted: Option<FetchingPasted>,
    /// A change to smooth scrolling for the terminal loop to pick up.
    pub(super) smooth_change: Option<bool>,
    /// A row height just chosen in Settings, as how many of the terminal's lines a row is
    /// tall, for the terminal's loop to act on.
    pub(super) row_height_change: Option<f32>,
    /// An Interface size chosen, in per cent, for the terminal loop to lay everything out at.
    pub(super) interface_size_change: Option<u16>,
    /// Why a pane should come forward, for the mod.
    pub(super) attention: Option<&'static str>,
    /// A prompt for the agent this Cellix is a pane in, for the mod to submit.
    pub(super) outgoing_prompt: Option<String>,
    /// Words for the mod to put in Claude Code's prompt box, unsent, once.
    pub(super) outgoing_fill: Option<String>,

    // Where this window's last press landed.
    /// The last press landed on the side pane, so Find looks through the list in front of it.
    pub(super) pane_pressed: bool,
    /// Whether the last press was on the Explorer's rows, so Esc lets go of its selection
    /// there rather than meaning something to the file.
    pub(super) tree_pressed: bool,
    /// Where the keyboard starts was settled, the first time this workspace was in front
    /// (`App::place_keys`).
    pub(super) keys_placed: bool,
}
