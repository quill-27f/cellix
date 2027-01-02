//! What the `App` keeps for each window onto the workspace: its size and display, its pointer
//! and the gesture under way, what it opened, where its last press landed, and what goes back
//! to its client. Everything the workspace *is* stays on `App`, shared by every window
//! (docs/plans/server-client.md §3).

use super::*;

/// The active view's choices live in App.settings for the duration of a
/// draw or input. Only these keys move when a different client takes a turn.
#[derive(Default)]
struct Appearance {
    theme: Option<String>,
    family: Option<String>,
    points: Option<u16>,
    size: Option<u16>,
    row: Option<String>,
    motion: Option<bool>,
    smooth: Option<bool>,
    blink: Option<bool>,
    notify: Option<bool>,
    page: Option<SettingsPage>,
}

impl Appearance {
    fn swap(&mut self, settings: &mut crate::settings::Settings, page: &mut Option<SettingsPage>) {
        use std::mem::swap;
        swap(&mut self.theme, &mut settings.theme);
        swap(&mut self.family, &mut settings.font_family);
        swap(&mut self.points, &mut settings.font_size);
        swap(&mut self.size, &mut settings.interface_size);
        swap(&mut self.row, &mut settings.row_height);
        swap(&mut self.motion, &mut settings.motion);
        swap(&mut self.smooth, &mut settings.smooth_scroll);
        swap(&mut self.notify, &mut settings.notify);
        swap(&mut self.blink, &mut settings.cursor_blink);
        swap(&mut self.page, page);
    }
}

/// Bindings, pending Vim commands and the Neovim mirror belong to the
/// window typing them. Park the parsed map as well as its source so that
/// switching views for every event never rebuilds it.
#[derive(Default)]
struct Keyboard {
    map: Option<String>,
    bindings: HashMap<String, Vec<String>>,
    parsed: crate::keys::Bindings,
    imported: Option<bool>,
    found: bool,
    vim: Option<Vim>,
    neovim: Option<Neovim>,
    file: Option<(PathBuf, u64, usize)>,
    mode: String,
    line: String,
}

/// One window's own state. The `App` holds the view it draws and handles for in `App::view`.
pub struct View {
    /// Why this window's last Stop was let go, for its quit's answer to say
    /// (`QuitState::refused`): of its own last request, never another's.
    pub(super) stop_refused: Option<String>,
    /// The last file opened here other than by a state window's own act: how many there have
    /// been, the document and the line pointed at, for that window to show.
    pub(super) brought: (u64, cellix_wire::state::ObjectId, Option<u32>),
    /// What a build it asked for came to, in words, counted so a state window is told once.
    pub(super) built: (u64, String),
    // The display.
    appearance: Appearance,
    keyboard: Keyboard,
    pub(super) client_keyboard: bool,
    pub(super) mac_keys: bool,
    pub(super) keyboard_changed: bool,
    pub(super) request_import: bool,
    pub(super) awaiting_import: bool,
    pub(super) open_settings: bool,
    pub(super) program_zoom: u16,
    pub(super) size: (u16, u16),
    pub(super) measure: Rc<dyn Measure>,
    pub(super) theme: Theme,
    pub(super) terminal_look: (Option<bool>, Option<(u8, u8, u8)>),
    /// What the terminal said of itself, kept for when the theme changes.
    pub(crate) desktop: bool,
    /// Cellix runs at the far end of an SSH connection, so everything it draws crosses a link.
    pub(super) over_ssh: bool,
    /// The window's terminal didn't say whether it's on this machine or across a link.
    pub(super) link_unknown: bool,
    /// Lines a wheel notch moves. Set by the terminal loop for the tier in use.
    pub wheel_lines: isize,
    /// Below this width the sidebar becomes a drawer. A pane beside an agent sets it higher.
    pub compact_width: u16,
    /// Running as a pane inside Claude Code.
    pub in_pane: bool,

    // The pointer and what rests under it.
    /// Where the pointer is, for hover highlights.
    pub(super) hover: Option<(u16, u16)>,
    /// Where the row an open menu belongs to was right-clicked: lit as under the pointer
    /// while its menu is open, as VS Code outlines the item its menu is for (#199).
    pub(super) menu_row: Option<(u16, u16)>,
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
    /// The state window the App acts for in this view, while it does (`App::stand_for`). None
    /// for a window the App draws, whose pages are the App's own.
    pub(super) behalf: Option<super::Behalf>,
    /// Review as a state window (1.49) has it open: this window's own, so opening or closing
    /// it here does neither in another, and never touches the workspace's (`App::review`),
    /// which frame windows share and a proposal waits in (codex-review, 8 on #134).
    pub(super) state_review: Option<Review>,
    pub(super) state_setup: Option<crate::setup_page::Page>,
    /// A state window's Task page.
    pub(super) state_task: Option<crate::agent_task::TaskPage>,
    pub(crate) draws_setup: bool,
    /// The size a window drawn from data last gave a program in its side pane.
    pub(crate) program_size: Option<(u16, u16)>,
    pub(crate) draws_previews: bool,
    /// The one picture explicitly opened beside the file in this window.
    pub(crate) state_image: Option<(u64, PathBuf)>,
    /// The file it shows as git's index holds it, read once for each state of the index.
    pub(super) state_index: std::cell::RefCell<Option<review_state::Staged>>,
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
    /// Whether the bar of workspaces has a row of its own under the status bar, so the foot
    /// is two rows and the status bar's row isn't the window's last.
    pub(crate) bar_row: std::cell::Cell<bool>,
    /// What the status bar painted, as a run of the grid's paint: the bar of workspaces
    /// raises it with its own where the two share a row.
    pub(crate) status_paint: std::cell::Cell<(usize, usize)>,
    /// The browser status line is also its takeover button.
    pub(super) status_browser: std::cell::Cell<Option<(u16, u16)>>,
    /// Where the status bar last drew its "Zoom 125%", its words' left and right edges in
    /// columns with their fractions, for a press on it to open its menu. Where it goes is
    /// the bar's to work out as it lays its details out, beside a message or not.
    pub(super) status_zoom: std::cell::Cell<Option<(f32, f32)>>,
    /// The workspace's question as this window last drew it, which its keys and presses
    /// answer against (`App::confirm_seen`).
    pub(super) dialog_drawn: std::cell::RefCell<Option<super::DialogDrawn>>,
    /// The kernels nobody saw end that this window's draws say at the foot now, and the first
    /// draw that did (`App::note_unsure_drawn`).
    pub(super) unsure_drawn: std::cell::RefCell<Option<UnsureDrawn>>,
    /// The stopped session whose card this window drew last, by its tab's key, until a press
    /// on the card takes it: a press answers the card that was drawn when it was made, once
    /// (#137, codex-106 on a485b0d0).
    pub(super) card_drawn: std::cell::RefCell<Option<String>>,
    /// The To-dos list's rows as this window showed them, each with since when its row has
    /// shown its to-do: a press acts only on the to-do the row showed, and one that removes,
    /// ticks or gives it only once the row has shown it `DIALOG_ARM` (`App::click_todos`).
    pub(super) todo_rows:
        std::cell::RefCell<crate::rows_shown::RowsShown<crate::todos::Shown, crate::todos::Button>>,
    /// Its draws, by number, and which it has shown: what a press reads a row by
    /// (`crate::rows_shown`).
    pub(crate) draws: std::cell::RefCell<crate::rows_shown::Draws>,
    pub(super) review_read: std::cell::RefCell<super::review_read::Read>,
    /// The hunks Review's rows showed it, each with its buttons, and since when.
    pub(super) hunk_rows: std::cell::RefCell<
        crate::rows_shown::RowsShown<crate::review::HunkSeen, crate::review::HunkButton>,
    >,
    /// The proposed change this window showed in Review, by its number, as its one row (#267).
    pub(super) change_drawn: std::cell::RefCell<crate::rows_shown::RowsShown<super::Version>>,
    /// Which set of comments (`App::threads_set`) each draw was of.
    pub(super) comments_drawn: std::cell::RefCell<crate::rows_shown::RowsShown<u64>>,
    /// The buttons on that change's title, as this window showed them, by the change.
    pub(super) title_rows:
        std::cell::RefCell<crate::rows_shown::RowsShown<super::Version, crate::review::HunkButton>>,
    /// Review as the draw going on drew it, until all that stands over it is drawn too.
    pub(super) review_drawn: std::cell::RefCell<Option<super::ReviewDrawn>>,
    /// Comments as the draw going on drew it, with the answers still to be read whose last
    /// words it has in view, by the row they end on.
    pub(super) answers_drawn: std::cell::RefCell<Option<(super::ReviewDrawn, super::AnswerRows)>>,
    /// Those answers as this window showed them (#287).
    pub(super) answers_shown: std::cell::RefCell<crate::rows_shown::RowsShown<(u32, u64)>>,
    /// What was typed of why to reject an agent's change, when its text changed under the
    /// question, with that change's asking: every way to reject it asks again with the words.
    pub(super) reject_draft: Option<(u64, String)>,
    /// The headings of Review's hunks that had something over them in the last draw, and
    /// hadn't been seen whole as they are.
    pub(super) hunks_covered: std::cell::RefCell<Vec<u16>>,
    /// The last draw had a card or a tip over part of the change, which no answer closes.
    pub(super) change_covered: std::cell::Cell<bool>,
    /// The last draw presented while input waited, of a window this process draws
    /// (`client::Space::hold`).
    pub(crate) presented: Option<u64>,
    /// The next draw is to make a frame, though it be the same as the last
    /// (`App::refuse_answer`): cleared once one has.
    pub(super) wants_frame: std::cell::Cell<bool>,
    /// Where its bar says a proposed change waits out of view, which a press brings back.
    pub(super) change_line_at: std::cell::Cell<Option<(u16, u16)>>,
    /// Desktop's page's rows as this window showed them: what a press on one acts on.
    pub(crate) page_rows: std::cell::RefCell<crate::rows_shown::RowsShown<crate::above::Line>>,
    /// The consent card, and ACP agents' cards, as this window showed them: which question
    /// each asked, which their buttons answer, or nothing.
    pub(super) consent_shown: std::cell::RefCell<super::team::CardShown>,
    pub(super) ask_shown: std::cell::RefCell<super::team::CardShown<crate::acp::Answer>>,
    /// Its keys may answer the workspace's question: false for a window from before 1.27,
    /// which acknowledges frames as it takes them (`Caps::acks_shown`), so its buttons do.
    pub(crate) keys_answer_dialogs: bool,
    /// Its window says, before each input, how long the dialog had stood on its screen as it
    /// read it (`ClientMsg::Seen`, 1.27): an answer that loses work goes by that, not by when
    /// the server took the input.
    pub(crate) stamps_input: bool,
    /// What the window said of the input being handled now.
    pub(crate) seen: Option<(u64, u32)>,
    /// The dialog placement the last draw drew, if it drew one: what a window in this
    /// process times once it has presented that draw.
    pub(crate) drew_dialog: std::cell::Cell<Option<u64>>,
    /// Since when that has stood on the screen of a window in this process, by its clock, as
    /// a server's windows time theirs (Codex's review of bde23a36, 4).
    pub(crate) window_shown: crate::shown::Shown<u64>,
    /// Desktop's bridge has no terminal window to draw its All Projects or
    /// Notifications page. Keep that page with just this client.
    pub(crate) direct_desktop: bool,
    pub(crate) native_browser: bool,
    pub(crate) browser_actions: bool,
    pub(crate) browser_computer: bool,
    /// The Desktop understands the emulation and capture inputs (wire 1.22).
    pub(crate) browser_checks: bool,
    /// The Desktop answers the page audits (wire 1.36).
    pub(crate) browser_audits: bool,
    pub(super) browser_calls: browser_actions::Calls,
    pub(crate) browser_taken: bool,
    pub(super) page_request: Option<(String, Option<String>)>,
    /// The remote ports this window forwards to its own computer, with where each listens
    /// there (`ClientMsg::Forwards`).
    pub(crate) forwards: Vec<(u16, u16)>,
    pub(crate) state_ports: bool,
    pub(crate) state_problems: bool,
    pub(crate) state_agents: bool,
    /// A remote port the person stopped forwarding, for the window to cancel.
    pub(super) stop_forward: Option<u16>,
    /// Its window opens files on its own computer, and takes a file's bytes to do it
    /// (`ServerMsg::Files`, 1.24), and whether the workspace is on another machine than it.
    pub(crate) files_to_client: bool,
    pub(crate) files_remote: bool,
    /// A file the person asked to reveal, open with its app, or download, for the window.
    pub(crate) file_offer: Option<(cellix_wire::files::Open, std::path::PathBuf)>,
    pub(crate) page: Option<crate::above::Layer>,
    /// The tab of the layer above the workspaces, while it's up over this one: the bar's
    /// item for it shows it's open.
    pub above: std::cell::Cell<Option<crate::above::Tab>>,
    /// What waits in every workspace, as the workspaces around this one share it. Without
    /// them, the inbox lists only what's here.
    pub inbox_shared: Option<Vec<Listed>>,
    /// The other windows attached to the workspace, as its server says (#108).
    pub others: Vec<cellix_wire::Elsewhere>,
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
    /// Pastes of a state window whose files have come, or won't: their numbers, the paths
    /// here, and what to say.
    pub(super) stored_pastes: Vec<(u64, Vec<String>, Option<String>)>,
    /// A change to smooth scrolling for the terminal loop to pick up.
    pub(super) smooth_change: Option<bool>,
    pub(super) motion_change: Option<bool>,
    pub(super) client_notify: bool,
    pub(super) notify_change: Option<bool>,
    /// A row height just chosen in Settings, as how many of the terminal's lines a row is
    /// tall, for the terminal's loop to act on.
    pub(super) row_height_change: Option<f32>,
    /// An Interface size chosen, in per cent, for the terminal loop to lay everything out at.
    pub(super) font_change: Option<cellix_render::CodeFont>,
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

    // Kept for this window while another is in `App::view`.
    /// Whether the side pane is shown in this window: its tabs are the workspace's, but one
    /// window may hide it while another shows it.
    pub(super) dock_open: bool,
    /// The agent can have the keyboard here while another window edits the file.
    pub(super) dock_focused: bool,
    /// The theme this window's client chose for itself (Desktop's dark, light or auto), in
    /// place of the workspace's setting.
    pub(super) chosen_theme: Option<String>,
    /// Drawn for a client that keeps its own clock: the caret shown and spinners at their
    /// first step, which the client turns and blinks itself (`Grid::blink_to`, `turn_to`), so
    /// an idle workspace sends nothing.
    pub(super) steady: bool,
    /// To tell the client it's let go: taken by the next relay.
    detach: bool,
    /// This window has let go, and stays let go until it's removed: it never counts as
    /// staying again, and what it sends is no longer taken (Codex's recheck of #107, 6).
    leaving: bool,
    /// Its window's greeting isn't known to have reached it yet (`server::Arriving`): it's no
    /// window on the workspace for anyone, and never stands in for one that went (#411).
    pub(crate) arriving: bool,
}

impl View {
    /// A window as it starts, `size` cells and in `theme`.
    pub(super) fn new(size: (u16, u16), theme: Theme) -> View {
        View {
            stop_refused: None,
            built: (0, String::new()),
            brought: (0, 0, None),
            size,
            measure: Rc::new(CellMeasure),
            theme,
            terminal_look: (None, None),
            desktop: false,
            appearance: Default::default(),
            keyboard: Default::default(),
            client_keyboard: false,
            mac_keys: false,
            keyboard_changed: false,
            request_import: false,
            awaiting_import: false,
            open_settings: false,
            program_zoom: crate::zoom::NORMAL,
            over_ssh: !cfg!(test) && crate::pane::over_ssh(),
            link_unknown: false,
            wheel_lines: WHEEL_LINES,
            compact_width: COMPACT_WIDTH,
            in_pane: false,
            hover: None,
            menu_row: None,
            pointer: (0.0, 0.0),
            ctrl: false,
            rest: None,
            hover_info: None,
            hover_at: None,
            glance: None,
            drag: Drag::None,
            autoscroll: None,
            tab_drag: None,
            behalf: None,
            state_review: None,
            state_setup: None,
            state_task: None,
            draws_setup: false,
            program_size: None,
            draws_previews: false,
            state_image: None,
            state_index: std::cell::RefCell::default(),
            preview_press: None,
            pdf_drag: None,
            file_drag: None,
            box_drag: false,
            last_click: None,
            last_toggle: None,
            card_selection: None,
            dock_guide: None,
            sidebar_guide: None,
            overlay: Overlay::None,
            todo_under: None,
            suggest: None,
            signature: None,
            signature_at: None,
            focus: 0,
            show_sidebar: true,
            drawer: false,
            sidebar_view: SidebarView::Explorer,
            sidebar_asked: None,
            maximized: None,
            hid_maximized: false,
            wheel: crate::wheel::Wheel::default(),
            scrolled: None,
            blink: blink::Blink::default(),
            strip_first: std::cell::Cell::new(None),
            status_room: std::cell::Cell::new((0, 0)),
            bar_row: std::cell::Cell::new(false),
            status_paint: std::cell::Cell::new((0, 0)),
            status_browser: std::cell::Cell::new(None),
            status_zoom: std::cell::Cell::new(None),
            dialog_drawn: std::cell::RefCell::new(None),
            unsure_drawn: std::cell::RefCell::new(None),
            card_drawn: std::cell::RefCell::new(None),
            todo_rows: std::cell::RefCell::default(),
            draws: std::cell::RefCell::default(),
            hunk_rows: std::cell::RefCell::default(),
            review_read: Default::default(),
            change_drawn: std::cell::RefCell::default(),
            comments_drawn: std::cell::RefCell::default(),
            title_rows: std::cell::RefCell::default(),
            presented: None,
            review_drawn: std::cell::RefCell::default(),
            answers_drawn: std::cell::RefCell::default(),
            answers_shown: std::cell::RefCell::default(),
            reject_draft: None,
            hunks_covered: std::cell::RefCell::default(),
            change_covered: std::cell::Cell::new(false),
            wants_frame: std::cell::Cell::new(false),
            change_line_at: std::cell::Cell::new(None),
            page_rows: std::cell::RefCell::default(),
            consent_shown: std::cell::RefCell::default(),
            ask_shown: std::cell::RefCell::default(),
            keys_answer_dialogs: true,
            stamps_input: false,
            seen: None,
            drew_dialog: std::cell::Cell::new(None),
            window_shown: crate::shown::Shown::default(),
            direct_desktop: false,
            native_browser: false,
            browser_actions: false,
            browser_computer: false,
            browser_checks: false,
            browser_audits: false,
            browser_calls: Default::default(),
            browser_taken: false,
            page_request: None,
            forwards: Vec::new(),
            state_ports: false,
            state_problems: false,
            state_agents: false,
            stop_forward: None,
            files_to_client: false,
            files_remote: false,
            file_offer: None,
            page: None,
            above: std::cell::Cell::new(None),
            inbox_shared: None,
            others: Vec::new(),
            workspaces: 1,
            in_front: true,
            outgoing_clipboard: None,
            outgoing_terminal: Vec::new(),
            terminal_clipboard: false,
            asking_clipboard: None,
            transfer: crate::transfer::Transfer::default(),
            fetching_pasted: None,
            stored_pastes: Vec::new(),
            smooth_change: None,
            motion_change: None,
            client_notify: false,
            notify_change: None,
            row_height_change: None,
            font_change: None,
            interface_size_change: None,
            attention: None,
            outgoing_prompt: None,
            outgoing_fill: None,
            pane_pressed: false,
            tree_pressed: false,
            keys_placed: false,
            dock_open: false,
            dock_focused: false,
            chosen_theme: None,
            steady: false,
            detach: false,
            leaving: false,
            arriving: false,
        }
    }
}

/// Which view a client has: 0 is the one `App::new` makes, which every test has.
pub type ViewId = u32;

/// The views not in `App::view`, and which of them acted last.
pub(super) struct Views {
    /// The view in `App::view`.
    pub(super) current: ViewId,
    /// The others, each brought into `App::view` by `with_view` while it's handled or drawn.
    pub(super) parked: Vec<(ViewId, View)>,
    next: ViewId,
    /// The view that sent the last key or press: it sizes the side pane's programs, as tmux's
    /// `window-size latest` does, since a terminal has one size.
    pub(super) sizing: ViewId,
    /// The view `with_view` was last asked for, while it runs: None in it for one that has
    /// gone, whose work then runs under another's view.
    asked: Option<Option<ViewId>>,
    /// A state window that acted on a program since a frame window last acted (1.30): it
    /// sizes the programs it shows, each to the area it gives it, and no frame view fits the
    /// side pane's programs to its own layout meanwhile.
    pub(super) programs_by: Option<ViewId>,
    /// What programs copied after that state window's key or press, for it to be sent.
    pub(super) program_copies: Vec<(ViewId, cellix_wire::state::ObjectId, String)>,
}

impl Views {
    /// The views not in front, each as it was left.
    pub(super) fn parked_settings(&mut self) -> impl Iterator<Item = &mut SettingsPage> {
        self.parked_views_mut()
            .filter_map(|view| view.appearance.page.as_mut())
    }

    pub(super) fn parked_views_mut(&mut self) -> impl Iterator<Item = &mut View> {
        self.parked.iter_mut().map(|(_, view)| view)
    }

    pub(super) fn parked_views(&self) -> impl Iterator<Item = &View> {
        self.parked.iter().map(|(_, view)| view)
    }
}

impl Default for Views {
    fn default() -> Self {
        Self {
            current: 0,
            parked: Vec::new(),
            next: 1,
            sizing: 0,
            asked: None,
            programs_by: None,
            program_copies: Vec::new(),
        }
    }
}

/// What goes back to one client since it was last asked: a copy for its clipboard, kitty's
/// transfer packets and clipboard reads for its terminal, the pointer's shape, and a display
/// setting chosen in Settings for it to act on.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Outgoing {
    /// This window quit while another was using the same workspace.
    pub detach: bool,
    pub page_request: Option<(String, Option<String>)>,
    /// A remote port to stop forwarding (`ServerMsg::StopForward`).
    pub stop_forward: Option<u16>,
    /// A file to reveal, open or download on the window's computer (`ServerMsg::Files`).
    pub file_offer: Option<(cellix_wire::files::Open, std::path::PathBuf)>,
    pub browser_action: Option<cellix_wire::browser::Task>,
    /// Text for the person's clipboard (`ServerMsg::Clipboard`).
    pub clipboard: Option<String>,
    /// Kitty's OSC 5113 packets and OSC 5522 clipboard reads, for a terminal client
    /// (`ServerMsg::Transfer`).
    pub terminal: Vec<String>,
    /// A state window's pastes whose files have come, or won't.
    pub stored: Vec<(u64, Vec<String>, Option<String>)>,
    /// Read transfer replies only while this view has a transfer in progress.
    pub transfer: bool,
    /// The pointer's shape over what's under it now.
    pub pointer: cellix_wire::Pointer,
    /// Smooth scrolling, Row height or Interface size chosen in Settings, for the client to
    /// lay itself out by (`ServerMsg::Display`). Default when nothing changed.
    pub display: cellix_wire::DisplayChange,
    /// Why the window should come forward, for Claude Code's pane mod.
    pub attention: Option<&'static str>,
}

impl View {
    /// Those of `unsure_drawn` once the window has shown that draw, and whether in full.
    pub(super) fn unsure_shown(&self) -> Vec<(u64, bool)> {
        let drawn = self.unsure_drawn.borrow();
        let shown = drawn
            .as_ref()
            .filter(|(number, _)| self.draws.borrow().seen(*number));
        shown.map_or_else(Vec::new, |(_, ids)| ids.clone())
    }
}

/// A draw's number, and the kernels nobody saw end that its foot said, each with whether in full.
type UnsureDrawn = (u64, Vec<(u64, bool)>);

/// What came of a server's window trying to let its workspace go on Quit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LetGo {
    /// Let go: the server keeps the workspace.
    Done,
    /// Not a server's window, or what runs is asked about first.
    NotServed,
    /// What it leaves couldn't be put on disk: it stays.
    Unkept,
}

impl App {
    /// A native Desktop window attached to this very workspace can
    /// take the page, including over its existing SSH connection.
    pub(super) fn desktop_for_browser(&self) -> Option<ViewId> {
        if self.view.native_browser {
            return Some(self.views.current);
        }
        self.views
            .parked
            .iter()
            .find(|(_, v)| v.native_browser)
            .map(|(id, _)| *id)
    }

    /// A window attached at `size`: a view of its own, arranged as the workspace is now and
    /// drawn steady for a client that keeps its own clock.
    #[cfg(test)]
    pub(crate) fn add_view_sized(&mut self, size: (u16, u16)) -> ViewId {
        self.new_view(size, None)
    }

    fn new_view(&mut self, size: (u16, u16), keyboard: Option<&cellix_wire::Keyboard>) -> ViewId {
        let id = self.views.next;
        self.views.next += 1;
        let mut view = View::new(size, self.view.theme);
        view.measure = self.view.measure.clone();
        let mut settings = self.settings.clone();
        view.appearance.swap(&mut settings, &mut None);
        // Start at most one editing engine, using the attaching keyboard
        // even if the last view used Neovim.
        let mut found = self.vscode_found;
        if let Some(keys) = keyboard {
            settings.keybindings.clone_from(&keys.keybindings);
            settings.keymap.clone_from(&keys.keymap);
            settings.vscode_imported = keys.vscode_imported;
            found = keys.vscode_found;
            view.client_keyboard = true;
            view.mac_keys = keys.mac;
        }
        let (vim, neovim) = keymap_engines(settings.keymap.as_deref());
        view.keyboard = Keyboard {
            map: settings.keymap,
            parsed: crate::keys::Bindings::new(&settings.keybindings),
            bindings: settings.keybindings,
            found,
            imported: settings.vscode_imported,
            vim,
            neovim,
            ..Default::default()
        };
        view.focus = self.view.focus;
        view.show_sidebar = self.view.show_sidebar;
        view.sidebar_view = self.view.sidebar_view;
        view.sidebar_asked = self.view.sidebar_asked;
        view.maximized = self.view.maximized;
        view.hid_maximized = self.view.hid_maximized;
        view.dock_open = self.dock.open;
        view.workspaces = self.view.workspaces;
        view.in_front = self.view.in_front;
        view.steady = true;
        self.views.parked.push((id, view));
        id
    }

    /// Whether this window is letting go of the workspace, to be told so at the next relay.
    pub(crate) fn letting_go(&self) -> bool {
        self.view.leaving
    }

    /// Lets this window go, the workspace staying for the others.
    pub(crate) fn let_go(&mut self) {
        self.view.detach = true;
        self.view.leaving = true;
        if self.quit_by == Some(self.views.current) {
            self.retire_quit();
        }
        // A quit it asked for ends with it (claude-desk's second look at batch 14's fix 3).
        if self.stop_by == Some(self.views.current) {
            self.stop_by = None;
        }
    }

    /// The other windows on this workspace's server that aren't letting go.
    pub(crate) fn other_views_staying(&self) -> usize {
        self.other_views_staying_ids().count()
    }

    /// Which they are.
    pub(super) fn other_views_staying_ids(&self) -> impl Iterator<Item = ViewId> + '_ {
        (self.views.parked.iter())
            .filter(|(_, view)| !view.leaving && !view.arriving)
            .map(|(id, _)| *id)
    }

    pub(super) fn detach_if_shared(&mut self) -> bool {
        // A window already letting go doesn't count, until it's gone (Codex on #107, 3, and
        // its recheck, 6).
        if self.view.steady && self.other_views_staying() > 0 {
            self.let_go();
            return true;
        }
        false
    }

    /// The last window on a workspace's server lets it go rather than ending it, when
    /// nothing runs or Keep Running was chosen: the server keeps the unsaved edits, writes
    /// them with their undo, and lets the folder go once nothing needs it (#107). Only what
    /// runs is asked about, and only Stop and Quit ends it.
    pub(super) fn detach_served(&mut self) -> LetGo {
        if !self.view.steady {
            return LetGo::NotServed;
        }
        self.save_results();
        let runs = self.stop_asks() || self.cells_run() || self.results_refused();
        if !self.keep_running && (self.stop_confirmed || runs) {
            return LetGo::NotServed;
        }
        // The edits are let go of only once they're on disk: otherwise the window asks about
        // unsaved files, as it would with no server to keep them (Codex on #107, 1), and
        // with none it stays, stopping nothing (its fourth look, 2).
        // What Don't Save threw away goes from there last, once all else is.
        if self.secure_said().is_err() || self.throw_discarded_said(&|| true).is_err() {
            return LetGo::Unkept;
        }
        self.keep_running = false;
        self.stop_confirmed = false;
        self.closing_workspace = false;
        self.let_go();
        LetGo::Done
    }

    /// A window went: its view goes with it. The last view stays, since an `App` always
    /// draws for one.
    pub fn remove_view(&mut self, view: ViewId) {
        self.retire_leaving(view);
        if let Some(at) = self.views.parked.iter().position(|(id, _)| *id == view) {
            self.views.parked.remove(at);
        } else if view == self.views.current
            && let Some(at) = self.views.parked.iter().position(|(_, v)| !v.arriving)
        {
            let (next, parked) = self.views.parked.remove(at);
            self.leave_view();
            self.view = parked;
            self.views.current = next;
            self.enter_view();
        }
        if self.views.sizing == view {
            self.views.sizing = self.views.current;
        }
        if self.quit_by == Some(view) {
            self.retire_quit();
        }
        // A quit it asked for and left pending ends with it (claude-desk's second look at
        // batch 14's fix 3, 4).
        if self.stop_by == Some(view) {
            self.stop_by = None;
        }
        if self.views.programs_by == Some(view) {
            self.views.programs_by = None;
        }
        self.views.program_copies.retain(|(by, ..)| *by != view);
    }

    /// Whether a menu is open in any window.
    pub(super) fn menu_open(&self) -> bool {
        let mut views = self.views.parked_views().chain([&self.view]);
        views.any(|view| matches!(view.overlay, Overlay::Menu(_)))
    }

    /// Closes the menu open in any window, as what it was opened on is no longer there.
    pub(super) fn close_menus(&mut self) {
        let parked = self.views.parked.iter_mut().map(|(_, view)| view);
        for view in parked.chain([&mut self.view]) {
            if matches!(view.overlay, Overlay::Menu(_)) {
                view.overlay = Overlay::None;
            }
        }
    }

    /// Lets go a prompt written for the agent and not yet taken, in any window.
    pub(super) fn drop_outgoing(&mut self) -> bool {
        let parked = self.views.parked.iter_mut().map(|(_, view)| view);
        let mut any = false;
        // Every window's, not only up to the first that has one.
        for view in parked.chain([&mut self.view]) {
            any |= view.outgoing_prompt.take().is_some();
        }
        any
    }

    /// The windows' views, of which `is` says yes.
    pub(super) fn views_where(&self, is: impl Fn(&View) -> bool) -> Vec<ViewId> {
        (self.views.parked.iter().map(|(id, view)| (*id, view)))
            .chain([(self.views.current, &self.view)])
            .filter(|(_, view)| is(view))
            .map(|(id, _)| id)
            .collect()
    }

    /// Runs `f` with `view` in `App::view`: what it handles, draws or takes is that view's.
    /// An unknown view runs `f` under the one in `App::view`.
    pub fn with_view<R>(&mut self, view: ViewId, f: impl FnOnce(&mut App) -> R) -> R {
        let known =
            view == self.views.current || self.views.parked.iter().any(|(id, _)| *id == view);
        let before = self.views.asked.replace(known.then_some(view));
        let out = self.run_in_view(view, f);
        self.views.asked = before;
        out
    }

    /// Whether what runs now was asked in the window in `App::view`: a server's window is
    /// named by `with_view`, and one this process draws is the only one.
    pub(super) fn asked_here(&self) -> bool {
        match self.views.asked {
            Some(view) => view == Some(self.views.current),
            None => !self.client_windows,
        }
    }

    fn run_in_view<R>(&mut self, view: ViewId, f: impl FnOnce(&mut App) -> R) -> R {
        let current = self.views.current;
        if view == current {
            return f(self);
        }
        let Some(at) = self.views.parked.iter().position(|(id, _)| *id == view) else {
            return f(self);
        };
        self.swap_view(at, view);
        let out = f(self);
        // `f` may have added or removed views, so the one put back is found by its id again.
        if self.views.current == view
            && let Some(at) = self.views.parked.iter().position(|(id, _)| *id == current)
        {
            self.swap_view(at, current);
        }
        out
    }

    /// Puts the parked view at `at` in `App::view` and parks the one there in its place.
    fn swap_view(&mut self, at: usize, id: ViewId) {
        self.leave_view();
        let current = self.views.current;
        let (slot, parked) = &mut self.views.parked[at];
        std::mem::swap(&mut self.view, parked);
        *slot = current;
        self.views.current = id;
        self.enter_view();
    }

    fn swap_keyboard(&mut self) {
        use std::mem::swap;
        let parked = &mut self.view.keyboard;
        swap(&mut parked.map, &mut self.settings.keymap);
        swap(&mut parked.bindings, &mut self.settings.keybindings);
        swap(&mut parked.parsed, &mut self.workflow.keys);
        swap(&mut parked.imported, &mut self.settings.vscode_imported);
        swap(&mut parked.found, &mut self.vscode_found);
        swap(&mut parked.vim, &mut self.vim);
        swap(&mut parked.neovim, &mut self.neovim);
        swap(&mut parked.file, &mut self.neovim_file);
        swap(&mut parked.mode, &mut self.neovim_mode);
        swap(&mut parked.line, &mut self.neovim_line);
    }

    /// What the shared state holds of the view leaving `App::view`.
    fn leave_view(&mut self) {
        self.view
            .appearance
            .swap(&mut self.settings, &mut self.settings_page);
        self.swap_keyboard();
        self.view.dock_open = self.dock.open;
        self.view.dock_focused = self.dock.focused;
    }

    /// The shared state put as the view coming into `App::view` sees it: the pane shown or
    /// hidden, laid out at its width, measured by its fonts, in its theme.
    fn enter_view(&mut self) {
        self.view
            .appearance
            .swap(&mut self.settings, &mut self.settings_page);
        self.swap_keyboard();
        // Another window may have closed the split this one had the keys in.
        self.view.focus = self.view.focus.min(self.panes.len().saturating_sub(1));
        self.update_settings_client();
        self.dock.open = self.view.dock_open;
        self.dock.focused = self.view.dock_focused;
        self.agents.docked = self.docked();
        let measure = self.view.measure.clone();
        let same = (self.dock.measure.as_ref()).is_some_and(|m| Rc::ptr_eq(m, &measure));
        if !same {
            self.set_measure(measure);
        }
        self.measure_header();
        self.apply_theme();
    }

    /// Draws `view` into `grid`, made afresh at the view's size. The view that typed last
    /// sizes the side pane's programs first; the others draw them as they are.
    pub fn draw_view(&mut self, view: ViewId, grid: &mut Grid) {
        self.with_view(view, |app| {
            if app.sizing_now() {
                app.fit_dock();
            }
            let (width, height) = app.view.size;
            *grid = Grid::new(width, height, app.background());
            // A draw that isn't `App::draw` is numbered as it is, so the rows it draws are
            // shown when its own frame is (`crate::rows_shown`; claude-desk's catch).
            if app.view.page.is_some() && app.nothing_over() {
                let record = crate::rows_shown::Recording::begin(&app.view.draws);
                app.draw_foot(grid);
                let laid = app.draw_desktop_page(Some(grid));
                app.view.page_rows.borrow_mut().note(&record, laid.lines());
                #[cfg(test)]
                app.show_itself();
            } else if app.view.above.get().is_some() {
                app.draw_hidden();
                app.draw_foot(grid);
            } else {
                app.draw(grid);
            }
        });
    }

    /// Whether the side pane's programs take their size from the view in `App::view` now:
    /// only the view that sent the last key or press sizes them, so two windows of different
    /// sizes never fight over a terminal's size each frame.
    pub(super) fn sizing_now(&self) -> bool {
        self.views.sizing == self.views.current
    }

    fn visible_sessions(&mut self) -> [Option<usize>; 4] {
        let mut visible = [self.shown_session(), None, None, None];
        if visible[0].is_some() && self.peek.is_none() {
            for (slot, (g, _)) in visible.iter_mut().zip(self.group_rects()) {
                *slot = self.visible_tab(g);
            }
        }
        visible
    }

    /// The view that sizes the programs need not be the only one showing
    /// them. A session's reader should wake the workspace for any viewer.
    pub(super) fn poll_dock(&mut self) -> crate::dock::Polled {
        let shown = self.visible_sessions();
        if self.views.parked.is_empty() || self.dock.sessions.is_empty() {
            return self.dock.poll(&self.view.theme, &shown);
        }
        let mut visible = shown.to_vec();
        let others: Vec<_> = self
            .views
            .parked
            .iter()
            .filter(|(_, view)| view.in_front)
            .map(|(id, _)| *id)
            .collect();
        for id in others {
            visible.extend(self.with_view(id, Self::visible_sessions));
        }
        self.dock.poll(&self.view.theme, &visible)
    }

    /// The view that sent the last key or press, which sizes the side pane's programs.
    pub fn sizing_view(&self) -> ViewId {
        self.views.sizing
    }

    /// The person is at `view`, a window drawn from data: what opens by itself, as an agent's
    /// file, opens there.
    pub(crate) fn used_last(&mut self, view: ViewId) {
        self.views.sizing = view;
    }

    /// What programs copied for state window `view`, taken: (program, text).
    pub(crate) fn take_program_copies(
        &mut self,
        view: ViewId,
    ) -> Vec<(cellix_wire::state::ObjectId, String)> {
        let (mine, rest) = std::mem::take(&mut self.views.program_copies)
            .into_iter()
            .partition(|(by, ..)| *by == view);
        self.views.program_copies = rest;
        mine.into_iter().map(|(_, id, text)| (id, text)).collect()
    }

    /// Bytes of what programs copied for state window `view`, not taken yet.
    pub(crate) fn program_copies_waiting(&self, view: ViewId) -> usize {
        (self.views.program_copies.iter())
            .filter(|(by, ..)| *by == view)
            .map(|(.., text)| text.len())
            .sum()
    }

    /// What goes back to `view`'s client, taken.
    pub fn take_outgoing(&mut self, view: ViewId) -> Outgoing {
        self.with_view(view, |app| Outgoing {
            detach: std::mem::take(&mut app.view.detach),
            clipboard: app.view.outgoing_clipboard.take(),
            page_request: app.view.page_request.take(),
            stop_forward: app.view.stop_forward.take(),
            file_offer: app.view.file_offer.take(),
            browser_action: app.view.browser_calls.outgoing.take(),
            terminal: std::mem::take(&mut app.view.outgoing_terminal),
            stored: std::mem::take(&mut app.view.stored_pastes),
            transfer: app.transfer_waiting(),
            pointer: cellix_wire::Pointer::from_css(app.pointer()),
            display: cellix_wire::DisplayChange {
                keyboard: std::mem::take(&mut app.view.keyboard_changed)
                    .then(|| app.current_keyboard()),
                import_vscode: std::mem::take(&mut app.view.request_import).then_some(true),
                smooth: app.take_smooth_change(),
                motion: app.view.motion_change.take(),
                notify: app.view.notify_change.take(),
                rows_tall: app.take_row_height_change(),
                interface_size: app.take_interface_size_change(),
                font: app.take_font_change(),
                open_settings: std::mem::take(&mut app.view.open_settings).then_some(true),
            },
            attention: app.take_attention(),
        })
    }

    /// A window attached: it gets a view of its own at its own size, arranged as the
    /// workspace is now.
    pub fn add_view(&mut self, display: &cellix_wire::Display) -> ViewId {
        let id = self.new_view((display.cols, display.rows), display.keyboard.as_ref());
        // A terminal opens on the machine that runs its workspace. Read its
        // preferences at attach, even if the last active view was Desktop.
        if display.tier != cellix_wire::Tier::Desktop {
            let mut local =
                Settings::load_with(self.settings_file.as_deref(), self.workspace.root());
            self.with_view(id, |app| {
                let mut appearance = Appearance::default();
                appearance.swap(&mut local, &mut None);
                appearance.swap(&mut app.settings, &mut None);
                app.settings.notify = display.notify.or(app.settings.notify);
                app.view.client_notify = display.notify.is_some();
                app.settings.motion = display.motion.or(app.settings.motion);
                app.settings.smooth_scroll = display.smooth.or(app.settings.smooth_scroll);
            });
        }
        self.set_display(id, display);
        id
    }

    fn current_keyboard(&self) -> cellix_wire::Keyboard {
        cellix_wire::Keyboard {
            mac: self.view.mac_keys,
            keybindings: self.settings.keybindings.clone(),
            keymap: self.settings.keymap.clone(),
            vscode_found: self.vscode_found,
            vscode_imported: self.settings.vscode_imported,
        }
    }

    pub(crate) fn use_keyboard(&mut self, keys: cellix_wire::Keyboard) {
        self.view.client_keyboard = true;
        self.view.mac_keys = keys.mac;
        self.vscode_found = keys.vscode_found;
        self.settings.vscode_imported = keys.vscode_imported;
        if self.settings.keymap != keys.keymap {
            self.settings.keymap = keys.keymap;
            (self.vim, self.neovim) = keymap_engines(self.settings.keymap.as_deref());
            self.neovim_file = None;
            self.neovim_mode = Default::default();
            self.neovim_line.clear();
        }
        self.settings.keybindings = keys.keybindings;
        self.workflow.keys = crate::keys::Bindings::new(&self.settings.keybindings);
        if self.settings_page.is_some() {
            self.refresh_shortcuts();
        }
    }

    /// The client's display changed: its size, cell, look, link or wheel.
    pub fn set_display(&mut self, view: ViewId, display: &cellix_wire::Display) {
        self.with_view(view, |app| app.take_display(display));
    }

    /// Takes a client's display into the view in `App::view`. `cell` is the grid's cell in
    /// device pixels as the client laid it out (after Interface size and Row height), and the
    /// type's line is that row over `rows_tall`, as the terminal loop's measure has it.
    fn take_display(&mut self, display: &cellix_wire::Display) {
        let measure = measure_for(display);
        // A measure like another view's is that view's, so what the shared caches measured
        // with it holds while the two take turns.
        let alike = |m: &&Rc<dyn Measure>| {
            m.in_cells() == measure.in_cells()
                && m.cell_pixels() == measure.cell_pixels()
                && m.row_air() == measure.row_air()
                && m.code_family() == measure.code_family()
        };
        let measure = std::iter::once(&self.view.measure)
            .chain(self.views.parked.iter().map(|(_, v)| &v.measure))
            .find(alike)
            .cloned()
            .unwrap_or(measure);
        if !Rc::ptr_eq(&measure, &self.view.measure) {
            self.set_measure(measure);
        }
        self.view.over_ssh = display.link == cellix_wire::Link::Remote;
        self.view.link_unknown = display.link == cellix_wire::Link::Unknown;
        self.view.wheel_lines = isize::from(display.wheel_lines.max(1));
        self.view.desktop = display.tier == cellix_wire::Tier::Desktop;
        self.update_settings_client();
        self.view.chosen_theme = display.theme.clone();
        if let Some(font) = &display.font {
            self.settings.font_family = Some(font.family.clone());
            self.settings.font_size = Some(font.points);
            self.settings.interface_size = Some(display.interface_size);
        }
        if self.view.desktop {
            self.settings.theme = display.theme.clone();
            self.settings.cursor_blink = Some(display.cursor_blink.unwrap_or(true));
            self.settings.smooth_scroll = Some(display.smooth.unwrap_or(true));
            self.settings.motion = Some(display.motion.unwrap_or(true));
            self.settings.row_height = Some(
                if display.rows_tall < 1.1 {
                    "terminal"
                } else if display.rows_tall < 1.3 {
                    "comfortable"
                } else {
                    "airy"
                }
                .into(),
            );
        }
        self.view.terminal_look = (
            display.light,
            display.background.map(|rgb| (rgb.0, rgb.1, rgb.2)),
        );
        self.apply_theme();
        let size = (display.cols, display.rows);
        if self.view.size != size {
            self.handle(Event::Resize(size.0, size.1));
        }
    }

    /// What the terminal client draws around this view, which its status bar leaves room
    /// for: the bar of workspaces sharing its row, the layer above the workspaces, every
    /// workspace's waiting items for the bell.
    pub fn set_chrome(&mut self, view: ViewId, chrome: &cellix_wire::Chrome) {
        self.with_view(view, |app| {
            app.view.status_room.set(match chrome.bar {
                cellix_wire::BarPlace::SharedRow { left, right } => (left, right),
                _ => (0, 0),
            });
            app.view
                .bar_row
                .set(chrome.bar == cellix_wire::BarPlace::OwnRow);
            app.view.above.set(chrome.above.and_then(|tab| match tab {
                cellix_wire::AboveTab::Workspaces => Some(crate::above::Tab::Workspaces),
                cellix_wire::AboveTab::Projects => Some(crate::above::Tab::Projects),
                cellix_wire::AboveTab::Notifications => Some(crate::above::Tab::Notifications),
                cellix_wire::AboveTab::Machine => Some(crate::above::Tab::Machine),
                cellix_wire::AboveTab::Unknown => None,
            }));
            app.view.workspaces = usize::from(chrome.workspaces.max(1));
            app.view.inbox_shared = (chrome.workspaces > 1 || !chrome.inbox_shared.is_empty())
                .then(|| {
                    chrome
                        .inbox_shared
                        .iter()
                        .filter_map(listed_from_wire)
                        .collect()
                });
            app.view.in_front = chrome.front;
            if chrome.front {
                app.place_keys();
            }
            app.tell_keys();
        });
    }

    /// What a client's chrome reads of the workspace without drawing it: its tile, agents,
    /// what waits, the room its status bar wants and where a quit stands. The room is the
    /// view in `App::view`'s; the rest is the workspace's. A quit's result is the server's
    /// to fill in, since the quit flow runs there.
    pub fn summary(&self) -> cellix_wire::Summary {
        self.summary_at(std::time::Instant::now())
    }

    /// Compare a summary with the last one using the same clock for event ages.
    pub(crate) fn summary_at(&self, now: std::time::Instant) -> cellix_wire::Summary {
        let root = self.workspace.root();
        let title = root.file_name().map_or_else(
            || root.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let ago = |since: std::time::Instant| {
            u64::try_from(now.saturating_duration_since(since).as_millis()).unwrap_or(u64::MAX)
        };
        let tile = match self.tile_state() {
            TileState::NeedsYou => cellix_wire::TileState::NeedsYou,
            TileState::Working => cellix_wire::TileState::Working,
            TileState::Done(at) => cellix_wire::TileState::Done { ago_ms: ago(at) },
            TileState::Stopped(n) => {
                cellix_wire::TileState::Stopped(u32::try_from(n).unwrap_or(u32::MAX))
            }
            TileState::Idle => cellix_wire::TileState::Idle,
            TileState::Nothing => cellix_wire::TileState::Nothing,
        };
        let agents = (self.agent_rows().into_iter())
            .map(|row| cellix_wire::AgentRow {
                icon: row.icon,
                name: row.name,
                urgency: match row.urgency {
                    crate::agents::Urgency::NeedsYou => cellix_wire::Urgency::NeedsYou,
                    crate::agents::Urgency::Done => cellix_wire::Urgency::Done,
                    crate::agents::Urgency::Working => cellix_wire::Urgency::Working,
                    crate::agents::Urgency::Idle => cellix_wire::Urgency::Idle,
                },
                ago_ms: row.since.map(ago),
                detail: row.detail,
                session: row.session,
                parent: row.parent,
                hangs: row.family.hangs,
                leads: row.family.leads,
                folded: row.family.folded,
                heading: row.family.heading,
            })
            .collect();
        let inbox = (self.inbox.items.iter())
            .map(|item| {
                let asked = self.list_asked(&item.key);
                cellix_wire::InboxItem {
                    kind: kind_to_wire(item.kind),
                    // With the request it stands for, which an Answer must send back (0.39.2).
                    key: self.listed_key(&item.key),
                    title: item.title.clone(),
                    detail: item.detail.clone(),
                    ago_ms: ago(item.since),
                    target: target_to_wire(&self.listed_target(item)),
                    answerable: self.answerable(&item.key),
                    folder: String::new(),
                    place: title.clone(),
                    here: true,
                    occurrence: item.occurrence,
                    // Every window gets them here; the server keeps them from a window that
                    // doesn't answer from its list (`server::for_connection`).
                    words: asked.words,
                    allow_once: asked.allow_once,
                    reject_once: asked.reject_once,
                }
            })
            .collect();
        // One look for all of it, or Desktop's question named what its token doesn't.
        let listed = self.stop_listed();
        let (can_keep, has_jobs, dirty) = self.desktop_work_of(&listed);
        let may_run_on = listed.may_run_on();
        let (ends, stop) = self.stop_shown_of(listed);
        cellix_wire::Summary {
            announce: None,
            folder: root.display().to_string(),
            branch: self.branch.clone(),
            tile,
            agents,
            inbox,
            stopped: u32::try_from(self.stopped_count()).unwrap_or(u32::MAX),
            asking: self.asking.is_some(),
            status: cellix_wire::StatusRoom {
                tail: self.status_tail(),
                full: self.status_full_room(),
            },
            quit: cellix_wire::QuitState {
                can_keep,
                has_jobs,
                dirty,
                result: cellix_wire::QuitResult::Idle,
                ends,
                may_run_on,
                stop: Some(stop),
                refused: self.stop_refused().map(String::from),
            },
            compass: self.projects_visible(),
            context: self.context_percent(),
            changes: self.layout_branch().1,
            version: env!("CARGO_PKG_VERSION").to_string(),
            title,
            others: self.view.others.clone(),
            memory_short: (self.memory_short).map(|free| cellix_wire::MemoryShort { free }),
        }
    }

    /// Nothing stands over the window: no overlay of its own and no question about the
    /// workspace.
    pub(super) fn nothing_over(&self) -> bool {
        matches!(self.view.overlay, Overlay::None) && self.asking.is_none()
    }

    /// Asks the question of every window. The window that raised it lets go of what it had
    /// open, as a question has always taken that place; the others keep theirs under it.
    /// Says whether it was asked.
    ///
    /// Only the person's own act puts a question in front of one up (`bidden`): anything else,
    /// a language server's answer, a timer, a file changed, an agent's or the CLI's request,
    /// the server settling a quit, changes nothing then, as an agent's site question that comes
    /// while another is up never has, and is said, once (#138 with #107, 2; claude-1's rule
    /// after claude-desk's review: a question acted on later than it was drawn is what #107
    /// keeps removing, so none waits). Its asker leaves what the person can act on afterwards.
    /// One the person's act puts in front of a site question answers that agent first,
    /// Don't allow, so it's never left owed.
    pub(super) fn put_question(&mut self, confirm: Confirm) -> bool {
        self.put_question_or(confirm, None)
    }

    /// Says why a question wasn't asked, once: the same again isn't said again until a
    /// question is asked.
    pub(super) fn say_unasked(&mut self, said: String) {
        if self.unasked_said.as_ref() != Some(&said) {
            self.say(&said);
            self.unasked_said = Some(said);
        }
    }

    /// `put_question`, saying `unasked` where it isn't asked, in place of its own words.
    pub(super) fn put_question_or(&mut self, confirm: Confirm, unasked: Option<String>) -> bool {
        if self.asking.is_some() && !self.bidden {
            // What it would have said goes with it, as git's reason does with a switch that
            // failed: nothing asks it again (claude-desk on batch 14's fix 2, 2).
            let said = unasked.unwrap_or_else(|| {
                let detail = confirm
                    .detail
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let detail = if detail.is_empty() {
                    String::new()
                } else {
                    format!(": {detail}")
                };
                format!(
                    "{}{detail} (not asked, as another question was up)",
                    confirm.title
                )
            });
            self.say_unasked(said);
            return false;
        }
        self.unasked_said = None;
        #[cfg(unix)]
        if self.asking.take_if(|up| up.owed()).is_some() {
            self.browser_question(super::browser_actions::terminal::Decision::Deny);
        }
        // A rerun waits for nothing else: any question asked meanwhile drops it.
        self.drop_rerun();
        self.view.overlay = Overlay::None;
        self.asking = Some(confirm);
        // Each question asked is a new one, even in the same words as the last, with the
        // window that asked it and the files it's about.
        self.raise();
        true
    }

    /// The theme chosen for this window: its client's own, else the workspace's setting.
    pub(super) fn theme_choice(&self) -> Option<&str> {
        (self.view.chosen_theme.as_deref()).or(self.settings.theme.as_deref())
    }
}

fn kind_to_wire(kind: crate::inbox::Kind) -> cellix_wire::InboxKind {
    use crate::inbox::Kind;
    match kind {
        Kind::Permission => cellix_wire::InboxKind::Permission,
        Kind::Plan => cellix_wire::InboxKind::Plan,
        Kind::Finished => cellix_wire::InboxKind::Finished,
        Kind::Reply => cellix_wire::InboxKind::Reply,
        Kind::TestFailed => cellix_wire::InboxKind::TestFailed,
        Kind::Context => cellix_wire::InboxKind::Context,
        Kind::Compass => cellix_wire::InboxKind::Compass,
        Kind::Clash => cellix_wire::InboxKind::Clash,
        Kind::Question => cellix_wire::InboxKind::Question,
    }
}

fn target_to_wire(target: &crate::inbox::Target) -> cellix_wire::InboxTarget {
    use crate::inbox::Target;
    match target {
        Target::Session(name) => cellix_wire::InboxTarget::Session(name.clone()),
        Target::Plan => cellix_wire::InboxTarget::Plan,
        Target::Thread(id) => cellix_wire::InboxTarget::Thread(*id),
        Target::Tests => cellix_wire::InboxTarget::Tests,
        Target::Compass => cellix_wire::InboxTarget::Compass,
    }
}

/// A waiting item another workspace's server sent, as the bell's list holds it. One of a
/// kind or target a newer peer added is left out.
fn listed_from_wire(item: &cellix_wire::InboxItem) -> Option<Listed> {
    use crate::inbox::{Kind, Target};
    let kind = match item.kind {
        cellix_wire::InboxKind::Permission => Kind::Permission,
        cellix_wire::InboxKind::Plan => Kind::Plan,
        cellix_wire::InboxKind::Finished => Kind::Finished,
        cellix_wire::InboxKind::Reply => Kind::Reply,
        cellix_wire::InboxKind::TestFailed => Kind::TestFailed,
        cellix_wire::InboxKind::Context => Kind::Context,
        cellix_wire::InboxKind::Compass => Kind::Compass,
        cellix_wire::InboxKind::Clash => Kind::Clash,
        cellix_wire::InboxKind::Question => Kind::Question,
        cellix_wire::InboxKind::Unknown => return None,
    };
    let target = match &item.target {
        cellix_wire::InboxTarget::Session(name) => Target::Session(name.clone()),
        cellix_wire::InboxTarget::Plan => Target::Plan,
        cellix_wire::InboxTarget::Thread(id) => Target::Thread(*id),
        cellix_wire::InboxTarget::Tests => Target::Tests,
        cellix_wire::InboxTarget::Compass => Target::Compass,
        cellix_wire::InboxTarget::Unknown => return None,
    };
    let now = std::time::Instant::now();
    let since = now
        .checked_sub(std::time::Duration::from_millis(item.ago_ms))
        .unwrap_or(now);
    Some(Listed {
        root: PathBuf::from(&item.folder),
        place: item.place.clone(),
        here: item.here,
        answerable: item.answerable && crate::above::LISTS_ANSWER,
        asked: crate::inbox::Asked {
            words: item.words.clone(),
            allow_once: item.allow_once,
            reject_once: item.reject_once,
        },
        item: crate::inbox::Waiting {
            occurrence: item.occurrence,
            kind,
            key: item.key.clone(),
            title: item.title.clone(),
            detail: item.detail.clone(),
            since,
            target,
        },
    })
}

/// The terminal window and its server use the same type row for a grid cell.
pub(crate) fn measure_for(display: &cellix_wire::Display) -> Rc<dyn Measure> {
    match display.cell {
        Some((width, row))
            if display.tier != cellix_wire::Tier::Cells && width != 0 && row != 0 =>
        {
            let tall = if display.rows_tall.is_finite() && display.rows_tall > 0.0 {
                display.rows_tall
            } else {
                1.0
            };
            let type_row = (f32::from(row) / tall).round() as usize;
            Rc::new(
                cellix_render::FontMeasure::for_family(
                    usize::from(width),
                    usize::from(row),
                    display
                        .font
                        .as_ref()
                        .map_or(cellix_render::typeface::DEFAULT_FAMILY, |f| {
                            f.family.as_str()
                        }),
                )
                .with_type_row(type_row.max(1)),
            )
        }
        _ => Rc::new(CellMeasure),
    }
}
