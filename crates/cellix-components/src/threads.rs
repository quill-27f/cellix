//! The comments on a document, beside it: each one a short conversation with whoever's
//! working on it, where the agent's answer lands under the question.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use cellix_render::{Bounds, Font, Grid, Icon, Measure, Paint, Rect, Style};
use cellix_wire::review::threads::{ADDRESSED, About, Reply, Thread, Verdict, YOU};

use crate::field::TextBox;
pub use crate::links::web_spans;
use crate::markdown::{Markdown, PageRow, Plain};
use crate::measures::BUTTON_GAP;
use crate::theme::Theme;
// Wrapping lives in `crate::wrap`, so every client breaks rows the same way (#115).
use crate::wrap::{row_breaks, stretch};
pub use crate::wrap::{wrap, wrap_in};

/// Columns from the pane's edge to its text edge, where every view in the pane starts its
/// words, and where the list's head and a card's edge stand.
const SIDE: u16 = 2;
const CARD_RADIUS: u8 = 33;
/// A card's buttons say what the palette calls the same thing, in its Title Case: "Ask agent"
/// stood on a card beside "Ask Agent" in its own hint, Problems and the selection's buttons.
const ASK: &str = "Ask Agent";
const REPLY: &str = "Reply";
const RESOLVE: &str = "Resolve";
/// On the reviewer's own comment, after those, or behind a "⋯" at the row's end when they
/// don't fit: on a row of their own, a narrow card had three rows of buttons.
const EDITS: [&str; 2] = ["Edit", "Delete"];
/// The button that opens a menu of Edit and Delete, where they don't fit beside the others.
const MORE: &str = "\u{22ef}";
/// On a comment an agent says it addressed: settle it, or say it isn't done.
const ADDRESSED_BUTTONS: [&str; 2] = ["Resolve", NOT_DONE];
const NOT_DONE: &str = "Not Done";
/// Under a suggestion: take it, ask about it without taking it, or drop it.
const CHOICES: [&str; 3] = ["Keep", "Reply", "Dismiss"];
/// Under an agent's rewrite: take it in place of the words, put it in as a suggestion to
/// settle on the page, or turn it down.
const ACCEPT_REWRITE: &str = "Accept Rewrite";
const APPLY_REWRITE: &str = "Apply as Suggestion";
const REWRITE: [&str; 3] = [ACCEPT_REWRITE, APPLY_REWRITE, "Not This"];
const REOPEN: [&str; 1] = ["Reopen"];
/// The palette's "Comments: Check My Review".
const CHECK: &str = "Check My Review";
/// What the row over the comments offers for the document's suggestions.
const SETTLE: [&str; 3] = ["Accept All", "Reject All", "Next"];
/// Under the words that say no comment is open: how one is made.
/// It named only Alt+C, not the button a selection shows, which names the keys as they're set.
const EMPTY_HINT: &str = "Select text, then press Comment.";
/// Columns the agent's icon takes on Check My Review.
const CHECK_ICON: u16 = 2;
/// The kinds of comment a careful review covers, in the order the strip shows them.
pub const KINDS: [&str; 5] = [
    "Clarity",
    "Correctness",
    "Evidence",
    "Structure",
    "Reproducibility",
];
/// How far the summary and Check My Review are lifted in their row, so the pills under
/// them have half a row of clear air.
const CHECK_LIFT: f32 = 0.25;
/// What stands between a card's header and its number, which comes last.
const NUMBER_GAP: &str = " \u{b7} #";
/// How far inside its row a selection's tint on a card stands, top and foot, in rows; and at
/// the foot of the row over an answer's line, which then keeps `LINE_AIR` from it: inset as
/// any other, it stood 4.5 px over the line (the ui-expert's review of 50-comment-selected).
const SELECTION_INSET: f32 = 0.05;
const SELECTION_OVER_LINE: f32 = 0.12;
/// How far a file's heading is lifted in its row, clear of the card under it.
const FILE_LIFT: f32 = 0.3;
const BUTTON_PADDING: usize = 1;
/// The size buttons set their text at, as `Grid::button` does.
pub const BUTTON_TEXT: u8 = crate::measures::BUTTON_TEXT;
pub const SMALL: u8 = 85;

/// What a click in the panel lands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// A link in a comment's words or a reply: the comment, and which of its links, counting
    /// through its words and then its replies as `links` does.
    Link(u32, usize),
    /// Asks which order to list the comments in.
    Sort,
    /// One of the emoji that stand under a comment being written, by its place among them.
    Quick(usize),
    /// The button after them, which lists every emoji.
    Emoji,
    /// One of the emoji offered for the name being typed, by its place among them.
    Suggested(usize),
    /// The button that adds a picture to the comment being written.
    AddPicture,
    /// Sends the comment being written, as Enter does, or drops it, as Esc does.
    Send,
    Cancel,
    /// A picture on a comment's card: the comment, and which of its pictures, counting
    /// through its words and then its replies as `pictures_of` does.
    Picture(u32, usize),
    Open(u32),
    Reply(u32),
    Ask(u32),
    Resolve(u32),
    /// Asks the agent to check the review and suggest more.
    Check,
    /// Sends every comment no agent has had to the agent, in one message.
    SendAll,
    /// Takes an agent's suggestion as the reviewer's own, or drops it.
    Keep(u32),
    Dismiss(u32),
    /// Puts an agent's rewrite in place of the words it's about, or in the document as a
    /// suggestion, or turns it down.
    AcceptRewrite(u32),
    Apply(u32),
    Decline(u32),
    /// Opens a resolved comment again.
    Reopen(u32),
    /// Changes the reviewer's own comment, or removes it.
    Edit(u32),
    Delete(u32),
    /// Changes one of the reviewer's own replies, or removes a reply, the reviewer's or an
    /// agent's: the comment, and the reply's place among its replies.
    EditReply(u32, usize),
    DeleteReply(u32, usize),
    /// The "⋯" that stands for those two where they don't fit beside who wrote the reply.
    ReplyMore(u32, usize),
    /// Opens a menu of those two, from the "⋯" that stands for them on a narrow card.
    More(u32),
    /// Makes a to-do out of the comment, linked to it: the author's way to track the fix.
    MakeTodo(u32),
    /// Shows the resolved comments too, or hides them again.
    ToggleResolved,
    /// Opens the file a heading names, by a comment on it.
    File(u32),
    /// Lists only the comments of a kind, from its pill, or all of them again.
    Kind(&'static str),
    /// Picks the kind of the comment being written, from its chip, or none again.
    DraftKind(&'static str),
    /// Shows on a comment's card how its words changed since it was made, or hides it.
    Changes(u32),
    /// Answers an agent that says it addressed a comment, that it isn't done.
    NotDone(u32),
    /// Resolves every comment an agent says it addressed.
    ResolveAddressed,
    /// Settles every suggestion in the document, or goes to the next one.
    AcceptAll,
    RejectAll,
    NextSuggestion,
    /// On a remote doc: posts the reviewer's comment, or one of their replies by its place
    /// among the replies, to the doc through the agent. Only this press ever posts.
    Post(u32, Option<usize>),
    /// Puts a comment's words, or a reply's, on the clipboard, to paste into the doc.
    CopyWords(u32, Option<usize>),
    /// Has the agent make the reviewer's comment short and clear, or takes its suggestion, or
    /// keeps the comment as it is.
    /// Each is on a comment, or on one of the reviewer's replies by its place among them.
    Polish(u32, Option<usize>),
    UsePolish(u32, Option<usize>),
    KeepMine(u32, Option<usize>),
    /// Has the agent say whether the reviewer's comment holds up, or takes what it said away.
    Validate(u32, Option<usize>),
    DismissValidation(u32, Option<usize>),
    /// From the top of the pane: puts back what the last action there changed.
    Undo,
    /// Whose comments are kept, where the file isn't as Cellix last had it.
    ChooseComments,
    /// Opens the doc a comment is on, in the browser.
    OpenInDoc(u32),
    /// From the top of the pane: Validate or Polish every comment of the reviewer's that has
    /// nothing from it yet, two at a time; post every draft, one at a time, once asked; or stop
    /// what hasn't started.
    ValidateAll,
    PolishAll,
    PostAll,
    StopAll,
}

/// On a remote doc, the reviewer's comment's buttons while it's a draft, while it posts, and
/// when a post failed; and a posted comment's, the reviewer's or someone else's.
const POST: &str = "Post to Doc";
const POST_REPLY: &str = "Post Reply";
const RETRY: &str = "Retry";
const COPY: &str = "Copy";
const POLISH: &str = "Polish";
const VALIDATE: &str = "Validate";
const USE_THIS: &str = "Use This";
const KEEP_MINE: &str = "Keep Mine";
const DISMISS: &str = "Dismiss";
const OPEN_IN_DOC: &str = "Open in Doc";
/// On a comment's menu: the author's way to track the fix in the shared list.
const MAKE_TODO: &str = "Make a To-do";
/// A card's buttons, the same on a page of the project and on a remote doc, in the same order:
/// the reviewer's own Validate, Polish, Copy, Ask Agent and Reply, a remote draft's Post to Doc
/// filled before them, and a page's Resolve after; someone else's Reply and Ask Agent. A
/// remote comment is resolved in the doc, by the doc tool. A posted comment of the reviewer's
/// is the doc's now, so Polish, which would change its words here only, isn't on it, nor
/// Edit and Delete; while it posts there's only Copy.
/// The reviewer's own card on a page of the project: one filled button that sends it to the
/// agent by name, then Reply and Resolve, and the rest behind its "⋯". Eight equal buttons
/// stood on it, with nothing to say which was the one to press (the person's tour of 13
/// December 2026).
const LOCAL_BUTTONS: [&str; 2] = [REPLY, RESOLVE];
/// What the reviewer's own card keeps behind its "⋯", before Edit and Delete.
const LOCAL_MENU: [&str; 3] = [VALIDATE, POLISH, COPY];
/// The filled button's words with no agent here to name: a press offers to start one.
const SEND_ANY: &str = "Send to Agent";
/// What it says on a card too narrow for that beside its "⋯".
const SEND_SHORT: &str = "Send";
const DRAFT_BUTTONS: [&str; 6] = [POST, VALIDATE, POLISH, COPY, ASK, REPLY];
const FAILED_BUTTONS: [&str; 6] = [RETRY, VALIDATE, POLISH, COPY, ASK, REPLY];
const POSTING_BUTTONS: [&str; 1] = [COPY];
const POSTED_BUTTONS: [&str; 4] = [VALIDATE, COPY, ASK, REPLY];
const THEIRS_BUTTONS: [&str; 2] = [REPLY, ASK];
const POLISH_CHOICE: [&str; 2] = [USE_THIS, KEEP_MINE];
const VALIDATE_CHOICE: [&str; 1] = [DISMISS];
const VALIDATE_ALL: &str = "Validate All";
/// Under a reviewer's posted reply, where Polish isn't.
const POSTED_REPLY_NOTE: &str = "Polish is for a draft: a posted reply is the doc's.";
const POLISH_ALL: &str = "Polish All";
const POST_ALL: &str = "Post All Drafts";
const STOP: &str = "Stop";
const UNDO: &str = "Undo";
/// Asks whose comments are kept, where their file isn't Cellix's to write.
const CHOOSE: &str = "Choose\u{2026}";
/// The one there's only one answer to, which asks first.
const SAVE_MINE: &str = "Save Mine\u{2026}";

fn yours(thread: &Thread) -> bool {
    thread.author.is_empty() && thread.suggested_by.is_empty()
}

/// Whether Validate All takes a comment: the reviewer's own, open, with nothing from Validate
/// for its words as they are. Not one set aside for a plan's agent: only its own card's
/// Validate shows it to another.
pub fn wants_validation(thread: &Thread) -> bool {
    yours(thread)
        && !thread.resolved
        && !thread.for_plan
        && thread
            .validation
            .as_ref()
            .is_none_or(|v| v.on != thread.text)
}

/// Whether Polish All takes one: the same, but for one posted to a remote doc, whose words
/// are the doc's.
pub fn wants_polish(thread: &Thread) -> bool {
    let posted = thread.remote.is_some() && !thread.unposted();
    yours(thread)
        && !thread.resolved
        && !thread.for_plan
        && !posted
        && thread.polished.as_ref().is_none_or(|p| p.on != thread.text)
}

/// Validate or Polish on a comment with nothing of its own to show yet: under way, by which
/// agent, or why it said nothing. What it says once it has is kept with the comment.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Pending {
    Running(String),
    Failed(String),
}

/// Each comment's Validate, or each one's Polish, by its comment.
/// A reply's is by its place among the replies, as well as its comment.
pub type Pendings = std::collections::HashMap<(u32, Option<usize>), Pending>;

/// What a box under a comment's words holds: what Validate said of it, or Polish's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Boxed {
    Validated(Verdict),
    Polished,
}

impl Boxed {
    /// The word on its chip, and its buttons.
    fn chip(self) -> &'static str {
        match self {
            Boxed::Validated(verdict) => verdict.words(),
            Boxed::Polished => "Polished",
        }
    }

    fn choices(self) -> &'static [&'static str] {
        match self {
            Boxed::Validated(_) => &VALIDATE_CHOICE,
            Boxed::Polished => &POLISH_CHOICE,
        }
    }

    /// Its chip's colour: green for a comment that holds up, the warning colour for one that
    /// doesn't or is answered already, and the accent for Polish's words.
    fn tone(self, theme: &Theme) -> cellix_render::Rgb {
        match self {
            Boxed::Validated(Verdict::HoldsUp) => theme.git_added,
            Boxed::Validated(_) => theme.attention,
            Boxed::Polished => theme.accent,
        }
    }
}

/// Which of a remote comment's rows of buttons a card has: the reviewer's, by where it stands,
/// or someone else's from the doc.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PostState {
    Draft,
    Posting,
    Failed,
    /// It may be on the doc already, so it's looked for there before it's posted again; and
    /// whether the doc's link is known, to open it by.
    Doubted(bool),
    Posted,
    Theirs,
}

/// What's said of a comment or a reply whose post was left under way.
const MAYBE_POSTED: &str = "May have been posted";

/// What's known here of the docs comments are on.
pub trait Docs: std::fmt::Debug {
    /// Whether the doc this file is the copy of has a link to open.
    fn has_link(&self, file: &str) -> bool;
}

/// Whether a comment on this file can be opened on its doc.
fn linked(view: View, file: &str) -> bool {
    view.docs.is_some_and(|docs| docs.has_link(file))
}

/// A remote comment's state as its card shows it.
fn posting_of(thread: &Thread, view: View) -> Option<PostState> {
    use cellix_wire::review::threads::Sent;
    let remote = thread.remote.as_ref()?;
    if !thread.author.is_empty() {
        return Some(PostState::Theirs);
    }
    Some(match remote.state {
        Sent::Draft => PostState::Draft,
        // Whether it got there isn't known: posted again, or not, by the person.
        Sent::Posting if remote.doubted => PostState::Doubted(linked(view, &thread.file)),
        Sent::Posting => PostState::Posting,
        Sent::Failed { .. } => PostState::Failed,
        Sent::Posted { .. } => PostState::Posted,
    })
}

/// Where the reviewer's reply on a remote doc stands; none for someone else's, or an agent's.
fn reply_posting(reply: &Reply, file: &str, view: View) -> Option<PostState> {
    use cellix_wire::review::threads::Sent;
    let remote = reply.remote.as_ref().filter(|_| reply.author == YOU)?;
    Some(match remote.state {
        Sent::Draft => PostState::Draft,
        // Whether it got there isn't known: posted again, or not, by the person.
        Sent::Posting if remote.doubted => PostState::Doubted(linked(view, file)),
        Sent::Posting => PostState::Posting,
        Sent::Failed { .. } => PostState::Failed,
        Sent::Posted { .. } => PostState::Posted,
    })
}

/// The buttons under the reviewer's reply, by where it stands: Validate and Polish as on a
/// comment, Post Reply or Retry first and Copy last on a remote doc. A posted reply is the
/// doc's, which can't take new words for it, so it has Validate only.
fn reply_post_labels(posting: Option<PostState>) -> &'static [&'static str] {
    match posting {
        None => &[VALIDATE, POLISH],
        Some(PostState::Draft) => &[POST_REPLY, VALIDATE, POLISH, COPY],
        Some(PostState::Failed) => &[RETRY, VALIDATE, POLISH, COPY],
        // Its words may be the doc's by now, so nothing here changes them.
        Some(PostState::Doubted(true)) => &[OPEN_IN_DOC, RETRY, COPY],
        Some(PostState::Doubted(false)) => &[RETRY, VALIDATE, POLISH, COPY],
        Some(PostState::Posted) => &[VALIDATE],
        Some(PostState::Posting | PostState::Theirs) => &POSTING_BUTTONS,
    }
}

/// Those buttons a row at a time, as many on each as fit a card `width` wide: on one row they
/// ran past a narrow pane's edge, where nothing could press them (codex-review).
fn reply_post_rows(
    posting: Option<PostState>,
    width: f32,
    measure: &dyn Measure,
) -> Vec<Vec<&'static str>> {
    let gap = f32::from(BUTTON_GAP);
    let mut rows: Vec<Vec<&'static str>> = Vec::new();
    let mut used = 0.0;
    for label in reply_post_labels(posting) {
        let wide = chip_cells(label, measure).chars().count() as f32;
        match rows.last_mut() {
            Some(row) if used + gap + wide <= width => {
                row.push(label);
                used += gap + wide;
            }
            _ => {
                rows.push(vec![label]);
                used = wide;
            }
        }
    }
    rows
}

/// The mark a remote card's button has before its words, as the board draws them: a plane
/// on what posts, two sheets on Copy.
fn button_icon(label: &str) -> Option<Icon> {
    match label {
        POST | POST_REPLY | RETRY => Some(Icon::Send),
        COPY => Some(Icon::Copy),
        _ => None,
    }
}

/// Columns a button's mark takes, with the air between it and the words.
const BUTTON_ICON: u16 = 2;
/// How tall the square a button's mark is drawn in is, in rows, and the air between its ink
/// and the words, in columns.
const BUTTON_MARK: f32 = 0.62;
const BUTTON_MARK_GAP: f32 = 0.7;

/// A button with its mark and its words in its middle, as one, where marks are painted; its
/// words alone where they aren't.
fn icon_button(
    grid: &mut Grid,
    (x, y): (u16, u16),
    (cells, label, icon): (&str, &str, Icon),
    (fill, style): (cellix_render::Rgb, Style),
    measure: &dyn Measure,
) {
    if measure.in_cells() {
        grid.button(x, y, cells, label, fill, style);
        return;
    }
    grid.button(x, y, cells, "", fill, style);
    let font = Font {
        size: BUTTON_TEXT,
        ..Font::default()
    };
    let words = measure.width(label, font);
    let whole = cells.chars().count() as f32;
    // The mark at the board's share of the words' capitals, its ink (2 to 22 of its 24) then
    // the same air before the words on every button: as the glyph's own size it stood 29 px
    // tall over 17 px capitals, and Copy's words were nearer it than Post to Doc's.
    let side = icon_columns(BUTTON_MARK, measure);
    let ink = side * 20.0 / 24.0;
    let lead = side * 2.0 / 24.0;
    let start = x as f32 + (whole - words - ink - BUTTON_MARK_GAP) / 2.0;
    let painted = grid.painted_so_far();
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(
            start - lead,
            f32::from(y) + (1.0 - BUTTON_MARK) / 2.0,
            side,
            BUTTON_MARK,
        ),
        icon,
        color: style.fg,
    });
    let at = start + ink + BUTTON_MARK_GAP;
    let text = Style {
        painted: true,
        ..style
    };
    // Its letters a cell in from the button's start, a cell each, so the screen's text has
    // them whole: from where they're painted they ran past its end ("Post to Do").
    let end = x + whole as u16;
    let cell = (x + 1)
        .min(end.saturating_sub(label.chars().count() as u16))
        .max(x);
    grid.label_at(at, cell, y, label, text, end, BUTTON_TEXT);
    grid.centre_span_since(painted);
}

/// Which buttons a card has: the reviewer's own on a page of the project, with what its Send
/// says and whether it's filled (not while a rewrite on the card waits, whose Accept Rewrite is
/// then the one to press), or a remote one's by where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Deck {
    Local(&'static str, bool),
    Remote(PostState),
    /// A remote one's on the doc, with a reply on it that may have been posted: each such reply
    /// opens the doc beside its own warning and Retry, so the card's own is left out.
    Opened(PostState),
}

/// What the reviewer's own card's filled button says: "Send to" the agent its comment goes to,
/// by name, or "Send to Agent" with none here. Each name's words are made once and kept, as a
/// card's labels are, for the few agents a person has.
pub fn send_words(agent: &str) -> &'static str {
    use std::sync::Mutex;
    static MADE: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    let agent = agent.trim();
    if agent.is_empty() || agent == "the agent" {
        return SEND_ANY;
    }
    let words = format!("Send to {agent}");
    let Ok(mut made) = MADE.lock() else {
        return SEND_ANY;
    };
    if let Some(found) = made.iter().find(|w| **w == words) {
        return found;
    }
    let kept: &'static str = Box::leak(words.into_boxed_str());
    made.push(kept);
    kept
}

/// Whether a button is a card's Send.
fn is_send(label: &str) -> bool {
    label == SEND_SHORT || label.starts_with("Send to ")
}

/// What the button that sends says in `room` columns where `label` is too wide for them, the
/// most of it that fits. None for another button, and with room for none.
fn send_in(label: &str, room: f32, measure: &dyn Measure) -> Option<&'static str> {
    [SEND_ANY, SEND_SHORT].into_iter().find(|less| {
        is_send(label)
            && less.len() < label.len()
            && chip_cells(less, measure).chars().count() as f32 <= room
    })
}

/// The chips of a card's buttons, in their order.
fn deck_chips(deck: Deck) -> Vec<&'static str> {
    match deck {
        Deck::Local(send, _) => [send].into_iter().chain(LOCAL_BUTTONS).collect(),
        Deck::Remote(PostState::Draft) => DRAFT_BUTTONS.to_vec(),
        Deck::Remote(PostState::Posting) => POSTING_BUTTONS.to_vec(),
        Deck::Remote(PostState::Failed | PostState::Doubted(false)) => FAILED_BUTTONS.to_vec(),
        Deck::Remote(PostState::Doubted(true)) => {
            [OPEN_IN_DOC].into_iter().chain(FAILED_BUTTONS).collect()
        }
        Deck::Remote(PostState::Posted) => POSTED_BUTTONS.to_vec(),
        Deck::Remote(PostState::Theirs) => THEIRS_BUTTONS.to_vec(),
        Deck::Opened(posting) => deck_chips(Deck::Remote(posting)),
    }
}

/// What a card always keeps behind its "⋯", first in its menu.
fn deck_menu(deck: Deck) -> &'static [&'static str] {
    match deck {
        Deck::Local(..) => &LOCAL_MENU,
        Deck::Remote(_) | Deck::Opened(_) => &[],
    }
}

/// The plain ones at its end: the reviewer's Edit and Delete, a posted one's Open in Doc.
fn deck_ends(deck: Deck) -> &'static [&'static str] {
    match deck {
        Deck::Local(..)
        | Deck::Remote(PostState::Draft | PostState::Failed | PostState::Doubted(_)) => &EDITS,
        Deck::Remote(PostState::Posting) | Deck::Opened(_) => &[],
        Deck::Remote(PostState::Posted | PostState::Theirs) => &[OPEN_IN_DOC],
    }
}

/// What a press on one of a card's buttons does.
fn deck_hit(label: &str, id: u32) -> Hit {
    match label {
        POST | RETRY => Hit::Post(id, None),
        COPY => Hit::CopyWords(id, None),
        POLISH => Hit::Polish(id, None),
        VALIDATE => Hit::Validate(id, None),
        REPLY => Hit::Reply(id),
        ASK => Hit::Ask(id),
        RESOLVE => Hit::Resolve(id),
        OPEN_IN_DOC => Hit::OpenInDoc(id),
        "Edit" => Hit::Edit(id),
        "Delete" => Hit::Delete(id),
        MAKE_TODO => Hit::MakeTodo(id),
        send if is_send(send) => Hit::Ask(id),
        _ => Hit::More(id),
    }
}

/// A card's buttons as rows of their labels: as many chips to a row as fit a card `width`
/// wide, the rest on the next, flowing left to right; the plain ones at the last row's end
/// where they fit, else the "⋯" that opens a menu of them. A short card keeps one row, and the
/// chips that don't fit it go in that menu too. Gives the rows, what ends the last, and what
/// the menu holds.
struct DeckRows {
    rows: Vec<Vec<&'static str>>,
    ends: Vec<&'static str>,
    more: Vec<&'static str>,
}

fn deck_labels(deck: Deck, short: bool, width: f32, measure: &dyn Measure) -> DeckRows {
    let mut laid = deck_flow(deck, short, width, measure);
    let menu = deck_menu(deck);
    if menu.is_empty() {
        return laid;
    }
    // What the card always keeps behind its "⋯" goes first there, then what didn't fit, and
    // Edit and Delete last.
    let mut more = menu.to_vec();
    more.extend(laid.more.drain(..).filter(|label| *label != MORE));
    more.extend(deck_ends(deck).iter().copied());
    DeckRows {
        rows: laid.rows,
        ends: vec![MORE],
        more,
    }
}

fn deck_flow(deck: Deck, short: bool, width: f32, measure: &dyn Measure) -> DeckRows {
    let gap = f32::from(BUTTON_GAP);
    let mut rows: Vec<Vec<&'static str>> = Vec::new();
    let mut more = Vec::new();
    let mut used = 0.0;
    for label in deck_chips(deck) {
        let mut label = label;
        let mut wide = chip_cells(label, measure).chars().count() as f32;
        // A long agent's name ran past the card's edge.
        if wide > width
            && let Some(less) = send_in(label, width, measure)
        {
            label = less;
            wide = chip_cells(label, measure).chars().count() as f32;
        }
        match rows.last_mut() {
            _ if !more.is_empty() => more.push(label),
            Some(row) if used + gap + wide <= width + 1.0 => {
                row.push(label);
                used += gap + wide;
            }
            Some(_) if short => more.push(label),
            _ => {
                rows.push(vec![label]);
                used = wide;
            }
        }
    }
    let plain = |labels: &[&str]| -> f32 {
        labels
            .iter()
            .map(|label| (plain_cells(label, measure).chars().count() + PLAIN_GAP as usize) as f32)
            .sum()
    };
    let room = width + f32::from(PLAIN_GAP);
    // A card that keeps a menu always ends in its "⋯"; Edit and Delete are in the menu.
    let ends: &[&'static str] = if deck_menu(deck).is_empty() {
        deck_ends(deck)
    } else {
        &[MORE]
    };
    if more.is_empty() && used + gap + plain(ends) <= room {
        return DeckRows {
            rows,
            ends: ends.to_vec(),
            more,
        };
    }
    if more.is_empty() && ends.is_empty() {
        return DeckRows {
            rows,
            ends: Vec::new(),
            more,
        };
    }
    // One row full: its last chips go down to a second, with the plain ones after them, as
    // Edit stands beside Resolve. Never to a third: "Edit and Delete took a third row".
    let chips = |labels: &[&str]| -> f32 {
        labels
            .iter()
            .map(|label| chip_cells(label, measure).chars().count() as f32 + gap)
            .sum()
    };
    if more.is_empty() && rows.len() == 1 && !short {
        let mut first = rows[0].clone();
        let mut down: Vec<&'static str> = Vec::new();
        while first.len() > 1 {
            if let Some(label) = first.pop() {
                down.insert(0, label);
            }
            if chips(&down) + plain(ends) <= room {
                return DeckRows {
                    rows: vec![first, down],
                    ends: ends.to_vec(),
                    more,
                };
            }
        }
    }
    // The "⋯", with room for it made on the last row by what it then holds.
    let mut last = rows.pop().unwrap_or_default();
    let mut used = chips(&last);
    // Its box and a column before it are kept free first: a chip that reached into them took
    // its press, and sent the comment (#333).
    let most = room + 1.0 - plain(&[MORE]);
    while used > most {
        let Some(label) = last.pop() else { break };
        used -= chips(&[label]);
        // The one that sends says less before it goes in the menu.
        if let Some(less) = send_in(label, most - used - gap, measure) {
            last.push(less);
            break;
        }
        more.insert(0, label);
    }
    rows.push(last);
    more.extend(ends.iter().copied());
    DeckRows {
        rows,
        ends: vec![MORE],
        more,
    }
}

/// Whether a card's `label` is a button in a box though it's a plain mark elsewhere. The
/// reviewer's card keeps five actions behind its "⋯", so it's a quiet button in the words'
/// colour, as Reply is: as plain dots it was the faintest thing on the card (the ui-expert,
/// 14 December).
fn is_boxed(label: &str, deck: Deck) -> bool {
    label == MORE && matches!(deck, Deck::Local(..))
}

/// Whether a card's button is its one filled one: Send to the agent, Post to Doc or Retry,
/// or Open in Doc where it may be on the doc already.
fn is_main(label: &str, deck: Deck, place: (usize, usize)) -> bool {
    let doubted = matches!(deck, Deck::Remote(PostState::Doubted(_)));
    place == (0, 0)
        && ((matches!(label, POST | RETRY) && !doubted)
            || (label == OPEN_IN_DOC && doubted)
            || (is_send(label) && matches!(deck, Deck::Local(_, true))))
}

/// Whether it's painted as what ends the row, at the card's right, and not as a chip.
fn ends_row(label: &str, deck: Deck, place: (usize, usize)) -> bool {
    is_boxed(label, deck)
        || (!is_main(label, deck, place)
            && (EDITS.contains(&label) || label == MORE || label == OPEN_IN_DOC))
}

/// A button as its label, its padded cells and the column it starts at.
type Placed = (&'static str, String, u16);

/// A card's buttons in rows, each as (label, padded cells, start column), the chips from the
/// card's left and what ends the last row at its right; with how far right of their cells those
/// at the end are painted.
fn deck_rows(
    area: Rect,
    (deck, short): (Deck, bool),
    view: View,
    measure: &dyn Measure,
) -> (Vec<Vec<Placed>>, f32) {
    let width = text_width(area, view, measure);
    let laid = deck_labels(deck, short, width, measure);
    let mut rows: Vec<Vec<Placed>> = laid
        .rows
        .iter()
        .map(|labels| row_of(area, labels, measure))
        .collect();
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    let boxed = is_boxed(MORE, deck) && laid.ends == [MORE];
    let (ends, nudge) = edits(area, (&laid.ends, boxed), view, measure);
    if let Some(last) = rows.last_mut() {
        last.extend(ends);
    }
    (rows, nudge)
}

/// What a card's "⋯" holds, each with what a press on it does: Edit and Delete where they
/// don't fit beside the others, and on a short card the buttons that don't fit its row.
pub fn more_of(
    area: Rect,
    shown: Shown,
    id: u32,
    measure: &dyn Measure,
) -> Vec<(&'static str, Hit)> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let deck = all.iter().find_map(|line| match line {
        Line::Deck(of, deck, _) if *of == id => Some(*deck),
        _ => None,
    });
    let Some(deck) = deck else {
        return vec![
            ("Edit", Hit::Edit(id)),
            ("Delete", Hit::Delete(id)),
            (MAKE_TODO, Hit::MakeTodo(id)),
        ];
    };
    let short = is_short(id, shown.1, shown.4);
    let mut menu: Vec<(&'static str, Hit)> = deck_labels(deck, short, width, measure)
        .more
        .into_iter()
        .map(|label| (label, deck_hit(label, id)))
        .collect();
    // A comment's fix belongs in the shared list, and its menu is where a card keeps what
    // isn't a button.
    if !menu.iter().any(|(label, _)| *label == MAKE_TODO) {
        menu.push((MAKE_TODO, Hit::MakeTodo(id)));
    }
    menu
}

/// The cells a chip takes: its words' and, where marks are painted, its mark's.
fn chip_cells(label: &str, measure: &dyn Measure) -> String {
    let mut cells = button_cells(label, measure);
    if button_icon(label).is_some() && !measure.in_cells() {
        cells.push_str(&" ".repeat(BUTTON_ICON as usize));
    }
    cells
}

/// An agent's verdict on a comment, from how its reply starts: `Agree (Evidence): …` or
/// `Disagree: …`. Gives what to show, the kind if it names one, and the rest of the reply.
/// The new words of an agent's rewrite, from its reply.
pub fn rewrite(text: &str) -> Option<&str> {
    text.strip_prefix("Rewrite: ")
}

pub fn verdict(text: &str) -> Option<(&'static str, &str, &str)> {
    let (shown, rest) = match text.strip_prefix("Agree") {
        Some(rest) => ("agrees", rest),
        None => ("pushes back", text.strip_prefix("Disagree")?),
    };
    let rest = rest.trim_start();
    let (kind, rest) = match rest.strip_prefix('(').and_then(|r| r.split_once(')')) {
        Some((kind, after)) => (kind.trim(), after),
        None => ("", rest),
    };
    let rest = rest.trim_start_matches(':').trim_start();
    Some((shown, kind, rest))
}

/// A row of a card's words, with the links on it: each as the bytes it takes of the row, and
/// whether it goes on from the row before, where an address too wide for a row was broken.
struct Worded {
    text: String,
    links: Vec<(usize, usize, bool)>,
    /// Where the words are Markdown, the row of them as a page lays it out (`card_page`), its
    /// glyphs where they stand and where each comes from in the words; `text` is its letters.
    page: Option<Rc<dyn PageRow>>,
}

impl std::ops::Deref for Worded {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl Worded {
    fn as_str(&self) -> &str {
        &self.text
    }

    /// How many links start on it, rather than go on from the row before.
    fn starting(&self) -> usize {
        self.links.iter().filter(|(.., on)| !on).count()
    }
}

/// `words` broken into rows `width` wide, set at `size`, each with its links. They're found in the words
/// whole, so an address broken across rows is a link on each of them, and opens whole.
fn worded(words: &str, width: f32, size: u8, measure: &dyn Measure) -> Vec<Worded> {
    let font = Font {
        size,
        ..Font::default()
    };
    let rows = wrap_in(words, width, font, measure);
    let links = link_spans(words);
    let texts: Vec<&str> = rows.iter().map(String::as_str).collect();
    let starts = row_starts(words, &texts);
    rows.into_iter()
        .zip(starts)
        .map(|(text, at)| {
            let links = match at {
                Some(at) => {
                    let end = at + text.len();
                    (links.iter())
                        .filter(|(start, stop)| *start < end && *stop > at)
                        .map(|(start, stop)| {
                            ((*start).max(at) - at, (*stop).min(end) - at, *start < at)
                        })
                        .collect()
                }
                None => (link_spans(&text).into_iter())
                    .map(|(start, stop)| (start, stop, false))
                    .collect(),
            };
            Worded {
                text,
                links,
                page: None,
            }
        })
        .collect()
}

/// Whether Markdown's rows end in a table's or code's box, which keeps a row of air under it
/// as words would: its foot stood 12 px over the buttons under it.
fn ends_in_a_box(rows: &[Worded]) -> bool {
    (rows.last().and_then(|row| row.page.as_deref())).is_some_and(|page| page.boxed())
}

/// `words` laid out as a page lays out Markdown, `width` columns wide at `size` (`card_page`):
/// a table in its columns, a heading, a list, code. An agent answers in Markdown, and a card
/// showed its table as rows of pipes. Words with nothing a page shows otherwise are broken into
/// rows as `worded` breaks them.
fn paged(
    words: &str,
    width: f32,
    size: u8,
    (measure, markdown): (&dyn Measure, &dyn Markdown),
) -> Vec<Worded> {
    if !markdown.is_markdown(words) {
        return worded(words, width, size, measure);
    }
    (markdown.lay_out(words, width, size, measure).into_iter())
        .map(|row| Worded {
            text: row.letters(),
            links: Vec::new(),
            page: Some(row),
        })
        .collect()
}

/// One row of the panel.
enum Line {
    /// The order the comments are listed in, which a press changes, and how many comments
    /// agents say they addressed, which a button at its end resolves.
    Sort(usize),
    /// Nothing open; true when there are resolved comments to show.
    Empty(bool),
    /// Under it, how a comment is made, a row of it. It has rows of its own, as many as a
    /// narrow pane breaks it into: the button that shows the resolved comments comes next,
    /// or their cards.
    EmptyHint(String),
    /// What to do about comments that aren't saved, in the colour of what went wrong.
    Unsaved(String),
    /// How many suggestions the document holds, which of them the caret is in, and whether
    /// Accept All, Reject All and Next fit beside the words; when they don't they come next.
    Suggestions(usize, Option<usize>, bool),
    /// Those three on a row of their own.
    Settle,
    /// The button that asks the agent to check the review, after how many comments are the
    /// reviewer's and how many the agent's, and how many files they're on when the list
    /// covers every file. With a kind's pill pressed, that kind and how many of it are open,
    /// which the head says in place of the others: it said "3 of yours · 1 suggested" over the
    /// one card listed.
    Check(usize, usize, usize, Option<(&'static str, usize)>),
    /// Under Check My Review: the button that sends the comments no agent has had, how many.
    Deliver(usize),
    /// The heading over a file's comments, when the list covers every file: a comment on it
    /// for a click to open it by, none for a terminal's output, then its name and how many.
    File(Option<u32>, String, usize),
    /// How many comments of each kind there are, so what's not covered stands out. A narrow
    /// panel takes more than one row.
    Coverage(Vec<(&'static str, usize)>),
    /// At the top of a card: who wrote it, and its kind. True for an agent's suggestion.
    /// And, for a plan's comment on words its next version changed or dropped, a pill saying
    /// so, when it fits beside them.
    Header(u32, String, bool, Option<(String, Words)>),
    /// That pill on a row of its own, under a header too wide to share with it.
    Pill(u32, String, Words),
    /// Keep and Dismiss, under a suggestion.
    Choices(u32),
    /// Resolve and Not Done, on a comment an agent says it addressed.
    Addressed(u32),
    /// Accept Rewrite, Apply as Suggestion and Not This, under a rewrite still to be decided:
    /// which row of them, as many as a narrow card breaks them into, and whether its file takes
    /// suggestions, as a notebook doesn't yet.
    Rewrite(u32, usize, bool),
    /// What a comment is about, and what became of those words in a plan's next version.
    Quote(u32, String, Words),
    /// A row of how those words changed since: each word or space, with whether it went (-1),
    /// stayed (0) or came (1).
    Diff(u32, Vec<(i8, String)>),
    Text(u32, Worded),
    /// Opens an answer, under a line across the card: its verdict if it gives one, and who
    /// wrote it.
    Answer(u32, Option<String>, String, usize, bool),
    /// A row of an answer, on the card's column. It stood in a box whose words were 10 px from
    /// its edge where the card's are 24 from its own.
    Reply(u32, Worded),
    /// A row of the words an agent's rewrite puts in place of the comment's, in a box of their
    /// own, `BOX_PADDING` round them.
    Proposed(u32, Worded),
    Status(String),
    /// A row of what's being written, where the caret is on it, in bytes, when it is, what's
    /// selected of it, and where it starts in what's written.
    Input(String, Option<usize>, Option<(usize, usize)>, usize),
    /// Between what's being written and the tools under it, in their box: the words stand
    /// a little down into it and the tools a little up, so neither is on the box's lines.
    Pad,
    /// Under what's being written: the emoji most reached for, the button for the rest, and
    /// the one that adds a picture.
    Tools,
    /// A row of a picture standing on a card: the comment it's on and which of its pictures,
    /// the word that names it, and which of the picture's rows this is.
    Picture {
        thread: u32,
        which: usize,
        name: String,
        row: usize,
    },
    /// The emoji whose names start as the one being typed after a colon does, each with its
    /// name, in place of the hint.
    Suggest(Vec<(&'static str, &'static str)>),
    Hint,
    /// Under the hint, while a comment of the reviewer's own is made or changed: the kinds, a
    /// chip each, to pick its kind by. As many to a row as fit.
    Kinds(Vec<&'static str>),
    /// Under what's being written: the button that sends it, named for what it does, and
    /// Cancel. Carry the card id and how many rows of that card follow the
    /// buttons, since editing an earlier reply leaves later replies below it.
    Send(u32, &'static str, usize),
    /// Reopen, under a resolved comment.
    Reopen(u32),
    /// The button that shows the resolved comments, how many there are, and whether they show.
    Resolved(usize, bool),
    /// Over a remote doc's comments: how many of the reviewer's are posted and how many are
    /// drafts, and how many are someone else's.
    /// Each row as it's written, with the others' count at its right end, or alone on the last
    /// where the two don't fit side by side.
    RemoteHead(String, Option<String>),
    /// A row of a card's buttons, by whose it is and where it stands: which row, the last ending
    /// the card.
    Deck(u32, Deck, usize),
    /// Over what Validate said of a comment, or Polish's words for it: its chip, and then the
    /// kind of comment and who said it, or who made the words and how many there are.
    BoxHead(u32, Boxed, String),
    /// A row of why, or of the words, in its box.
    BoxRow(u32, String),
    /// Dismiss under what Validate said, Use This and Keep Mine under Polish's words.
    BoxChoice(u32, Boxed, Option<usize>),
    /// Under one of the reviewer's replies on a remote doc: Post Reply and Copy, Retry where
    /// it failed, by the reply's place.
    /// Under the reviewer's reply: its buttons, by where it stands; none for one that stays
    /// here.
    /// Which row of them is last: they flow as a card's do.
    ReplyPost(u32, usize, Option<PostState>, usize),
    /// A row of why a post failed, small and in the error's colour.
    Failure(String),
    /// On a short card of a remote doc's comment, whose replies aren't on it: how many it has,
    /// and in the error's colour what became of the reviewer's own that isn't on the doc for
    /// sure. A press opens the card.
    Replies(u32, String, String),
    /// At the top of the pane: Validate All, Polish All and Post All Drafts, those that have
    /// something to do.
    Bulk(Vec<&'static str>),
    /// While one of them goes: how far it's got, "Validating 3 of 7", and Stop till it's
    /// pressed.
    BulkRun(String, bool),
    /// At the very top: what the last action did, and Undo.
    Undone(String),
    /// Over that, while the comments' file isn't theirs to write: what's asked, and its button.
    Choose(&'static str, &'static str),
    Gap,
}

/// What became of a plan comment's words in a later version of the plan.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Words {
    Here,
    /// Reworded: on a quiet bar, as they were said about.
    Changed,
    /// Dropped: on a quiet bar and struck through.
    Removed,
    /// Only for a pill's colour: an agent says it did what the comment asks.
    Addressed,
    /// Only for a pill's colour, on a remote doc: the reviewer's comment is on the doc, is
    /// still a draft or posting, or failed to post.
    Posted,
    Unposted,
    Failed,
}

/// Why a comment or a reply isn't known to be on its doc, as its card says it: a post that
/// failed, or one whose end nobody here can know.
fn unposted_why(remote: Option<&cellix_wire::review::threads::Remote>) -> Option<String> {
    use cellix_wire::review::threads::Sent;
    let remote = remote?;
    match &remote.state {
        Sent::Failed { why } => Some(format!("Couldn't post it: {why}")),
        Sent::Posting if remote.doubted => {
            Some("Look in the document first: Retry could post it twice.".to_string())
        }
        _ => None,
    }
}

/// What a remote comment's pill says of where it stands, by the time `now`.
fn remote_pill(thread: &Thread, now: u64) -> Option<(String, Words)> {
    use cellix_wire::review::threads::Sent;
    let remote = thread
        .remote
        .as_ref()
        .filter(|_| thread.author.is_empty())?;
    Some(match &remote.state {
        Sent::Draft => ("Draft, not posted yet".to_string(), Words::Unposted),
        Sent::Posting if remote.doubted => (MAYBE_POSTED.to_string(), Words::Failed),
        Sent::Posting => ("Posting\u{2026}".to_string(), Words::Unposted),
        Sent::Failed { .. } => ("Not posted".to_string(), Words::Failed),
        Sent::Posted { at } => {
            let ago = age(*at, now).map_or_else(String::new, |ago| match ago.as_str() {
                "now" => " just now".to_string(),
                ago => format!(" {ago} ago"),
            });
            (format!("Posted{ago}"), Words::Posted)
        }
    })
}

/// The pills at a card's top: where a remote comment stands, that an agent says it
/// addressed it, and what became of its words. The first stands beside who wrote it where it
/// fits, the rest under it.
fn pills_of(thread: &Thread, now: u64) -> Vec<(String, Words)> {
    let mut pills = Vec::new();
    pills.extend(remote_pill(thread, now));
    if let Some(by) = thread.addressed_by() {
        pills.push((format!("Addressed by {by}"), Words::Addressed));
    }
    let (words, pill) = words_of(thread);
    pills.extend(pill.map(|pill| (pill, words)));
    pills
}

/// The pill on a comment whose words changed or went: in a plan's later version, or in the
/// file since it was made. The card still quotes the words it was made on.
fn words_of(thread: &Thread) -> (Words, Option<String>) {
    match thread.earlier.map(|v| v + 1) {
        Some(version) if thread.reworded => (
            Words::Changed,
            Some(format!("Changed in version {version} \u{203a}")),
        ),
        Some(version) => (
            Words::Removed,
            Some(format!("Removed in version {version} \u{203a}")),
        ),
        None if thread.gone => (Words::Removed, Some(WORDS_GONE.to_string())),
        None if !thread.now.is_empty() => {
            (Words::Changed, Some(format!("{CHANGED_SINCE} \u{203a}")))
        }
        None => (Words::Here, None),
    }
}

/// What a short card's row of buttons says while the pointer isn't on it: how many answers
/// it has and what it waits on. None with nothing to say, and then its buttons stand.
fn short_note(line: &Line, threads: &[&Thread], agent: &str, view: View) -> Option<String> {
    let (Line::Deck(id, Deck::Local(..), _) | Line::Choices(id) | Line::Addressed(id)) = line
    else {
        return None;
    };
    let thread = threads.iter().find(|t| t.id == *id)?;
    let mut said = Vec::new();
    if !thread.replies.is_empty() {
        said.push(replies_note(thread.replies.len()));
    }
    let asked = thread.suggested_by.is_empty() || thread.replies.iter().any(|r| r.author == YOU);
    let waiting = asked && !thread.resolved && thread.waiting_answer();
    let unsent = view.unsent.is_some_and(|unsent| unsent.has(*id));
    if waiting && (thread.waiting() || unsent) {
        said.push("Not sent yet".to_string());
    } else if waiting && thread.all_told() {
        said.push(format!("Waiting for {agent}\u{2026}"));
    }
    (!said.is_empty()).then(|| said.join(" \u{b7} "))
}

/// Ends what a short card says of its replies, as "Changed in version 2 \u{203a}" ends: a press
/// opens them. Without it Reply is the nearest thing to press, and a reply that may be on the
/// doc already would be written again.
const OPENS: &str = " \u{203a}";

/// What a short card on a remote doc says of its replies: how many, and which of the reviewer's
/// own may have been posted or weren't, on one row where that fits the card's `width`, `OPENS`
/// at the last one's end. Its buttons stand under it always, so it can't take their place as a
/// local card's note does.
fn short_replies(thread: &Thread, width: f32, measure: &dyn Measure) -> Vec<Line> {
    use cellix_wire::review::threads::Sent;
    if thread.replies.is_empty() {
        return Vec::new();
    }
    let own = thread.replies.iter().filter(|r| r.author == YOU);
    let sent: Vec<_> = own.filter_map(|r| r.remote.as_ref()).collect();
    let doubted = (sent.iter())
        .filter(|r| r.doubted && r.state == Sent::Posting)
        .count();
    let failed = (sent.iter())
        .filter(|r| matches!(r.state, Sent::Failed { .. }))
        .count();
    let whose = |count: usize| match sent.len() {
        1 => "yours".to_string(),
        _ => format!("{count} of yours"),
    };
    let mut warned = Vec::new();
    if doubted > 0 {
        warned.push(format!("{} may have been posted", whose(doubted)));
    }
    if failed > 0 {
        let were = if failed == 1 { "wasn't" } else { "weren't" };
        warned.push(format!("{} {were} posted", whose(failed)));
    }
    let count = replies_note(thread.replies.len());
    let warned = warned.join(" \u{b7} ");
    if warned.is_empty() {
        return vec![Line::Replies(thread.id, count + OPENS, warned)];
    }
    let before = format!("{count} \u{b7} ");
    let warned_whole = format!("{warned}{OPENS}");
    // Measured as they're drawn, small and one after the other, against the card's own width:
    // against the width small words wrap by, which is wider, the mark was past what's drawn
    // (codex-review).
    if measure.width(&before, small()) + measure.width(&warned_whole, small()) <= width {
        return vec![Line::Replies(thread.id, before, warned_whole)];
    }
    // Room is kept for the mark, so it never stands on a row of its own.
    let room = width - measure.width(OPENS, small());
    let mut rows = wrap_in(&warned, room, small(), measure);
    if let Some(last) = rows.last_mut() {
        last.push_str(OPENS);
    }
    std::iter::once((count, String::new()))
        .chain(rows.into_iter().map(|row| (String::new(), row)))
        .map(|(count, warned)| Line::Replies(thread.id, count, warned))
        .collect()
}

/// How many rows of its words a short card shows.
const SHORT_ROWS: usize = 2;

/// Whether a comment's card is short: in a narrow pane, while it isn't lit and nothing's
/// being written on it.
fn is_short(id: u32, draft: Option<&Draft>, view: View) -> bool {
    view.compact && view.lit != Some(id) && draft.is_none_or(|d| d.thread != Some(id))
}

/// How a short card says how many answers it has.
fn replies_note(count: usize) -> String {
    match count {
        1 => "1 reply".to_string(),
        n => format!("{n} replies"),
    }
}

/// How far a quote's words stand in from a card's text, past its bar.
const QUOTE_IN: f32 = 0.8;

/// Breaks a word diff into rows no wider than `width`, at its spaces, measured as the
/// quote's small words are.
fn diff_rows(
    changes: Vec<(i8, String)>,
    width: f32,
    measure: &dyn Measure,
) -> Vec<Vec<(i8, String)>> {
    let mut rows = vec![Vec::new()];
    let mut wide = 0.0;
    for (kind, piece) in changes {
        let blank = piece.trim().is_empty();
        let piece_wide = measure.width(&piece, small());
        let row = rows.last_mut().expect("a row");
        if blank && row.is_empty() {
            continue;
        }
        if !blank && !row.is_empty() && wide + piece_wide > width {
            rows.push(Vec::new());
            wide = 0.0;
        }
        rows.last_mut().expect("a row").push((kind, piece));
        wide += piece_wide;
    }
    rows.retain(|row| !row.is_empty());
    rows
}

/// What a card's pill says when the words it was made on read differently now, or went.
pub const CHANGED_SINCE: &str = "Changed since your comment";
pub const WORDS_GONE: &str = "Words gone";

/// A pill's colour: the removed colour for words that are gone, as a diff's removed lines
/// are, a quiet one for words only reworded. Gone words were in the colour of what needs you,
/// which said something else.
fn pill_tone(words: Words, theme: &Theme) -> cellix_render::Rgb {
    match words {
        Words::Changed | Words::Unposted => theme.gutter.fg,
        Words::Addressed | Words::Posted => theme.git_added,
        Words::Removed | Words::Here | Words::Failed => theme.error,
    }
}

/// Room between a header's words and a pill beside them, about 9 px.
const PILL_AIR: f32 = 1.0;

/// A comment or reply being written, in place, so what it's about stays in view.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Draft {
    /// The thread it answers. None starts a new one.
    pub thread: Option<u32>,
    pub file: String,
    pub line: usize,
    pub quote: String,
    /// Which copy of the quote it's on, and how many there were when it was made, so the
    /// copy it means survives a document writing the words more than once.
    pub copy: (usize, usize),
    /// The version and words around the quote when it was made, so a post never guesses a
    /// copy in a document that moved.
    pub basis: Option<cellix_wire::review::threads::Basis>,
    /// All that was selected, when it ran past the quote's one line.
    pub selection: String,
    /// What's written, with its caret or selection.
    pub text: TextBox,
    /// Goes straight to the agent when it's done.
    pub ask: bool,
    /// It's about code, so it also goes with the review.
    pub code: bool,
    /// Terminal output or a problem it's about, for the thread it becomes.
    pub about: Option<About>,
    /// It's the comment of `thread` being changed, in place of its text, not a reply to it.
    pub editing: bool,
    /// With `editing`, the reply of `thread` being changed, by its place among them, in place
    /// of the comment itself.
    pub reply: Option<usize>,
    /// The kind picked for it from the chips under it, empty for none: a comment of the
    /// reviewer's own being made or changed has them, a reply doesn't.
    pub kind: String,
}

const NEW_DRAFT: u32 = 0;

/// What a comment is about, with a stand-in for a blank line. Math reads without its
/// dollar signs, as it does on the page.
/// What a card says it's about: a problem as the checker said it, else the words quoted.
fn shown_quote(quote: &str, line: usize, about: Option<&About>) -> String {
    match about {
        Some(About::Problem { message }) => message.clone(),
        _ => quote_of(quote, line),
    }
}

fn quote_of(quote: &str, line: usize) -> String {
    if quote.is_empty() {
        format!("Line {line}")
    } else {
        // Words over several lines read as one run, as the page shows them.
        let flat: Vec<&str> = quote.split_whitespace().collect();
        flat.join(" ").replace('$', "")
    }
}

/// The first letter raised, so an answer reads as a sentence once its verdict is taken off.
fn sentence(text: &str) -> String {
    // A link or a file's name is spelled as it is.
    if link_spans(text)
        .first()
        .is_some_and(|(start, _)| *start == 0)
    {
        return text.to_string();
    }
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

fn small() -> Font {
    Font {
        size: SMALL,
        ..Font::default()
    }
}

/// The same, bold: someone's name on a remote doc's card.
fn small_bold() -> Font {
    Font {
        bold: true,
        ..small()
    }
}

/// A coverage pill's width, its text's and the room either side of it.
fn pill_width(text: &str, measure: &dyn Measure) -> f32 {
    measure.width(text, small()) + PILL_ROOM * 2.0
}

/// A kind's pill in the strip over the list: its kind and count, and when it's the kind listed
/// alone, the × that says a press lists them all again.
fn coverage_width(kind: &str, count: usize, picked: bool, measure: &dyn Measure) -> f32 {
    let words = pill_width(&format!("{kind} {count}"), measure);
    match (picked, measure.in_cells()) {
        (false, _) => words,
        // " ×" after its count.
        (true, true) => words + 2.0,
        (true, false) => words + CLEAR_ROOM,
    }
}

/// Columns a picked kind's pill keeps after its count for its ×: half a column of air, then
/// the ×'s strokes, the pill's own room after them.
const CLEAR_ROOM: f32 = 1.0;
/// How tall the square the × is drawn in is, in rows: its strokes take 11 of its 24.
const CLEAR_ICON: f32 = 0.5;

/// Columns either side of a pill's words, and between two pills.
const PILL_ROOM: f32 = 1.0;
const PILL_GAP: f32 = 1.0;
/// Where a pill starts in its row and how tall it is, in rows: three quarters of a row,
/// with a tail 2 px inside its foot and a capital 3 px under its top. At two thirds, words
/// of 11 pt stood on its outline.
const PILL: (f32, f32) = (0.12, 0.76);
/// How far a verdict's word and the name after it are dropped in their row, with its chip.
const VERDICT_DROP: f32 = 0.05;
/// How far a card's buttons are dropped in their row, in rows, so they stand half a row
/// under the words above them: 13 px was the tightest words-to-button gap left.
const ACTIONS_DROP: f32 = 0.14;
/// How far into the row under theirs they reach, dropped, in rows: nothing where a taller
/// row has air enough under them.
fn actions_foot(measure: &dyn Measure) -> f32 {
    if measure.in_cells() {
        return 0.0;
    }
    let (_, foot) = cellix_render::button_in_row(1.0, 1.0 / measure.row_air());
    let drop = cellix_render::units(ACTIONS_DROP) as f32 / cellix_render::UNIT as f32;
    (foot + drop - 1.0).max(0.0)
}

/// How far right of their cells a card's buttons are painted, in columns: two and more where
/// a cell is 8 px and less.
fn actions_nudge(area: Rect, view: View, measure: &dyn Measure) -> f32 {
    across(area, view, measure).text - f32::from(area.x + SIDE + 1)
}

/// Whether column `x` is on a button laid out in `cells` from column `at` and painted `nudge`
/// right of them. Drawn, pointed at and pressed by this one place: by its cells, the right
/// edge of one was nothing's, or the next one's.
fn on_button(x: f32, (cells, at): (&str, u16), nudge: f32) -> bool {
    let start = f32::from(at) + nudge;
    x >= start && x < start + cells.chars().count() as f32
}

/// How far Check My Review and Send, lifted, reach into the row over theirs, in rows.
fn lifted_top(measure: &dyn Measure) -> f32 {
    if measure.in_cells() {
        return 0.0;
    }
    let (top, _) = cellix_render::button_in_row(1.0, 1.0 / measure.row_air());
    (CHECK_LIFT - top).max(0.0)
}

/// Whether a row is of a card's buttons, `ACTIONS_DROP` down its row; a box's stand with the
/// box's words, further down.
fn is_dropped(line: &Line) -> bool {
    matches!(
        line,
        Line::Deck(..)
            | Line::Choices(_)
            | Line::Addressed(_)
            | Line::Reopen(_)
            | Line::Send(..)
            | Line::Rewrite(..)
            | Line::ReplyPost(..)
    )
}
/// `BOX_PADDING` in columns: how far a rewrite's words stand in from its box's edge. On cells,
/// where there's no box, nothing.
fn box_padding(measure: &dyn Measure) -> f32 {
    crate::measures::columns(crate::measures::BOX_PADDING, measure).unwrap_or(0.0)
}

/// How far a rewrite's box, its words and the answer over them are lifted in their rows, in
/// rows, so the box's foot is `BOX_PADDING` over the buttons under it, which stand as every
/// card's do: its words' tails `BOX_PADDING` over its foot ran it to 4 px into the buttons'
/// row. Its buttons were lifted instead, 10 px under the box and 23 over the comment's own.
fn rewrite_lift(measure: &dyn Measure) -> f32 {
    let (Some(tails), Some((_, row))) = (small_tails(measure), measure.cell_pixels()) else {
        return 0.0;
    };
    let row = row as f32;
    let line = row / measure.row_air().max(1.0);
    let (top, _) = cellix_render::button_in_row(row, line);
    let padding = crate::measures::BOX_PADDING;
    let lift = padding * 2.0 + tails - row - top - ACTIONS_DROP * row;
    (lift / row).max(0.0)
}

/// Pixels of air the line over an answer keeps from the words over it and from the answer's
/// own: 16, as a box keeps round its words. Over a rewrite it stood 12 px under the comment's
/// tails and 10 over "Claude suggests a rewrite" (0.11.0's release review, B5).
const ANSWER_AIR: f32 = 16.0;
/// How much higher the ink of an answer's own words stands than the interface's measures for
/// words (`words_in_row`), scaled to their 85 per cent, put it, in lines: its tallest letters'
/// tops and its tails' feet, 2 px and 1 px of a line of 36 in the tour's pictures.
const SMALL_INK_RISE: (f32, f32) = (0.055, 0.03);

/// How far the line over an answer and the answer's own words, its verdict and who wrote it,
/// are lifted in their row, in rows, as (the line, the words): the words as little as keeps
/// `LINE_AIR` and a pixel to spare between their tails and a rewrite's box under them, where
/// `rewrite_lift` puts it (paint moves by whole units, under a pixel each), and the line
/// `ANSWER_AIR` over their tallest letters. The words over the line go up as far again
/// (`over_answer_lift`), which is where the room comes from: the card is whole rows. None
/// where a row hasn't that room, on the terminal's line or on cells: there the answer's words
/// go up with a rewrite's box, as they did.
fn answer_lifts(measure: &dyn Measure) -> Option<(f32, f32)> {
    let (Some((caps, _)), Some(tails), Some((_, row))) = (
        crate::measures::words_in_row(measure),
        small_tails(measure),
        measure.cell_pixels(),
    ) else {
        return None;
    };
    if !crate::measures::roomy(measure) {
        return None;
    }
    let row = row as f32;
    let line = row / measure.row_air().max(1.0);
    let middle = row / 2.0;
    let drop = VERDICT_DROP * row;
    let small_caps =
        middle + (caps - middle) * f32::from(SMALL) / 100.0 + drop - SMALL_INK_RISE.0 * line;
    let tails = tails + drop - SMALL_INK_RISE.1 * line;
    let box_top = row + caps - crate::measures::BOX_PADDING - rewrite_lift(measure) * row;
    let words = (crate::measures::LINE_AIR + 1.0 - (box_top - tails)).max(0.0);
    let rule = words - (small_caps - crate::measures::line_pixels(measure) - ANSWER_AIR);
    Some((rule / row, words / row))
}

/// How far the rows of words standing straight over an answer's line, a comment's or an
/// earlier answer's set at `size` per cent, are lifted in their rows, in rows, so the line
/// (`answer_lifts`) stands `ANSWER_AIR` under their tails. Nothing on cells.
fn over_answer_lift(size: u8, measure: &dyn Measure) -> f32 {
    let (Some((_, tails)), Some((_, row))) = (
        crate::measures::words_in_row(measure),
        measure.cell_pixels(),
    ) else {
        return 0.0;
    };
    let row = row as f32;
    let middle = row / 2.0;
    let tails = middle + (tails - middle) * f32::from(size) / 100.0;
    let Some((line, _)) = answer_lifts(measure) else {
        return 0.0;
    };
    ((line * row + ANSWER_AIR - row + tails) / row).max(0.0)
}

/// Whether the row at `index` is one of a run of a card's comment or an answer's rows that
/// stands straight over the line of an answer to it.
fn over_answer(all: &[Line], index: usize) -> bool {
    let id = match &all[index] {
        Line::Text(id, _) | Line::Reply(id, _) => *id,
        _ => return false,
    };
    let same = |line: &Line| matches!(line, Line::Text(of, _) | Line::Reply(of, _) if *of == id);
    let next = all[index..].iter().find(|line| !same(line));
    matches!(next, Some(Line::Answer(of, ..)) if *of == id)
}

/// How far a short card's note is dropped in the row its buttons stand in while it's
/// pointed at, in rows: its words' tails to the buttons' foot, so the card's foot is as far
/// under either.
fn note_drop(measure: &dyn Measure) -> f32 {
    let (Some(tails), Some((_, row))) = (small_tails(measure), measure.cell_pixels()) else {
        return 0.0;
    };
    let row = row as f32;
    let line = row / measure.row_air().max(1.0);
    let (_, foot) = cellix_render::button_in_row(row, line);
    ((foot + ACTIONS_DROP * row - tails) / row).max(0.0)
}

/// Where the tails of words set small, as a note's and an answer's are, end in their row, in
/// pixels: nearer the row's middle than the interface's words' by as much as they're smaller.
/// Taken as the others', a rewrite's box had 19 px under its words where it had 16 over them.
fn small_tails(measure: &dyn Measure) -> Option<f32> {
    let (_, tails) = crate::measures::words_in_row(measure)?;
    let (_, row) = measure.cell_pixels()?;
    let middle = row as f32 / 2.0;
    Some(middle + (tails - middle) * f32::from(SMALL) / 100.0)
}

/// The "⋯" that opens a menu of Edit and Delete: a plain mark, its cells washed while pointed
/// at as a plain-word button's are, and on cells the letter.
fn draw_more(
    grid: &mut Grid,
    (x, y): (u16, u16),
    cells: &str,
    (fill, style): (cellix_render::Rgb, Style),
    measure: &dyn Measure,
) {
    if measure.in_cells() {
        grid.button(x, y, cells, MORE, fill, style);
        return;
    }
    grid.button(x, y, cells, "", fill, style);
    let wide = cells.chars().count() as f32;
    let side = icon_columns(MORE_MARK, measure);
    let left = f32::from(x) + (wide - side) / 2.0;
    let top = f32::from(y) + (1.0 - MORE_MARK) / 2.0;
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(left, top, side, MORE_MARK),
        icon: Icon::More,
        color: style.fg,
    });
}

/// A pill outlined in `tone`, its words in it, starting at `x`.
fn draw_pill(
    grid: &mut Grid,
    x: f32,
    y: u16,
    text: &str,
    (right, inner, tone): (u16, Style, cellix_render::Rgb),
    measure: &dyn Measure,
) {
    let width = pill_width(text, measure);
    let bounds = Bounds::cells(x, y as f32 + PILL.0, width, PILL.1);
    grid.panel(bounds, 34, None, Some(tone));
    let tag = Style { fg: tone, ..inner };
    let at = x + PILL_ROOM;
    grid.label_at(at, at.floor() as u16, y, text, tag, right, SMALL);
}

/// The × in a picked kind's pill, its strokes starting half a column after the count that
/// ends at `ends`, in the middle of its row; on cells, a "×" a cell after the count.
fn draw_clear(
    grid: &mut Grid,
    (ends, cell, y): (f32, u16, u16),
    (icon, color): (Icon, cellix_render::Rgb),
    style: Style,
    measure: &dyn Measure,
) {
    let painted = Style {
        painted: true,
        fg: color,
        ..style
    };
    grid.put_str(cell, y, "\u{d7}", painted, cell + 1);
    if measure.in_cells() {
        return;
    }
    // The square's side in columns, as the painter sizes an icon by the words' line; its
    // strokes start 6.5 of its 24 in.
    let line = measure.cell_pixels().map_or(2.0, |(wide, tall)| {
        tall as f32 / measure.row_air().max(1.0) / wide.max(1) as f32
    });
    let side = CLEAR_ICON * line;
    let left = ends + CLEAR_ROOM / 2.0 - side * 6.5 / 24.0;
    let top = f32::from(y) + (1.0 - CLEAR_ICON) / 2.0;
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(left, top, side, CLEAR_ICON),
        icon,
        color,
    });
}

/// `a` over `b`, `amount` of the way.
fn mix(a: cellix_render::Rgb, b: cellix_render::Rgb, amount: f32) -> cellix_render::Rgb {
    let channel = |a: u8, b: u8| (a as f32 * amount + b as f32 * (1.0 - amount)).round() as u8;
    cellix_render::Rgb(channel(a.0, b.0), channel(a.1, b.1), channel(a.2, b.2))
}

/// Breaks what's being written into rows where `wrap` does, as byte ranges of it: at spaces,
/// and inside a word wider than a row. Spaces stay where they were typed, at the end of a row,
/// so a space moves the caret.
pub fn wrap_spans(text: &str, width: f32, measure: &dyn Measure) -> Vec<(usize, usize)> {
    let font = Font::default();
    let mut rows = Vec::new();
    let mut start = 0;
    for paragraph in text.split('\n') {
        // Measured once, as `wrap` does, and broken by the same rule.
        let advances = measure.advances(paragraph, font);
        let chars: Vec<char> = paragraph.chars().collect();
        let bytes: Vec<usize> = paragraph.char_indices().map(|(at, _)| at).collect();
        let mut row = start;
        for at in row_breaks(&chars, &advances, width) {
            let cut = start + bytes.get(at).copied().unwrap_or(paragraph.len());
            rows.push((row, cut));
            row = cut;
        }
        let end = start + paragraph.len();
        rows.push((row, end));
        start = end + 1;
    }
    rows
}

impl Draft {
    /// A new discussion. The document owner fills in its occurrence and
    /// context from the exact version the reviewer selected.
    pub fn on_file(file: String, line: usize, quote: String) -> Self {
        Self {
            thread: None,
            file,
            line,
            copy: (0, 0),
            basis: None,
            selection: if quote.contains('\n') {
                quote.clone()
            } else {
                String::new()
            },
            quote,
            text: TextBox::default(),
            ask: false,
            code: false,
            about: None,
            editing: false,
            reply: None,
            kind: String::new(),
        }
    }

    /// Keep a detached reply on the original passage, even if a different
    /// thread now has its old number.
    pub fn use_anchor(&mut self, thread: &Thread) {
        self.file.clone_from(&thread.file);
        self.line = thread.line;
        self.quote.clone_from(&thread.quote);
        self.selection.clone_from(&thread.selection);
        self.copy = thread.copy;
        self.basis.clone_from(&thread.basis);
        self.about.clone_from(&thread.about);
    }

    /// A reply, or a revision of the reviewer's own words on this card.
    pub fn on_card(thread: &Thread, mode: cellix_wire::comments::Write) -> Option<Self> {
        use cellix_wire::comments::Write;
        let (reply, words) = match mode {
            Write::Reply if !thread.resolved => (None, String::new()),
            Write::Edit if thread.by() == YOU && thread.suggested_by.is_empty() => {
                (None, thread.text.clone())
            }
            Write::EditReply(index) => {
                let n = index as usize;
                let reply = thread.replies.get(n).filter(|r| r.author == YOU)?;
                (Some(n), reply.text.clone())
            }
            _ => return None,
        };
        Some(Self {
            thread: Some(thread.id),
            file: String::new(),
            line: 0,
            quote: String::new(),
            copy: (0, 0),
            basis: None,
            selection: String::new(),
            text: TextBox::new(words),
            ask: false,
            code: false,
            about: None,
            editing: mode != Write::Reply,
            reply,
            kind: thread.kind.clone(),
        })
    }
}

/// On a remote doc what's written is kept here as a draft, which its own Post sends later.
/// The label describes what submitting the draft will do.
fn send_label(draft: &Draft, remote: bool) -> &'static str {
    match (draft.thread, draft.editing, draft.ask) {
        (Some(_), true, _) => "Save",
        (_, false, _) if remote => SAVE_DRAFT,
        (Some(_), false, _) => "Reply",
        (None, _, true) => ASK,
        (None, _, false) => "Comment",
    }
}

const SAVE_DRAFT: &str = "Save Draft";

/// Where Polish's box stands from its first row's top, and past its buttons' row's foot, in
/// rows, its rows being `POLISH_DROP` down theirs: 15 px under the draft's last words and
/// 8 px round what's in it.
const POLISH_BOX: (f32, f32) = (0.4, 0.07);
/// How far Polish's rows stand down theirs, so its box has air over it.
const POLISH_DROP: f32 = 0.5;

/// How wide a row of small words may be, in the columns words of the usual size are
/// measured in: small words wrapped by the usual size's width stopped a fifth short.
fn small_width(width: f32, measure: &dyn Measure) -> f32 {
    if measure.in_cells() {
        width
    } else {
        width * 100.0 / f32::from(SMALL)
    }
}
/// How far its words and buttons stand in from its edge, in columns.
const POLISH_IN: f32 = 1.0;

/// A box's buttons, inside it, `POLISH_IN` in from the card's buttons: Use This and Keep Mine
/// under Polish's words, Dismiss under what Validate said.
fn box_row(area: Rect, boxed: Boxed, measure: &dyn Measure) -> Vec<(&'static str, String, u16)> {
    let shift = POLISH_IN as u16;
    row_of(area, boxed.choices(), measure)
        .into_iter()
        .map(|(label, cells, x)| (label, cells, x + shift))
        .collect()
}

const CANCEL: &str = "Cancel";

fn draft_lines(draft: &Draft, view: View, width: f32, measure: &dyn Measure, out: &mut Vec<Line>) {
    // Inside its box, which stands on the card's columns with the box's padding inside it.
    let inside = width - field_pad(measure) * 2.0;
    let spans = wrap_spans(&draft.text, inside, measure);
    let caret = draft.text.caret();
    let selected = draft.text.selection();
    // At a row's end and the next one's start, it's at the start of the next.
    let on = spans
        .iter()
        .rposition(|(start, end)| *start <= caret && caret <= *end);
    for (index, (start, end)) in spans.into_iter().enumerate() {
        let at = (on == Some(index)).then(|| caret - start);
        let on_row = selected
            .map(|(a, b)| (a.clamp(start, end) - start, b.clamp(start, end) - start))
            .filter(|(a, b)| a < b);
        out.push(Line::Input(
            draft.text[start..end].to_string(),
            at,
            on_row,
            start,
        ));
    }
    // The pictures it names so far, so what's being sent is in view.
    let named: Vec<String> = picture_spans(&draft.text)
        .into_iter()
        .map(|(start, end)| draft.text[start..end].to_string())
        .collect();
    picture_lines(DRAFT_PICTURE, &named, &mut 0, (view, inside), out);
    out.push(Line::Pad);
    out.push(Line::Tools);
    let found = suggested(draft, view);
    let hint = found.is_empty() || view.draft_hint.is_some() || view.detached;
    if !found.is_empty() {
        out.push(Line::Suggest(found));
    }
    if hint {
        out.push(Line::Hint);
    }
    // Its kind, picked rather than typed, for a comment and not for a reply.
    if draft.thread.is_none() || (draft.editing && draft.reply.is_none()) {
        let mut row = Vec::new();
        let mut used = 0.0;
        for kind in KINDS {
            let chip = pill_width(kind, measure) + PILL_GAP;
            if used + chip > width + PILL_GAP && !row.is_empty() {
                out.push(Line::Kinds(std::mem::take(&mut row)));
                used = 0.0;
            }
            row.push(kind);
            used += chip;
        }
        out.push(Line::Kinds(row));
    }
}

/// Columns between the composer box's edge and the words in it, where it's painted: a column,
/// as a field's are. On cells there's no box, and its words are on the card's column.
fn field_pad(measure: &dyn Measure) -> f32 {
    if measure.in_cells() { 0.0 } else { 1.0 }
}

/// Where the cards stand across the pane, and where what they hold starts and ends, in
/// columns with their fractions.
#[derive(Clone, Copy, Debug)]
struct Across {
    /// A card's edges: at the pane's text edge, where every view in the pane starts its words,
    /// and as far from the sheet's edge on its right. Cards stood a column from the pane's
    /// edge, so the docked Comments started at x27 where the Agents list started at x45.
    left: f32,
    right: f32,
    /// Where a card's words start, and where what stands at its right end ends: `CARD_INSET`
    /// inside its edges.
    text: f32,
    end: f32,
}

fn across(area: Rect, view: View, measure: &dyn Measure) -> Across {
    let left = f32::from(area.x + SIDE);
    let air = left - (f32::from(area.x) + view.edge);
    let right = f32::from(area.right()) - air;
    let inset = crate::measures::card_inset(measure);
    Across {
        left,
        right,
        text: left + inset,
        end: right - inset,
    }
}

/// How wide a card's words run.
fn text_width(area: Rect, view: View, measure: &dyn Measure) -> f32 {
    let a = across(area, view, measure);
    (a.end - a.text).max(1.0)
}

/// A place in columns as the cell it starts in and how far into that cell it is: what's laid
/// out in cells, a row of buttons say, is painted that much further right.
fn cell_of(at: f32) -> (u16, f32) {
    let cell = at.max(0.0).floor();
    (cell as u16, at - cell)
}

/// Where each kind's chip stands under a comment being written: its kind, and the columns
/// it starts and ends, from `from`, the card's text column.
fn chips(
    from: f32,
    kinds: &[&'static str],
    measure: &dyn Measure,
) -> Vec<(&'static str, f32, f32)> {
    let mut x = from;
    kinds
        .iter()
        .map(|kind| {
            let width = pill_width(kind, measure);
            let at = x;
            x += width + PILL_GAP;
            (*kind, at, at + width)
        })
        .collect()
}

/// What the panel shows: the comments, the one being written, the agent's name, how many
/// comments are resolved and whether they're among those shown, and whether each file's
/// stand under a heading, as they do when no one file is in view.
pub type Shown<'a> = (
    &'a [&'a Thread],
    Option<&'a Draft>,
    &'a str,
    (usize, bool),
    View<'a>,
);

/// The pictures comments name, by the word that names each, read small to stand on a card.
pub type Pictures = std::collections::HashMap<String, crate::markdown::Figure>;

/// The endings a picture's file has.
/// A terminal can paste a quoted or escaped absolute path when a picture is
/// dropped. Only the server knows whether it names an existing file.
pub fn dropped_picture_path(text: &str) -> Option<std::path::PathBuf> {
    use std::path::PathBuf;
    let text = text.trim();
    let unquoted = text
        .strip_prefix('\'')
        .and_then(|t| t.strip_suffix('\''))
        .or_else(|| text.strip_prefix('"').and_then(|t| t.strip_suffix('"')));
    let path = match unquoted {
        Some(path) => path.to_string(),
        None => text.replace("\\ ", " "),
    };
    let path = PathBuf::from(path);
    let extension = path.extension()?.to_str()?;
    (path.is_absolute()
        && PICTURE_ENDINGS
            .iter()
            .any(|ending| extension.eq_ignore_ascii_case(ending)))
    .then_some(path)
}

const PICTURE_ENDINGS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "svg"];
/// The most rows a picture takes on a card, and the air it keeps under it.
const PICTURE_ROWS: f32 = 8.0;
const PICTURE_AIR: f32 = 0.5;
/// How far under its row's top a picture starts: as clear of the words over it as of what
/// comes after it.
const PICTURE_DROP: f32 = 0.36;
/// The comment a picture's rows say they're on while it's still being written.
const DRAFT_PICTURE: u32 = u32::MAX;

/// How wide and tall a picture stands on a card with `width` columns for it: its own size
/// where that fits, and smaller in its own shape where it doesn't.
fn picture_size(figure: &crate::markdown::Figure, width: f32) -> (f32, f32) {
    let across = width / figure.width.max(0.01);
    let down = PICTURE_ROWS / figure.height.max(0.01);
    let scale = across.min(down).min(1.0);
    (figure.width * scale, figure.height * scale)
}

/// Each word of a comment that names a picture, as the bytes it takes: a path whose file
/// ends as a picture's does, without the bracket or stop a sentence puts around it. A web
/// address isn't one, wherever it leads.
pub fn picture_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    let mut rest = 0;
    while let Some(found) = text[rest..].find(|c: char| !c.is_whitespace()) {
        let start = rest + found;
        let end = text[start..]
            .find(char::is_whitespace)
            .map_or(text.len(), |i| start + i);
        rest = end;
        let word = &text[start..end];
        let lead = word.len() - word.trim_start_matches(['(', '[', '"', '\'', '<']).len();
        let name =
            word[lead..].trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '"', '\'', '>']);
        let named = name.rsplit_once('.').is_some_and(|(stem, ending)| {
            !stem.is_empty()
                && !stem.ends_with('/')
                && PICTURE_ENDINGS
                    .iter()
                    .any(|known| ending.eq_ignore_ascii_case(known))
        });
        if named && !name.contains("://") {
            spans.push((start + lead, start + lead + name.len()));
        }
    }
    spans
}

/// A comment's words as its card shows them, and the pictures that stand under them: a name
/// between colons as its emoji, where the screen draws emoji, since an agent's answer may
/// spell one out; and a picture's name taken out, where the picture itself is shown.
fn shown<'t>(text: &'t str, view: View) -> (Cow<'t, str>, Vec<String>) {
    let drawn = |words: Cow<'t, str>| match words {
        words if view.quick.is_none() => words,
        Cow::Borrowed(words) => crate::emoji::expand(words),
        Cow::Owned(words) => Cow::Owned(crate::emoji::expand(&words).into_owned()),
    };
    // By the words as they're written, as `pictures_named` has them looked for.
    let named = |pictures: &Pictures| -> Vec<(usize, usize)> {
        let spans = picture_spans(text).into_iter();
        spans
            .filter(|(start, end)| pictures.contains_key(&text[*start..*end]))
            .collect()
    };
    let spans = view.pictures.map(named).unwrap_or_default();
    if spans.is_empty() {
        return (drawn(Cow::Borrowed(text)), Vec::new());
    }
    let names = spans
        .iter()
        .map(|(start, end)| text[*start..*end].to_string())
        .collect();
    let mut left = String::new();
    let mut from = 0;
    for (start, end) in spans {
        left.push_str(&text[from..start]);
        // The space after it goes with it, or the one before where it ends a line.
        from = end;
        if text[end..].starts_with(' ') {
            from += 1;
        } else if left.ends_with(' ') {
            left.pop();
        }
    }
    left.push_str(&text[from..]);
    (drawn(Cow::Owned(left.trim().to_string())), names)
}

/// The pictures `reply` names, as its card would show them: in what it says once its verdict is
/// taken off, and none in a rewrite, which is shown in its own words (`answer_shown`).
pub fn pictures_named(reply: &Reply) -> Vec<String> {
    if rewrite(&reply.text).is_some() {
        return Vec::new();
    }
    let body = reply_parts(reply).2;
    (picture_spans(&body).into_iter())
        .map(|(start, end)| body[start..end].to_string())
        .collect()
}

/// `body`, what `reply` says, as `shown` has it; a rewrite word for word, as it would be put
/// in: `plot.png` proposed was taken out as a picture's name, and the box stood empty.
fn answer_shown<'t>(reply: &Reply, body: &'t str, view: View) -> (Cow<'t, str>, Vec<String>) {
    if rewrite(&reply.text).is_some() {
        return (Cow::Borrowed(body), Vec::new());
    }
    shown(body, view)
}

/// An answer as its card shows it: its verdict's word if it gives one, who wrote it, and
/// its words.
pub fn reply_parts(reply: &Reply) -> (Option<String>, String, String) {
    // Addressed, on its chip as a verdict is, and what the agent says it did.
    if let Some(rest) = reply.text.strip_prefix(ADDRESSED) {
        let rest = rest.trim_start();
        return (
            Some(ADDRESSED_WORD.to_string()),
            reply.author.clone(),
            sentence(rest),
        );
    }
    match (verdict(&reply.text), rewrite(&reply.text)) {
        (Some((shown, _, rest)), _) => {
            (Some(sentence(shown)), reply.author.clone(), sentence(rest))
        }
        (_, Some(words)) => (
            None,
            format!("{} suggests a rewrite", reply.author),
            words.to_string(),
        ),
        _ => (None, reply.author.clone(), reply.text.clone()),
    }
}

/// A comment's words and then each of its answers', as its card shows them, each with the
/// pictures under it.
fn shown_parts(thread: &Thread, view: View) -> Vec<(String, Vec<String>)> {
    let own = |(words, pictures): (Cow<'_, str>, Vec<String>)| (words.into_owned(), pictures);
    let mut parts = vec![own(shown(&thread.text, view))];
    for reply in &thread.replies {
        let (_, _, body) = reply_parts(reply);
        parts.push(own(answer_shown(reply, &body, view)));
    }
    parts
}

/// The pictures on a comment's card, by the words that name them: those under its own
/// words, then those under each answer.
pub fn pictures_of(thread: &Thread, view: View) -> Vec<String> {
    shown_parts(thread, view)
        .into_iter()
        .flat_map(|(_, pictures)| pictures)
        .collect()
}

/// A picture's rows on a card, after the words it was named in.
fn picture_lines(
    thread: u32,
    names: &[String],
    which: &mut usize,
    (view, width): (View, f32),
    out: &mut Vec<Line>,
) {
    for name in names {
        let Some(figure) = view.pictures.and_then(|pictures| pictures.get(name)) else {
            continue;
        };
        let rows = (picture_size(figure, width).1 + PICTURE_AIR).ceil() as usize;
        out.extend((0..rows).map(|row| Line::Picture {
            thread,
            which: *which,
            name: name.clone(),
            row,
        }));
        *which += 1;
    }
}

/// Where a picture stands on its rows: the column it starts in and how wide and tall it is.
/// On a card it stands on the card's column; one being written, in the box with the words.
fn picture_place(
    area: Rect,
    (thread, view): (u32, View),
    figure: &crate::markdown::Figure,
    measure: &dyn Measure,
) -> (f32, (f32, f32)) {
    let a = across(area, view, measure);
    let pad = if thread == DRAFT_PICTURE {
        field_pad(measure)
    } else {
        0.0
    };
    let width = (a.end - a.text - pad * 2.0).max(1.0);
    (a.text + pad, picture_size(figure, width))
}

/// The word on an answer's chip that says it addressed the comment.
const ADDRESSED_WORD: &str = "Addressed";

/// The colour of a verdict's word, as an answer's chip says it here and on the card the
/// pointer brings up over the page: agreeing, or having done it, is the good news; pushing
/// back is what to look at.
pub fn verdict_tone(word: &str, theme: &Theme) -> cellix_render::Rgb {
    if word == "Agrees" || word == ADDRESSED_WORD {
        theme.git_added
    } else {
        theme.attention
    }
}

/// The count and the action cover the same open cards, including the
/// current category filter. The caller has already selected the document.
pub fn listed_as_addressed(thread: &Thread, kind: Option<&str>) -> bool {
    kind.is_none_or(|k| thread.kind == k) && thread.addressed_by().is_some()
}

/// What the button that resolves every addressed comment says.
fn resolve_all_label(count: usize) -> String {
    format!("Resolve {count} addressed")
}

/// That button's cells and start column, at the end of the order's row. None with nothing
/// addressed.
fn resolve_all(
    area: Rect,
    (count, view): (usize, View),
    measure: &dyn Measure,
) -> Option<(String, u16)> {
    if count == 0 {
        return None;
    }
    let cells = button_cells(&resolve_all_label(count), measure);
    let width = cells.chars().count() as u16;
    let (check, x) = check_button(area, view, measure);
    let end = x + check.chars().count() as u16;
    Some((cells, end.saturating_sub(width)))
}

/// The order the pane lists comments in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Sort {
    /// As they stand in the document, top to bottom, a file at a time.
    #[default]
    Document,
    /// The last one made first.
    Newest,
    /// The first one made first.
    Oldest,
}

impl Sort {
    pub const ALL: [Sort; 3] = [Sort::Document, Sort::Newest, Sort::Oldest];

    pub fn label(self) -> &'static str {
        match self {
            Sort::Document => "Document order",
            Sort::Newest => "Newest first",
            Sort::Oldest => "Oldest first",
        }
    }

    /// How it's written in settings, `comment_sort`.
    pub fn name(self) -> &'static str {
        match self {
            Sort::Document => "document",
            Sort::Newest => "newest",
            Sort::Oldest => "oldest",
        }
    }

    /// The order a setting names, if it names one.
    pub fn named(name: &str) -> Option<Sort> {
        Self::ALL.into_iter().find(|sort| sort.name() == name)
    }
}

/// How a comment no agent has yet reaches one, which each waiting card says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Goes {
    /// No agent is here to hear it: it waits for one's next prompt.
    #[default]
    Nobody,
    /// The agent's hooks hand it over with its next prompt, and Ask Agent sends it now.
    Prompt,
    /// An agent outside the pane takes it with its next prompt, and nothing here can send it
    /// sooner.
    Later,
    /// The agent here has no hook that hands it comments, so only Ask Agent sends it.
    Ask,
}

/// What a waiting card says of how it reaches `agent`.
fn goes_note(goes: Goes, agent: &str) -> String {
    match goes {
        Goes::Prompt => format!(
            "Goes to {agent} with your next prompt, or now with {}.",
            send_words(agent)
        ),
        Goes::Later => format!("{agent} sees this with its next prompt."),
        Goes::Ask => format!(
            "{agent} isn't handed comments with its prompts: {} sends it.",
            send_words(agent)
        ),
        Goes::Nobody => format!("Goes to an agent with its next prompt. {SEND_ANY} starts one."),
    }
}

/// Comments on code no agent has had yet: each is also one of the review's comments, which
/// go together, so it's waiting though its thread says it was told. The app says which,
/// each time the pane is shown.
#[derive(Debug, Default)]
pub struct Unsent(RefCell<Vec<u32>>);

impl Unsent {
    pub fn set(&self, ids: Vec<u32>) {
        *self.0.borrow_mut() = ids;
    }

    fn has(&self, id: u32) -> bool {
        self.0.borrow().contains(&id)
    }
}

/// The key that undoes the last thing done to a comment, while it would reach the comments;
/// empty while it wouldn't. The app says it each time the pane is shown.
#[derive(Debug, Default)]
pub struct UndoKey(RefCell<String>);

impl UndoKey {
    pub fn set(&self, key: Option<String>) {
        *self.0.borrow_mut() = key.unwrap_or_default();
    }
}

/// How the pane shows what it lists: whether each file's stand under a heading, the comment
/// lit because its text was pressed in the document, and the order they're in.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    pub grouped: bool,
    pub lit: Option<u32>,
    pub sort: Sort,
    /// How what waits reaches the agent, and the comments on code that wait with the review.
    pub goes: Goes,
    /// The only kind listed, from a press on its pill.
    pub kind: Option<&'static str>,
    /// How many comments no agent has had, where there's an agent to send them to now.
    pub send: Option<usize>,
    /// The comment whose card shows how its words changed since it was made.
    pub changes: Option<u32>,
    /// The pane is narrow, so a card is short until it's lit: who and when, what it's about,
    /// two rows of its words and how many answers, with its buttons while it's pointed at.
    pub compact: bool,
    /// Now, in seconds since 1970, for how long ago each comment and reply was written.
    pub now: u64,
    pub unsent: Option<&'a Unsent>,
    /// The emoji that stand under a comment being written. None where the screen can't
    /// draw them, and then names between colons stay as they're typed too.
    pub quick: Option<[&'static str; 8]>,
    /// Only show the picture button when the window can open a file picker.
    pub picture_tool: bool,
    /// Replaces the send hint and hides Send while a draft cannot be submitted.
    pub draft_hint: Option<&'static str>,
    /// Explain a change of destination without disabling the Comment button.
    pub detached: bool,
    /// The pictures comments name, where the screen shows pictures: each stands on its card
    /// under the words, in place of its name among them. Without them a name is a link.
    pub pictures: Option<&'a Pictures>,
    /// Where the list's rows are kept from one look at them to the next. Without it
    /// they're laid out at each.
    pub laid: Option<&'a Laid>,
    /// How far into the area's first column its sheet starts: half the frame's column for
    /// the pane beside the file. A card stands as far from the sheet's edge on its right.
    pub edge: f32,
    /// The suggestions in the document in view: how many, and which the caret is in. None
    /// when the list covers every file, or the file in view isn't a document.
    pub suggestions: Option<(usize, Option<usize>)>,
    /// What's selected among the cards' words, first place to last, which is tinted as a
    /// page's selection is. It changes nothing laid out.
    pub selected: Option<(Spot, Spot)>,
    /// Each comment's Validate and Polish while it runs, or once it failed. What each said
    /// is the comment's own (`Thread::validation`, `Thread::polished`).
    pub validate: Option<&'a Pendings>,
    pub polish: Option<&'a Pendings>,
    /// Validate All, Polish All or Post All Drafts under way: what it's doing, how many it's
    /// started of how many, and whether Stop is still to press.
    pub bulk: Option<(&'a str, usize, usize, bool)>,
    /// What the last action that can be undone did, while Undo is offered.
    pub undo: Option<(&'a str, &'a UndoKey)>,
    /// The comments couldn't be written to their file, and are only here till they are.
    pub unsaved: Option<Unsaved>,
    /// The number of the file of their own that has them all meanwhile
    /// (`.cellix/threads.mine-N.json`); none where there's no such file.
    pub kept: Option<u32>,
    /// Which docs have a link to open.
    pub docs: Option<&'a dyn Docs>,
    /// What lays out and draws a card's Markdown, as this client has it (`markdown`): the
    /// page's layout in the terminal and on the frame route, words as written without it.
    pub markdown: &'a dyn Markdown,
}

/// A list's rows as they were last laid out, with a mark of all they were laid out from.
/// Each notch of the wheel, each press and each frame asks for the rows, and in a long list
/// laying them out is nearly all any of those costs: three hundred comments took 4 ms a
/// time, so a trackpad's hundred notches held the screen still for a third of a second.
/// With the same mark the rows are the ones already made.
#[derive(Default)]
pub struct Laid {
    rows: RefCell<Option<(u64, Rc<Vec<Line>>)>>,
    /// The rows laid out before those, kept so two windows whose panes are of different
    /// widths don't lay the list out again for each other's every frame.
    other: RefCell<Option<(u64, Rc<Vec<Line>>)>>,
    /// How many times a list has been laid out here, which a test holds it to.
    times: Cell<usize>,
}

impl Laid {
    pub fn times(&self) -> usize {
        self.times.get()
    }
}

impl std::fmt::Debug for Laid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Laid({})", self.times.get())
    }
}

/// A number that's the same while everything the rows are laid out from is: the comments
/// whole, the one being written with its caret, and how and how wide they're shown. It
/// reads every word of them, and still costs a tenth of what laying them out does.
fn mark((threads, draft, agent, resolved, view): Shown, width: f32, measure: &dyn Measure) -> u64 {
    let mut hasher = DefaultHasher::new();
    threads.hash(&mut hasher);
    draft.hash(&mut hasher);
    // Where its caret and selection stand, which its words alone don't say.
    draft.map(|draft| draft.text.ends()).hash(&mut hasher);
    agent.hash(&mut hasher);
    resolved.hash(&mut hasher);
    (
        view.grouped,
        view.lit,
        view.sort,
        view.quick,
        view.goes,
        view.kind,
    )
        .hash(&mut hasher);
    (view.changes, view.compact).hash(&mut hasher);
    view.draft_hint.hash(&mut hasher);
    view.detached.hash(&mut hasher);
    view.send.hash(&mut hasher);
    // How long ago says something new each minute, where any comment says when it was made.
    let dated = threads
        .iter()
        .any(|t| t.at > 0 || t.replies.iter().any(|r| r.at > 0));
    dated.then_some(view.now / 60).hash(&mut hasher);
    view.unsent
        .map(|unsent| unsent.0.borrow().clone())
        .hash(&mut hasher);
    view.suggestions.hash(&mut hasher);
    view.bulk.hash(&mut hasher);
    view.undo
        .map(|(said, key)| (said, key.0.borrow().clone()))
        .hash(&mut hasher);
    (view.unsaved, view.kept).hash(&mut hasher);
    // Only one that may have been posted is shown by its doc's link.
    for thread in threads {
        let replies = thread.replies.iter().filter_map(|r| r.remote.as_ref());
        if (thread.remote.iter().chain(replies)).any(|remote| remote.doubted) {
            linked(view, &thread.file).hash(&mut hasher);
        }
    }
    // Validate's and Polish's, by comment, in order: a map has none.
    for pending in [view.validate, view.polish] {
        let mut by: Vec<(&(u32, Option<usize>), &Pending)> =
            pending.map(|p| p.iter().collect()).unwrap_or_default();
        by.sort_by_key(|(key, _)| **key);
        by.hash(&mut hasher);
    }
    // A picture takes rows by its size. They're summed, since a map has no order.
    let pictures = view.pictures.map(|pictures| {
        let sum = pictures.iter().fold(0u64, |sum, (name, figure)| {
            let mut one = DefaultHasher::new();
            (name, figure.width.to_bits(), figure.height.to_bits()).hash(&mut one);
            sum.wrapping_add(one.finish())
        });
        (pictures.len(), sum)
    });
    pictures.hash(&mut hasher);
    (width.to_bits(), measure.in_cells(), measure.cell_pixels()).hash(&mut hasher);
    hasher.finish()
}

/// What Validate and Polish have for one set of words: a comment's, or one of the reviewer's
/// replies by its place among them.
struct Said<'a> {
    id: u32,
    reply: Option<usize>,
    text: &'a str,
    validation: Option<&'a cellix_wire::review::threads::Validation>,
    polished: Option<&'a cellix_wire::review::threads::Polished>,
}

/// Under words, what Validate said of them, then Polish's words for them, each in a box with
/// its buttons; or what either is doing, or why it said nothing. Both are said of the words
/// as they are: once they change, neither is shown. A reply's look the same as a comment's.
fn check_boxes(said: &Said, view: View, width: f32, measure: &dyn Measure, out: &mut Vec<Line>) {
    let Said {
        id,
        reply,
        text,
        validation,
        polished,
    } = *said;
    let key = (id, reply);
    let validated = validation.filter(|v| v.on == text);
    let polished = polished.filter(|p| p.on == text);
    let validating = view.validate.and_then(|p| p.get(&key));
    let polishing = view.polish.and_then(|p| p.get(&key));
    let boxes = [
        (
            "Validate",
            "Validating",
            validating,
            validated.map(|v| {
                let what = if v.kind.is_empty() {
                    v.by.clone()
                } else {
                    format!("{} \u{b7} {}", v.kind, v.by)
                };
                (Boxed::Validated(v.verdict), what, v.why.as_str())
            }),
        ),
        (
            "Polish",
            "Polishing",
            polishing,
            polished.map(|p| {
                let counted = crate::remote::words(&p.text);
                let what = format!("{} \u{b7} {counted} words, from {}", p.by, p.from);
                (Boxed::Polished, what, p.text.as_str())
            }),
        ),
    ];
    for (name, doing, pending, shown) in boxes {
        match (pending, shown) {
            (Some(Pending::Running(by)), _) => {
                out.push(Line::Status(format!("{doing} with {by}\u{2026}")))
            }
            (Some(Pending::Failed(why)), _) => {
                let said = format!("{name} failed: {why}");
                out.extend(wrap(&said, width, measure).into_iter().map(Line::Status));
            }
            (None, Some((boxed, what, words))) => {
                // Its rows stand `POLISH_DROP` down theirs, so the box has air over it, and
                // the row after them is that air under it.
                out.push(Line::BoxHead(id, boxed, what));
                let room = width - POLISH_IN * 2.0;
                let rows = wrap(words, room, measure);
                out.extend(rows.into_iter().map(|row| Line::BoxRow(id, row)));
                out.push(Line::BoxChoice(id, boxed, reply));
                out.push(Line::Gap);
            }
            (None, None) => {}
        }
    }
}

/// The list's rows: those kept, when nothing they were laid out from has changed.
fn lines(shown: Shown, width: f32, measure: &dyn Measure) -> Rc<Vec<Line>> {
    let Some(laid) = shown.4.laid else {
        return Rc::new(lay_out(shown, width, measure));
    };
    let mark = mark(shown, width, measure);
    if let Some((of, rows)) = &*laid.rows.borrow()
        && *of == mark
    {
        return rows.clone();
    }
    let previous = laid
        .other
        .borrow()
        .as_ref()
        .filter(|(of, _)| *of == mark)
        .map(|(_, rows)| rows.clone());
    if let Some(rows) = previous {
        laid.rows.swap(&laid.other);
        return rows;
    }
    let rows = Rc::new(lay_out(shown, width, measure));
    laid.times.set(laid.times.get() + 1);
    let old = laid.rows.replace(Some((mark, rows.clone())));
    *laid.other.borrow_mut() = old;
    rows
}

impl Default for View<'_> {
    fn default() -> Self {
        Self {
            grouped: false,
            lit: None,
            sort: Sort::default(),
            goes: Goes::default(),
            unsent: None,
            kind: None,
            changes: None,
            compact: false,
            send: None,
            now: 0,
            quick: Some(crate::emoji::QUICK),
            picture_tool: true,
            draft_hint: None,
            detached: false,
            pictures: None,
            laid: None,
            edge: 0.0,
            suggestions: None,
            selected: None,
            validate: None,
            polish: None,
            bulk: None,
            undo: None,
            unsaved: None,
            kept: None,
            docs: None,
            markdown: &Plain,
        }
    }
}

/// How many emoji a name being typed is offered.
pub const SUGGESTED: usize = 5;

/// The emoji offered for the name being typed at a draft's caret, each with its name.
pub fn suggested(draft: &Draft, view: View) -> Vec<(&'static str, &'static str)> {
    let caret = draft.text.caret();
    let Some(quick) = view.quick else {
        return Vec::new();
    };
    crate::emoji::open_code(&draft.text, caret)
        .map(|(_, typed)| crate::emoji::suggest(typed, &quick, SUGGESTED))
        .unwrap_or_default()
}

/// What stands under a comment being written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Quick(usize),
    Emoji,
    Picture,
}

/// How far the box round a comment being written stands inside its first and last rows, in
/// rows: clear of the quote over it and the hint under it.
pub const FIELD_INSET: f32 = 0.22;
/// How far the words are dropped and the tools lifted into the row kept between them, so
/// each is a quarter of a row and more inside the box's line.
const FIELD_SHIFT: f32 = 0.3;
/// How far inside its row a selection in what's being written stands, top and foot: lower
/// than the commit message's, as the words are dropped in their rows (`FIELD_SHIFT`), so it's
/// centred on them; at the commit message's it stood 9 px over them and 3 under (the
/// ui-expert's review of 50-reply-double-click).
const COMMENT_SELECTION_INSET: (f32, f32) = (0.17, 0.05);
/// Columns a tool takes: an emoji's two and one before the next.
const TOOL: u16 = 3;
/// The size the quick emoji are drawn at, as a percentage of the words'.
const QUICK_SIZE: u8 = 115;
/// How tall the icons after them are, in rows: the emoji's size.
const TOOL_ICON: f32 = 0.7;
/// Columns between the emoji and the buttons after them.
const TOOL_GAP: u16 = 1;

/// Each tool under a comment being written and the column it starts in: as many of the
/// quick emoji as leave room for the buttons after them, where the screen draws emoji, and
/// the picture's button either way.
fn tools(area: Rect, view: View, measure: &dyn Measure) -> Vec<(Tool, u16)> {
    let (x, width) = tools_from(area, view, measure);
    if view.quick.is_none() {
        return if view.picture_tool {
            vec![(Tool::Picture, x)]
        } else {
            Vec::new()
        };
    }
    let buttons = 1 + u16::from(view.picture_tool);
    let count = (width.saturating_sub(TOOL_GAP + TOOL * buttons) / TOOL).min(8);
    let mut out: Vec<(Tool, u16)> = (0..count)
        .map(|i| (Tool::Quick(usize::from(i)), x + TOOL * i))
        .collect();
    let after = x + TOOL * count + TOOL_GAP.min(count);
    out.push((Tool::Emoji, after));
    if view.picture_tool {
        out.push((Tool::Picture, after + TOOL));
    }
    out
}

/// The cell the tools under a comment being written start in, inside its box with the words,
/// and how many columns they have.
fn tools_from(area: Rect, view: View, measure: &dyn Measure) -> (u16, u16) {
    let a = across(area, view, measure);
    let pad = field_pad(measure);
    let (x, _) = cell_of(a.text + pad);
    let width = (a.end - pad).floor() as u16;
    (x, width.saturating_sub(x))
}

/// What the hint under a comment being written says of the tool the pointer is on.
fn tool_hint(tool: Tool) -> Option<&'static str> {
    match tool {
        Tool::Quick(_) => None,
        Tool::Emoji => Some("Every emoji. Or type a name between colons, like :tada:"),
        Tool::Picture => Some("Add a picture. Or paste one, or drop its file here."),
    }
}

/// Where each emoji offered for a name starts, and how many columns it and its name take.
fn suggest_spots(
    (from, end): (f32, f32),
    found: &[(&'static str, &'static str)],
    measure: &dyn Measure,
) -> Vec<(f32, f32)> {
    // Short of the row's end by the room "Tab" takes there: the key that takes the first of
    // them stays in view, and it's the last of the names that gives way.
    let right = end - SUGGEST_KEY;
    let mut x = from;
    let mut out = Vec::new();
    for (emoji, code) in found {
        let wide = suggest_emoji(emoji, measure) + measure.width(&format!(":{code}:"), small());
        if x + wide > right && !out.is_empty() {
            break;
        }
        out.push((x, wide));
        x += wide + SUGGEST_GAP;
    }
    out
}

/// Columns an offered emoji takes before its name: itself and a gap.
fn suggest_emoji(emoji: &str, measure: &dyn Measure) -> f32 {
    let wide = measure.width(emoji, Font::default()) + 0.5;
    // In cells its name starts on a cell; painted, right where that comes to.
    if measure.in_cells() {
        wide.ceil()
    } else {
        wide
    }
}

/// Columns between one offered emoji's name and the next emoji.
const SUGGEST_GAP: f32 = 2.0;
/// Columns the first offered emoji stands in from the card's column: its chip's lead, so the
/// picked one's ground starts on the column the box over it keeps. It started 9 px left of it.
const SUGGEST_LEAD: f32 = 0.5;
/// Columns kept at the end of that row for the key's name, and the gap before it.
const SUGGEST_KEY: f32 = SUGGEST_GAP + 3.0;

/// A place among the cards' words: the row of the list it's on, and how many letters into
/// that row's words.
pub type Spot = (usize, usize);

/// The words on a row a card's or an answer's words stand on: the words, where they start and
/// the size they're set at.
fn words_row<'l>(line: &'l Line, a: &Across, measure: &dyn Measure) -> Option<(&'l str, f32, u8)> {
    match line {
        Line::Text(_, text) => Some((text, a.text, 100)),
        Line::Reply(_, text) => Some((text, a.text, SMALL)),
        Line::Proposed(_, text) => Some((text, a.text + box_padding(measure), SMALL)),
        _ => None,
    }
}

/// A part of a card's words, and the links in them as the letters they take.
type PartLinks = ((u32, usize), Vec<(usize, usize)>);

/// The row of Markdown a row of words is, laid out as a page's, where it's one.
fn page_of(line: &Line) -> Option<&dyn PageRow> {
    match line {
        Line::Text(_, text) | Line::Reply(_, text) => text.page.as_deref(),
        _ => None,
    }
}

/// How many of a row's letters, set at `size` from `from`, stand before `x`: up to the one
/// whose middle is past it.
fn letters_before(text: &str, from: f32, x: f32, size: u8, measure: &dyn Measure) -> usize {
    let font = Font {
        size,
        ..Font::default()
    };
    let mut at = from;
    for (index, wide) in measure.advances(text, font).iter().enumerate() {
        if x < at + wide / 2.0 {
            return index;
        }
        at += wide;
    }
    text.chars().count()
}

/// The comment each row of words is on, and which of its words: 0 its own, n its nth
/// answer's.
fn parts_of(all: &[Line]) -> Vec<Option<(u32, usize)>> {
    let mut part = 0;
    all.iter()
        .map(|line| match line {
            Line::Header(..) => {
                part = 0;
                None
            }
            Line::Answer(..) => {
                part += 1;
                None
            }
            Line::Text(id, _) => Some((*id, 0)),
            Line::Reply(id, _) | Line::Proposed(id, _) => Some((*id, part)),
            _ => None,
        })
        .collect()
}

/// The words a part of a card was laid out from, whole: a comment's own, or an answer's.
fn part_words(threads: &[&Thread], (id, part): (u32, usize), view: View) -> Option<String> {
    let thread = threads.iter().find(|t| t.id == id)?;
    if part == 0 {
        return Some(shown(&thread.text, view).0.into_owned());
    }
    let reply = thread.replies.get(part - 1)?;
    let body = reply_parts(reply).2;
    Some(answer_shown(reply, &body, view).0.into_owned())
}

/// Where each of a part's rows starts in the words it was laid out from, in bytes: a row is a
/// run of them, cut at a space or a line's end. None for one that isn't, as a short card's
/// last row with its "…".
fn row_starts(words: &str, rows: &[&str]) -> Vec<Option<usize>> {
    let mut from = 0;
    rows.iter()
        .map(|row| {
            let at = from + words.get(from..)?.find(row)?;
            from = at + row.len();
            Some(at)
        })
        .collect()
}

/// The place among the cards' words at `x` (in columns, with its fraction) on row `y`. Where
/// that row has no words, with `toward` a drag's first place: the nearest end of words between
/// the two, the last row's end going down and the first's start going up.
pub fn spot_at(
    area: Rect,
    shown: Shown,
    top: usize,
    (x, y): (f32, u16),
    toward: Option<Spot>,
    measure: &dyn Measure,
) -> Option<Spot> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let a = across(area, shown.4, measure);
    let row = (top + usize::from(y.saturating_sub(area.y))).min(all.len().checked_sub(1)?);
    let row = if y < area.y {
        top.saturating_sub(1)
    } else {
        row
    };
    if let Some(page) = page_of(&all[row]) {
        return Some((row, page.glyphs_before(x - a.text)));
    }
    if let Some((text, from, size)) = words_row(&all[row], &a, measure) {
        return Some((row, letters_before(text, from, x, size, measure)));
    }
    let (anchor, _) = toward?;
    let length = |r: usize| words_row(&all[r], &a, measure).map(|(t, ..)| t.chars().count());
    if row >= anchor {
        (anchor..row).rev().find_map(|r| Some((r, length(r)?)))
    } else {
        (row + 1..=anchor).find_map(|r| length(r).map(|_| (r, 0)))
    }
}

/// The words a selection holds, from one place to the other in either order: as they were
/// written where a card's or an answer's words were wrapped, new lines and all, and a new line
/// between one card's or answer's words and the next's.
pub fn selected_words(
    area: Rect,
    shown: Shown,
    (one, other): (Spot, Spot),
    measure: &dyn Measure,
) -> String {
    let (first, last) = if one <= other {
        (one, other)
    } else {
        (other, one)
    };
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let a = across(area, shown.4, measure);
    let parts = parts_of(&all);
    // Each part's words and where its rows start in them, found once.
    let mut found: Found = Vec::new();
    let mut pieces: Vec<String> = Vec::new();
    // The part being read, and where in its words the selection is so far.
    let mut open: Option<((u32, usize), usize, usize)> = None;
    type Found = Vec<((u32, usize), Option<String>, Vec<(usize, Option<usize>)>)>;
    fn close(
        open: &mut Option<((u32, usize), usize, usize)>,
        found: &Found,
        pieces: &mut Vec<String>,
    ) {
        if let Some((part, from, to)) = open.take() {
            let words = (found.iter().find(|(p, ..)| *p == part)).and_then(|(_, w, _)| w.as_ref());
            if let Some(words) = words.and_then(|words| words.get(from..to)) {
                pieces.push(words.to_string());
            }
        }
    }
    for row in first.0..=last.0.min(all.len().saturating_sub(1)) {
        let (Some((text, ..)), Some(part)) = (words_row(&all[row], &a, measure), parts[row]) else {
            continue;
        };
        let count = text.chars().count();
        let from = if row == first.0 {
            first.1.min(count)
        } else {
            0
        };
        let to = if row == last.0 {
            last.1.min(count)
        } else {
            count
        };
        // A row of Markdown: what's selected of it is where its glyphs come from in the words.
        let paged = page_of(&all[row]).map(|page| {
            let words = part_words(shown.0, part, shown.4).unwrap_or_default();
            page.source_of((from, to.max(from))).map(|(a, b)| {
                let byte = |c: usize| words.char_indices().nth(c).map_or(words.len(), |(b, _)| b);
                (byte(a), byte(b))
            })
        });
        let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
        let (from, to) = match paged {
            Some(Some(range)) => range,
            Some(None) => continue,
            None => (byte(from), byte(to.max(from))),
        };
        if !found.iter().any(|(p, ..)| *p == part) {
            let words = part_words(shown.0, part, shown.4);
            let rows: Vec<usize> = (0..all.len()).filter(|r| parts[*r] == Some(part)).collect();
            let texts: Vec<&str> = (rows.iter())
                .filter_map(|r| words_row(&all[*r], &a, measure).map(|(t, ..)| t))
                .collect();
            let starts = words
                .as_deref()
                .map_or_else(Vec::new, |w| row_starts(w, &texts));
            let starts = rows
                .into_iter()
                .zip(starts.into_iter().chain(std::iter::repeat(None)));
            found.push((part, words, starts.collect::<Vec<_>>()));
        }
        let start = (found.iter().find(|(p, ..)| *p == part))
            .and_then(|(_, _, starts)| starts.iter().find(|(r, _)| *r == row))
            .and_then(|(_, start)| *start);
        // A row of Markdown's place is in the words already.
        let start = if paged.is_some() { Some(0) } else { start };
        match start {
            Some(start) => match &mut open {
                Some((was, _, end)) if *was == part => *end = start + to,
                _ => {
                    close(&mut open, &found, &mut pieces);
                    open = Some((part, start + from, start + to));
                }
            },
            None => {
                close(&mut open, &found, &mut pieces);
                pieces.push(text[from..to].to_string());
            }
        }
    }
    close(&mut open, &found, &mut pieces);
    pieces.join("\n")
}

/// The word at a place among the cards' words, as a double click selects it: its letters and
/// digits, or the one other letter there.
pub fn word_around(
    area: Rect,
    shown: Shown,
    (row, at): Spot,
    measure: &dyn Measure,
) -> (Spot, Spot) {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let a = across(area, shown.4, measure);
    let Some((text, ..)) = all.get(row).and_then(|line| words_row(line, &a, measure)) else {
        return ((row, at), (row, at));
    };
    let letters: Vec<char> = text.chars().collect();
    let part = |c: &char| c.is_alphanumeric() || *c == '_';
    let at = at.min(letters.len().saturating_sub(1));
    if !letters.get(at).is_some_and(part) {
        return ((row, at), (row, (at + 1).min(letters.len())));
    }
    let start = letters[..at]
        .iter()
        .rposition(|c| !part(c))
        .map_or(0, |i| i + 1);
    let end = (letters[at..].iter().position(|c| !part(c))).map_or(letters.len(), |i| at + i);
    ((row, start), (row, end))
}

/// The line of a comment's or an answer's words a place is on, as a triple click selects it:
/// every row it was wrapped into.
pub fn line_around(
    area: Rect,
    shown: Shown,
    (row, at): Spot,
    measure: &dyn Measure,
) -> (Spot, Spot) {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let a = across(area, shown.4, measure);
    let parts = parts_of(&all);
    let whole = |r: usize| words_row(&all[r], &a, measure).map_or(0, |(t, ..)| t.chars().count());
    let alone = ((row, 0), (row, whole(row.min(all.len().saturating_sub(1)))));
    let Some(part) = parts.get(row).copied().flatten() else {
        return ((row, at), (row, at));
    };
    // A row of Markdown: every row its line of the words was laid out into.
    if let Some(page) = page_of(&all[row]) {
        let same = |r: &usize| {
            parts[*r] == Some(part) && page_of(&all[*r]).is_some_and(|p| p.line() == page.line())
        };
        let rows: Vec<usize> = (0..all.len()).filter(same).collect();
        return match (rows.first(), rows.last()) {
            (Some(&first), Some(&last)) => ((first, 0), (last, whole(last))),
            _ => alone,
        };
    }
    let Some(words) = part_words(shown.0, part, shown.4) else {
        return alone;
    };
    let rows: Vec<usize> = (0..all.len()).filter(|r| parts[*r] == Some(part)).collect();
    let texts: Vec<&str> = (rows.iter())
        .filter_map(|r| words_row(&all[*r], &a, measure).map(|(t, ..)| t))
        .collect();
    let starts: Vec<(usize, Option<usize>)> =
        rows.into_iter().zip(row_starts(&words, &texts)).collect();
    let Some(here) = starts.iter().find(|(r, _)| *r == row).and_then(|(_, s)| *s) else {
        return alone;
    };
    let begins = words[..here].rfind('\n').map_or(0, |i| i + 1);
    let ends = words[here..].find('\n').map_or(words.len(), |i| here + i);
    let on_line: Vec<usize> = (starts.iter())
        .filter(|(_, s)| s.is_some_and(|s| s >= begins && s <= ends))
        .map(|(r, _)| *r)
        .collect();
    match (on_line.first(), on_line.last()) {
        (Some(&first), Some(&last)) => ((first, 0), (last, whole(last))),
        _ => alone,
    }
}

/// The comment whose card a row of the list is on, where it says which.
pub fn card_at(area: Rect, shown: Shown, top: usize, y: u16, measure: &dyn Measure) -> Option<u32> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let row = top + usize::from(y.checked_sub(area.y)?);
    let id = match all.get(row)? {
        Line::Header(id, ..)
        | Line::Pill(id, ..)
        | Line::Quote(id, ..)
        | Line::Diff(id, _)
        | Line::Text(id, _)
        | Line::Answer(id, ..)
        | Line::Reply(id, _)
        | Line::Proposed(id, _)
        | Line::Choices(id)
        | Line::Addressed(id)
        | Line::Rewrite(id, ..)
        | Line::Deck(id, ..)
        | Line::Reopen(id)
        | Line::BoxHead(id, ..)
        | Line::BoxRow(id, ..)
        | Line::BoxChoice(id, ..)
        | Line::ReplyPost(id, ..)
        | Line::Replies(id, ..)
        | Line::Send(id, ..) => *id,
        Line::Picture { thread, .. } => *thread,
        _ => return None,
    };
    (id != NEW_DRAFT).then_some(id)
}

/// A number that's the same while the rows of words a selection is made on are: each row of
/// a card's or an answer's words, where it is in the list, and where it starts. What else
/// changes, as which card is lit or how long ago each was written, leaves it as it was.
pub fn words_mark(area: Rect, shown: Shown, measure: &dyn Measure) -> u64 {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let a = across(area, shown.4, measure);
    let mut hasher = DefaultHasher::new();
    for (index, line) in all.iter().enumerate() {
        if let Some((text, from, size)) = words_row(line, &a, measure) {
            (index, text, from.to_bits(), size).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// Tints what's selected of a row of words, `index` in the list, set at `size` from `from`, on
/// a card of colour `ground`: under its letters where there are pictures, and behind them in
/// the cells. The tint stands 1.8 to 1 from the card (`Theme::selection_on`), and words that
/// wouldn't read on it at 4.5 to 1 are deepened there: in the cells' own colour, and where
/// there are pictures painted again over themselves, after them (`under` false).
#[allow(clippy::too_many_arguments)]
fn tint_selected(
    grid: &mut Grid,
    (index, text, links): (usize, &str, &[(usize, usize, bool)]),
    (from, cell, y): (f32, u16, u16),
    (size, right, over_line): (u8, u16, bool),
    view: View,
    (measure, theme): (&dyn Measure, &Theme),
    (ground, words): (cellix_render::Rgb, cellix_render::Rgb),
    under: bool,
) {
    let Some((first, last)) = view.selected else {
        return;
    };
    if index < first.0 || index > last.0 {
        return;
    }
    let count = text.chars().count();
    let start = if index == first.0 {
        first.1.min(count)
    } else {
        0
    };
    let end = if index == last.0 {
        last.1.min(count)
    } else {
        count
    };
    if start >= end {
        return;
    }
    let band = theme.selection_on(ground);
    if measure.in_cells() {
        if !under {
            let left = cell + start as u16;
            let wide = ((end - start) as u16).min(right.saturating_sub(left));
            grid.set_style(Rect::new(left, y, wide, 1), |style| Style {
                fg: theme.on_selection(style.fg, band),
                bg: band,
                ..style
            });
        }
        return;
    }
    let font = Font {
        size,
        ..Font::default()
    };
    if under {
        let advances = measure.advances(text, font);
        let x = from + stretch(&advances, 0, start);
        let wide = stretch(&advances, start, end - start);
        // A hair inside its row, as a page's selection pill is, and clear of a line under it.
        let foot = if over_line {
            SELECTION_OVER_LINE
        } else {
            SELECTION_INSET
        };
        let tall = 1.0 - SELECTION_INSET - foot;
        let shape = Bounds::cells(x, f32::from(y) + SELECTION_INSET, wide, tall);
        grid.panel(shape, 0, Some(band), None);
        return;
    }
    // The selected words again, in pieces split where a link starts or ends, each in its own
    // colour deepened for the band, where that differs from what was painted.
    let byte = |chars: usize| {
        text.char_indices()
            .nth(chars)
            .map_or(text.len(), |(b, _)| b)
    };
    let (first, last) = (byte(start), byte(end));
    let mut cuts = vec![first, last];
    for (a, b, _) in links {
        cuts.extend([*a, *b].into_iter().filter(|c| *c > first && *c < last));
    }
    cuts.sort_unstable();
    cuts.dedup();
    for piece in cuts.windows(2) {
        let (a, b) = (piece[0], piece[1]);
        let linked = links.iter().any(|(s, e, _)| a >= *s && a < *e);
        let was = if linked { theme.accent } else { words };
        let ink = theme.on_selection(was, band);
        if ink == was {
            continue;
        }
        let x = from + measure.width(&text[..a], font);
        let at = (x, f32::from(y));
        grid.text_run(at, f32::from(right), &text[a..b], (ink, false), font);
    }
}

/// Each thing in a run of words that a click opens, as the bytes it takes: a web address,
/// the name of a picture's file, or a mention of another comment. Where a picture stands on
/// its card its name isn't among the words, so the names left are of pictures that can't be
/// shown.
pub fn link_spans(text: &str) -> Vec<(usize, usize)> {
    let mut spans = web_spans(text);
    spans.extend(picture_spans(text));
    let refs = comment_refs(text)
        .into_iter()
        .map(|(start, end, _)| (start, end));
    spans.extend(refs.filter(|(start, end)| {
        // One inside an address is part of the address.
        !spans_hold(&web_spans(text), *start, *end)
    }));
    spans.sort_unstable();
    spans.dedup();
    spans
}

fn spans_hold(spans: &[(usize, usize)], start: usize, end: usize) -> bool {
    spans.iter().any(|(s, e)| *s <= start && end <= *e)
}

/// Each mention of a comment by its number in a run of words, as the bytes it takes and the
/// number: "#33", "comment 33", "Comment #33". An agent is told "Comment 33 on …", and
/// answers in those words; the number is on every card. A "#" inside a word or an address,
/// as "page#33", is no mention.
pub fn comment_refs(text: &str) -> Vec<(usize, usize, u32)> {
    let mut refs = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let before = text[..at].chars().next_back();
        let starts = before.is_none_or(|c| !(c.is_alphanumeric() || "_/&#-".contains(c)));
        let named = rest
            .get(..8)
            .is_some_and(|word| word.eq_ignore_ascii_case("comment "));
        let lead = match () {
            _ if !starts => None,
            _ if rest.starts_with('#') => Some(1),
            _ if named => Some(8 + usize::from(rest[8..].starts_with('#'))),
            _ => None,
        };
        if let Some(lead) = lead {
            let digits = rest[lead..].bytes().take_while(u8::is_ascii_digit).count();
            let after = rest[lead + digits..].chars().next();
            let ends = after.is_none_or(|c| !(c.is_alphanumeric() || c == '_'));
            let number = rest[lead..lead + digits].parse::<u32>().ok();
            if let Some(number) = number.filter(|_| ends && digits <= 6) {
                refs.push((at, at + lead + digits, number));
                at += lead + digits;
                continue;
            }
        }
        at += rest.chars().next().map_or(1, char::len_utf8);
    }
    refs
}

/// The comment a link's words name, where they're a mention of one and nothing more.
pub fn comment_ref(link: &str) -> Option<u32> {
    match comment_refs(link).as_slice() {
        [(0, end, id)] if *end == link.len() => Some(*id),
        _ => None,
    }
}

/// Every link on a comment's card, in its words and then its answers in order.
pub fn links(thread: &Thread, view: View) -> Vec<String> {
    shown_parts(thread, view)
        .into_iter()
        .flat_map(|(words, _)| {
            link_spans(&words)
                .into_iter()
                .map(|(start, end)| words[start..end].to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Draws a row of a comment's words with its links in the accent, underlined: the row, then
/// each link over its own letters, which a measured start puts exactly on them.
fn draw_linked(
    grid: &mut Grid,
    (x, cell, y): (f32, u16, u16),
    text: &Worded,
    (style, size, right): (Style, u8, u16),
    (measure, theme): (&dyn Measure, &Theme),
) {
    grid.label_at(x, cell, y, text, style, right, size);
    let font = Font {
        size,
        ..Font::default()
    };
    for &(start, end, _) in &text.links {
        let before = &text[..start];
        let at = x + measure.width(before, font);
        let from = cell + before.chars().count() as u16;
        if from >= right {
            continue;
        }
        let link = Style {
            fg: theme.accent,
            underline: true,
            ..style
        };
        grid.label_at(at, from, y, &text[start..end], link, right, size);
        // Painted text takes its line from the paint, not from the cells' style.
        if let Some(Paint::Text { underline, .. }) = grid.paint.last_mut() {
            *underline = true;
        }
    }
}

/// Which of a row's links column `x` is on, counting from the row's first, where the row
/// starts at `from` and is set at `size`.
fn link_at(text: &Worded, (from, x): (f32, u16), size: u8, measure: &dyn Measure) -> Option<usize> {
    let font = Font {
        size,
        ..Font::default()
    };
    let x = f32::from(x) + 0.5;
    text.links.iter().position(|&(start, end, _)| {
        let left = from + measure.width(&text[..start], font);
        let right = from + measure.width(&text[..end], font);
        x >= left && x < right
    })
}

/// Which side of a control's words its chevron stands, and which way it points.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Chevron {
    /// After the words, pointing down: the control opens a list.
    Opens,
    /// Before them: the control unfolds what's under it, and points down while that shows.
    Unfolds(bool),
}

/// Columns of air inside a control's chip, either side of what it holds: a column, as the
/// kinds' pills over it keep, so its words start where theirs do and where a card's do.
const CONTROL_ROOM: f32 = 1.0;
/// How tall the square a chevron is drawn in is, in rows: one that unfolds, as a folder's
/// in the explorer, and the smaller one of a menu, as the branch's and the heading's are.
const FOLD_CHEVRON: f32 = cellix_render::GLYPH;
const MENU_CHEVRON: f32 = 0.6;
/// Columns between a chevron and the words: after one that unfolds, and before a menu's.
const FOLD_GAP: f32 = 0.5;
const MENU_GAP: f32 = 0.65;
/// How far down its row a control is painted where it follows the kinds or a card, in
/// rows: into the empty row under it, so it stands a little nearer what it's over than
/// what's over it, and the two rows it takes aren't three.
const CONTROL_DROP: f32 = 0.4;

/// Where a control's parts stand, in columns from its chip's left edge.
struct Parts {
    /// How wide the chip is: what it holds and the room either side, not whole cells.
    wide: f32,
    /// Where the square its chevron is drawn in starts, and how tall that is, in rows.
    square: (f32, f32),
    /// Where its words start.
    words: f32,
}

/// A control's parts in pixels. `labels` are all it ever says, the one it says now first:
/// it's as wide as the widest, so it's the same chip folded and unfolded.
fn control_parts(labels: &[&str], chevron: Chevron, measure: &dyn Measure) -> Parts {
    let font = Font {
        size: BUTTON_TEXT,
        ..Font::default()
    };
    let width = |label: &&str| measure.width(label, font);
    let words = labels.iter().map(width).fold(0.0, f32::max);
    let across = crate::measures::rows_to_columns(measure);
    // A chevron's strokes take the middle 11 of the 24 its square is drawn to.
    let ink = |tall: f32| (tall * across * 6.5 / 24.0, tall * across * 11.0 / 24.0);
    match chevron {
        Chevron::Opens => {
            let (inset, mark) = ink(MENU_CHEVRON);
            let at = CONTROL_ROOM + words + MENU_GAP;
            Parts {
                wide: at + mark + CONTROL_ROOM,
                square: (at - inset, MENU_CHEVRON),
                words: CONTROL_ROOM,
            }
        }
        Chevron::Unfolds(_) => {
            let (inset, mark) = ink(FOLD_CHEVRON);
            let at = CONTROL_ROOM + mark + FOLD_GAP;
            Parts {
                wide: at + words + CONTROL_ROOM,
                square: (CONTROL_ROOM - inset, FOLD_CHEVRON),
                words: at,
            }
        }
    }
}

/// A control of the list, the order or the resolved comments: a quiet chip with a
/// chevron, starting at the pane's text edge, where the summary and the kinds start. As
/// its cells and the column it starts in. Where every letter is a cell the chevron is one
/// of them; in pixels the cells are what the chip covers, holding what they can of its
/// words so the screen's text says what it is.
fn control(area: Rect, labels: &[&str], chevron: Chevron, measure: &dyn Measure) -> (String, u16) {
    let x = head(area);
    let label = labels.first().copied().unwrap_or_default();
    if measure.in_cells() {
        let cells = match chevron {
            Chevron::Opens => format!(" {label} \u{25be} "),
            Chevron::Unfolds(true) => format!(" \u{25be} {label} "),
            Chevron::Unfolds(false) => format!(" \u{25b8} {label} "),
        };
        return (cells, x);
    }
    let width = control_parts(labels, chevron, measure).wide.ceil() as usize;
    let held: String = label.chars().take(width).collect();
    (format!("{held:<width$}"), x)
}

/// The column the list's head starts in, its summary, its kinds and its controls: the pane's
/// text edge, where the cards' edges are too, and where every view in the pane starts. The
/// right-hand buttons on its rows end where the cards do (`head_end`).
fn head(area: Rect) -> u16 {
    area.x + SIDE
}

/// The cell the head's right-hand buttons end at, and how much further right they're painted:
/// on the cards' right edge.
fn head_end(area: Rect, view: View) -> (u16, f32) {
    let right = f32::from(area.right()) - (f32::from(SIDE) - view.edge);
    cell_of(right)
}

/// How much further right than their cells the head's right-hand buttons are drawn, pointed at
/// and pressed, in columns: where every letter is a cell, not at all.
fn head_nudge(area: Rect, view: View, measure: &dyn Measure) -> f32 {
    match measure.in_cells() {
        true => 0.0,
        false => head_end(area, view).1,
    }
}

/// How far down its row the control on row `index` is painted: part of a row where it
/// follows the kinds or a card, and not at all under the words that say no comment is
/// open, which it's already apart from, or where every letter is a cell.
fn control_drop(all: &[Line], index: usize, measure: &dyn Measure) -> f32 {
    let under_hint = index
        .checked_sub(2)
        .and_then(|over| all.get(over))
        .is_some_and(|line| matches!(line, Line::EmptyHint(_)));
    match all.get(index) {
        Some(Line::Sort(_) | Line::Resolved(..)) if !measure.in_cells() && !under_hint => {
            CONTROL_DROP
        }
        // A box's rows stand half a row down, and are pressed where they stand.
        Some(Line::BoxHead(..) | Line::BoxRow(..) | Line::BoxChoice(..)) if !measure.in_cells() => {
            POLISH_DROP
        }
        _ => 0.0,
    }
}

/// Whether the control on row `index` of the list, on the screen's row `y`, would stand past
/// the pane's foot: one painted part of a row down, on the pane's last row. It isn't painted
/// there, nor pressed, till a scroll brings it up: "Show 1 resolved" stood cut in half by the
/// docked pane's foot.
fn cut_at_foot(all: &[Line], (index, y): (usize, u16), area: Rect, measure: &dyn Measure) -> bool {
    y + 1 >= area.bottom() && control_drop(all, index, measure) > 0.0
}

/// A thumb at the list's right, in the air between the cards and the sheet's edge, where the
/// list runs past the pane: as much of it as is in view, and as far down. The docked list ran
/// on past its foot with nothing to say there was more. On cells, half blocks in the pane's
/// last column.
fn draw_thumb(
    grid: &mut Grid,
    area: Rect,
    (rows, top): (usize, usize),
    x: f32,
    (measure, theme): (&dyn Measure, &Theme),
) {
    let last = last_of(rows, area.h);
    if last == 0 {
        return;
    }
    let shown = f32::from(area.h);
    // Every row the list scrolls through, with the air kept under its last card.
    let all = (rows + 1) as f32;
    let tall = (shown * shown / all).max(THUMB_ROWS);
    let y = f32::from(area.y) + (shown - tall) * top.min(last) as f32 / last as f32;
    if measure.in_cells() {
        let style = Style {
            fg: theme.scrollbar,
            ..theme.sidebar
        };
        let column = area.right().saturating_sub(1);
        let from = y.round() as u16;
        let to = (y + tall).round().max(f32::from(from) + 1.0) as u16;
        for row in from..to.min(area.bottom()) {
            grid.put_str(column, row, "\u{2590}", style, column + 1);
        }
        return;
    }
    let thumb = Bounds::cells(x - THUMB_WIDE / 2.0, y + 0.1, THUMB_WIDE, tall - 0.2);
    grid.panel(thumb, 12, Some(theme.scrollbar), None);
}

/// The fewest rows the list's thumb is, and how wide it is in columns: the editor's, 8 px.
const THUMB_ROWS: f32 = 1.0;
const THUMB_WIDE: f32 = 0.5;

/// Draws such a control: its chip, lighter under the pointer, with its chevron and its
/// words from its left edge, `drop` of a row down its row.
fn draw_control(
    grid: &mut Grid,
    (x, y): (u16, u16),
    (cells, labels, chevron): (&str, &[&str], Chevron),
    (on_it, drop): (bool, f32),
    (measure, theme): (&dyn Measure, &Theme),
) {
    let ground = theme.sidebar.bg;
    let quiet = theme.quiet_button(ground);
    let fill = if on_it {
        theme.quiet_button(quiet)
    } else {
        quiet
    };
    let style = Style {
        bg: fill,
        fg: theme.text.fg,
        ..theme.sidebar
    };
    if measure.in_cells() {
        grid.button(x, y, cells, "", fill, style);
        return;
    }
    let from = grid.painted_so_far();
    // Its cells keep the pane's colour: the chip isn't as wide as they are, and may stand
    // part of a row under them.
    let under = Style {
        bg: ground,
        painted: true,
        ..style
    };
    let end = x + cells.chars().count() as u16;
    grid.put_str(x, y, cells, under, end);
    let parts = control_parts(labels, chevron, measure);
    let left = f32::from(x);
    grid.chip(left, y, parts.wide, fill);
    let (icon, tone) = match chevron {
        Chevron::Opens => (Icon::ChevronDown, 0.78),
        Chevron::Unfolds(true) => (Icon::ChevronDown, 0.5),
        Chevron::Unfolds(false) => (Icon::ChevronRight, 0.5),
    };
    let (square, tall) = parts.square;
    let across = tall * crate::measures::rows_to_columns(measure);
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(
            left + square,
            f32::from(y) + (1.0 - tall) / 2.0,
            across,
            tall,
        ),
        icon,
        color: mix(theme.text.fg, theme.gutter.fg, tone),
    });
    let words = left + parts.words;
    let label = labels.first().copied().unwrap_or_default();
    let painted = grid.painted_so_far();
    grid.label_at(
        words,
        words.floor() as u16,
        y,
        label,
        under,
        end,
        BUTTON_TEXT,
    );
    grid.centre_span_since(painted);
    grid.lift_since(from, -drop);
}

/// Where the order's button is, for the menu it drops: the column its chip starts at, the
/// list head's, its row, and how far down that row it's painted (`control_drop`). None when
/// the button isn't in the list.
pub fn order_button(
    area: Rect,
    shown: Shown,
    top: usize,
    measure: &dyn Measure,
) -> Option<(u16, u16, f32)> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let index = all.iter().position(|line| matches!(line, Line::Sort(_)))?;
    let row = area.y + index.checked_sub(top)? as u16;
    Some((head(area), row, control_drop(&all, index, measure)))
}

/// The row holding a draft's caret, counted from the top of the list.
pub(crate) fn draft_row(area: Rect, shown: Shown, measure: &dyn Measure) -> Option<usize> {
    let width = text_width(area, shown.4, measure);
    lines(shown, width, measure)
        .iter()
        .position(|line| matches!(line, Line::Input(_, Some(_), _, _)))
}

/// Drop below the draft's hint and buttons, leaving a row for the panel's edge.
pub fn emoji_origin(
    area: Rect,
    shown: Shown,
    top: usize,
    (x, y): (u16, u16),
    measure: &dyn Measure,
) -> (u16, u16) {
    let send = send_row(area, shown, top, y, measure);
    (x.saturating_sub(1), send.map_or(y + 1, |row| row + 2))
}

/// The row of the buttons that send or drop what's being written, the first at or under
/// `from`: the emoji picker drops from under them, so it covers neither the hint over them
/// nor the buttons.
pub fn send_row(
    area: Rect,
    shown: Shown,
    top: usize,
    from: u16,
    measure: &dyn Measure,
) -> Option<u16> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let first = top + usize::from(from.checked_sub(area.y)?);
    let index = (first..all.len()).find(|i| matches!(all[*i], Line::Send(..)))?;
    Some(area.y + index.checked_sub(top)? as u16)
}

/// The row of the list a comment's card starts on, to scroll the pane to it.
pub fn top_of(area: Rect, shown: Shown, id: u32, measure: &dyn Measure) -> Option<usize> {
    let width = text_width(area, shown.4, measure);
    lines(shown, width, measure)
        .iter()
        .position(|line| matches!(line, Line::Header(of, ..) | Line::Quote(of, ..) if *of == id))
}

/// Where a comment is, as its heading says it: its file, or the terminal tab whose output
/// it's on.
pub fn place_of(thread: &Thread) -> String {
    match &thread.about {
        Some(About::Output { tab, .. }) => format!("{tab} output"),
        _ => thread.file.clone(),
    }
}

pub use cellix_wire::comments::Unsaved;

fn lay_out(
    (threads, draft, agent, resolved, view): Shown,
    width: f32,
    measure: &dyn Measure,
) -> Vec<Line> {
    let grouped = view.grouped;
    let mut out = vec![Line::Gap];
    // How wide the list's head is: from a card's left edge to its right.
    let head_width = width + 2.0 * crate::measures::card_inset(measure);
    // A hint under the head is set small, and wraps where small words reach its end: measured
    // as the interface's words, "Comment." stood alone on a row with a third of the row left.
    let hint_width = if measure.in_cells() {
        head_width
    } else {
        head_width * 100.0 / f32::from(SMALL)
    };
    if let Some(unsaved) = view.unsaved {
        let (first, why) = unsaved.said();
        let first = wrap(first, hint_width, measure);
        out.extend(first.into_iter().map(Line::Unsaved));
        let dot = if why.ends_with('.') { "" } else { "." };
        // Not saved reads as lost, where nothing says they're on disk all the same.
        let kept = match (unsaved, view.kept) {
            (Unsaved::Trying, _) | (_, None) => String::new(),
            (_, Some(n)) => format!(" Yours are kept in .cellix/threads.mine-{n}.json."),
        };
        let why = wrap(&format!("{why}{dot}{kept}"), hint_width, measure);
        out.extend(why.into_iter().map(Line::EmptyHint));
        match unsaved {
            Unsaved::Trying | Unsaved::InTheWay => {}
            Unsaved::Changed => out.push(Line::Choose("Keep yours or theirs?", CHOOSE)),
            Unsaved::Unread => {
                out.push(Line::Choose("Keep the old file and save yours?", SAVE_MINE));
            }
        }
        out.push(Line::Gap);
    }
    if let Some((said, key)) = view.undo {
        out.push(Line::Undone(match key.0.borrow().as_str() {
            "" => said.to_string(),
            key => format!("{said} ({key})"),
        }));
        out.push(Line::Gap);
    }
    // The document's suggestions come before its comments, as Google Docs and Overleaf keep
    // the two together, with what settles them all.
    if let Some((count, at)) = view.suggestions.filter(|(count, _)| *count > 0) {
        let words = suggestions_said(count, at);
        let buttons: f32 = settle_buttons(Rect::new(0, 0, 200, 1), view, measure)
            .iter()
            .map(|(_, cells, _)| cells.chars().count() as f32 + f32::from(BUTTON_GAP))
            .sum();
        let fits = measure.width(&words, small()) + 1.0 + buttons <= head_width;
        out.push(Line::Suggestions(count, at, fits));
        if !fits {
            out.push(Line::Settle);
        }
        out.push(Line::Gap);
    }
    // The counts are of what's still open, whether or not the resolved ones show.
    let open: Vec<&Thread> = threads.iter().copied().filter(|t| !t.resolved).collect();
    // A remote doc's comments are counted as the doc has them: the reviewer's posted and
    // drafts, and everyone else's. Checking the review and kinds are for an agent's work.
    let remote = !open.is_empty() && open.iter().all(|t| t.remote.is_some());
    if remote {
        let others = open.iter().filter(|t| !t.author.is_empty()).count();
        let drafts = open.iter().filter(|t| t.unposted()).count();
        let posting = open
            .iter()
            .filter(|t| posting_of(t, view) == Some(PostState::Posting))
            .count();
        // Neither posted nor a draft, for all that's known.
        let unsure = open
            .iter()
            .filter(|t| matches!(posting_of(t, view), Some(PostState::Doubted(_))))
            .count();
        let posted = open.len() - others - drafts - posting - unsure;
        let counts = (posted, posting, unsure, drafts, others);
        out.extend(remote_head(head_width, counts, measure));
        out.extend(bulk_line(head_width, &open, true, view, measure));
        out.push(Line::Gap);
    } else if !open.is_empty() {
        let mine = open.iter().filter(|t| t.suggested_by.is_empty()).count();
        let mut places: Vec<String> = open.iter().map(|t| place_of(t)).collect();
        places.sort();
        places.dedup();
        let files = if grouped { places.len() } else { 0 };
        let filter = view
            .kind
            .map(|kind| (kind, open.iter().filter(|t| t.kind == kind).count()));
        out.push(Line::Check(mine, open.len() - mine, files, filter));
        if let Some(waiting) = view.send.filter(|n| *n > 0) {
            out.push(Line::Deliver(waiting));
        }
        out.extend(bulk_line(head_width, &open, false, view, measure));
        // The reviewer's own: a suggestion not yet kept covers nothing, and was counted.
        let count = |kind: &str| {
            let mine = |t: &&&Thread| t.kind == kind && t.suggested_by.is_empty();
            open.iter().filter(mine).count()
        };
        // As many pills to a row as fit.
        let mut row = Vec::new();
        let mut used = 0.0;
        for kind in KINDS {
            let picked = view.kind == Some(kind);
            // A kind with no comment of it has nothing to list: five pills at 0 stood over one
            // comment (the person's tour of 13 December 2026). The one listed alone stays, for
            // its ×.
            if count(kind) == 0 && !picked {
                continue;
            }
            let pill = coverage_width(kind, count(kind), picked, measure) + PILL_GAP;
            if used + pill > head_width + PILL_GAP && !row.is_empty() {
                out.push(Line::Coverage(std::mem::take(&mut row)));
                used = 0.0;
            }
            row.push((kind, count(kind)));
            used += pill;
        }
        if !row.is_empty() {
            out.push(Line::Coverage(row));
        }
        let addressed = open
            .iter()
            .filter(|t| listed_as_addressed(t, view.kind))
            .count();
        out.push(Line::Sort(addressed));
        out.push(Line::Gap);
    }
    if let Some(new) = draft.filter(|d| d.thread.is_none()) {
        out.push(Line::Quote(
            NEW_DRAFT,
            shown_quote(&new.quote, new.line, new.about.as_ref()),
            Words::Here,
        ));
        draft_lines(new, view, width, measure, &mut out);
        let on_remote = crate::remote::slug_of(&new.file).is_some();
        out.push(Line::Send(NEW_DRAFT, send_label(new, on_remote), 0));
        out.push(Line::Gap);
    } else if open.is_empty() {
        out.push(Line::Empty(resolved.0 > 0));
        // With suggestions in the text, it names them and how to go to each: "3 suggestions"
        // over "No comments yet." read as the pane saying two things.
        let said = match view.suggestions.map_or(0, |(count, _)| count) {
            0 if grouped => "Open a file to add a comment.".to_string(),
            0 => EMPTY_HINT.to_string(),
            1 => format!("1 suggestion in the text: Next goes to it. {EMPTY_HINT}"),
            n => format!("{n} suggestions in the text: Next goes to each. {EMPTY_HINT}"),
        };
        // It starts at the pane's text edge, a column outside a card's words either side.
        let hint = wrap(&said, hint_width, measure);
        out.extend(hint.into_iter().map(Line::EmptyHint));
        out.push(Line::Gap);
    }
    let mut place = None;
    // Those still open, then the resolved ones under the button that shows them: it stays
    // where it is when it's pressed, and what it shows unfolds under it.
    let still_open = threads.iter().filter(|t| !t.resolved);
    let mut unfolded = false;
    let mut listed = 0;
    for thread in still_open.chain(threads.iter().filter(|t| t.resolved)) {
        let id = thread.id;
        // A press on a kind's pill lists only that kind.
        if view.kind.is_some_and(|kind| thread.kind != kind) {
            continue;
        }
        listed += 1;
        if thread.resolved && !unfolded {
            unfolded = true;
            out.push(Line::Resolved(resolved.0, true));
            out.push(Line::Gap);
            place = None;
        }
        // The list comes a file at a time, so a heading goes where the file changes.
        let here = place_of(thread);
        if grouped && place.as_ref() != Some(&here) {
            let same = |t: &&&Thread| t.resolved == thread.resolved && place_of(t) == here;
            let count = threads.iter().filter(same).count();
            let on_output = matches!(thread.about, Some(About::Output { .. }));
            out.push(Line::File((!on_output).then_some(id), here.clone(), count));
            place = Some(here);
        }
        let suggested = !thread.suggested_by.is_empty();
        let kind = if thread.kind.is_empty() {
            String::new()
        } else {
            format!(" · {}", thread.kind)
        };
        // On a transcript, which step it's about, as the agent is told.
        let kind = if thread.step.is_empty() {
            kind
        } else {
            format!(" · {}{kind}", thread.step)
        };
        // Someone's on a remote doc goes under their name, and says it's from the doc.
        let by = if suggested {
            format!("Suggested by {}", thread.suggested_by)
        } else if thread.author.is_empty() {
            YOU.to_string()
        } else {
            format!("{} \u{b7} in the doc", thread.author)
        };
        // Words a plan's next version changed or dropped: still said, and marked as such.
        // The pill sits at the header's end when both fit, and under it when they don't.
        let done = if thread.resolved { " · Resolved" } else { "" };
        // And how long ago it was made, where that's known.
        let ago = age(thread.at, view.now).map_or_else(String::new, |ago| format!(" · {ago}"));
        let label = format!("{by}{kind}{done}{ago}{NUMBER_GAP}{id}");
        let (words, _) = words_of(thread);
        let fits = |pill: &String| {
            measure.width(&label, small()) + PILL_AIR + pill_width(pill, measure) <= width
        };
        let open = view.changes == Some(id);
        let mut pills = pills_of(thread, view.now).into_iter().map(|(pill, tone)| {
            match pill.strip_suffix('\u{203a}') {
                Some(words) if open && pill.starts_with(CHANGED_SINCE) => {
                    (format!("{words}\u{25be}"), tone)
                }
                _ => (pill, tone),
            }
        });
        let first = pills.next();
        let (beside, under) = match first {
            Some((pill, tone)) if fits(&pill) => (Some((pill, tone)), None),
            under => (None, under),
        };
        out.push(Line::Header(id, label, suggested, beside));
        for (pill, tone) in under.into_iter().chain(pills) {
            out.push(Line::Pill(id, pill, tone));
        }
        let quote = shown_quote(&thread.quote, thread.line, thread.about.as_ref());
        // Opened from its pill, the quote's place shows the words as they were, struck where
        // they went, with what came in their place: one run, on the quote's bar, where a row
        // under the quote said six of its seven words again.
        if view.changes == Some(id) && !thread.now.is_empty() && thread.earlier.is_none() {
            let changes = cellix_wire::review::threads::word_changes(&thread.quote, &thread.now);
            let rows = diff_rows(changes, width - QUOTE_IN, measure);
            out.extend(rows.into_iter().map(|row| Line::Diff(id, row)));
        } else {
            out.push(Line::Quote(id, quote, words));
        }
        let editing = draft.filter(|d| d.thread == Some(id) && d.editing && d.reply.is_none());
        // In a narrow pane a card is short until it's lit or being written on.
        let short = is_short(id, draft, view);
        // Its pictures are counted through its words and then its answers.
        let mut which = 0;
        let mut edit_end = None;
        match editing {
            Some(edit) => {
                draft_lines(edit, view, width, measure, &mut out);
                edit_end = Some(out.len());
                // Its own pictures are still counted, so its answers' keep their places.
                which += shown(&thread.text, view).1.len();
            }
            None if short => {
                // Two rows of its words, the second ending "…" where there's more.
                let (words, _) = shown(&thread.text, view);
                // Its Markdown as plain words: two rows of a table's pipes said nothing.
                let words = if view.markdown.is_markdown(&words) {
                    Cow::Owned(view.markdown.plain(&words, measure))
                } else {
                    words
                };
                let mut text = worded(&words, width, 100, measure);
                if text.len() > SHORT_ROWS {
                    text.truncate(SHORT_ROWS);
                    if let Some(last) = text.last_mut() {
                        last.text.push('\u{2026}');
                    }
                }
                out.extend(text.into_iter().map(|row| Line::Text(id, row)));
            }
            None => {
                let (words, pictures) = shown(&thread.text, view);
                let text = paged(&words, width, 100, (measure, view.markdown));
                let boxed = ends_in_a_box(&text) && !measure.in_cells();
                out.extend(text.into_iter().map(|row| Line::Text(id, row)));
                if boxed {
                    out.push(Line::Gap);
                }
                picture_lines(id, &pictures, &mut which, (view, width), &mut out);
            }
        }
        let posting = posting_of(thread, view);
        // Under its words, what Validate said of it, then Polish's words for it, each in a box
        // with its buttons; or what either is doing, or why it said nothing. Both are said of
        // the words as they are: once they change, neither is shown.
        if !short && editing.is_none() {
            let said = Said {
                id,
                reply: None,
                text: &thread.text,
                validation: thread.validation.as_ref(),
                polished: thread.polished.as_ref(),
            };
            check_boxes(&said, view, width, measure, &mut out);
        }
        // Where a post failed, why, in the agent's words or a sign-in's, in the error's
        // colour, across the card as small words go. The pill and the bar say a post is under
        // way, so the card doesn't say it a third time.
        // One that may have been posted says so on a short card too, as its Retry is there.
        let doubted = matches!(posting, Some(PostState::Doubted(_)));
        if let Some(said) = unposted_why(thread.remote.as_ref()).filter(|_| !short || doubted) {
            let room = small_width(width, measure);
            out.extend(wrap(&said, room, measure).into_iter().map(Line::Failure));
        }
        if short && posting.is_some() {
            out.extend(short_replies(thread, width, measure));
        }
        let answers = thread.replies.len();
        // The last word a rewrite: it's for the reviewer to apply or not, with its own buttons.
        let deciding = !short
            && !thread.resolved
            && thread
                .replies
                .last()
                .is_some_and(|r| rewrite(&r.text).is_some());
        // Whether a reply's own buttons, laid out here, open the doc.
        let mut opened = false;
        for (n, reply) in thread.replies.iter().enumerate().filter(|_| !short) {
            // A verdict reads as one: its word on a chip, who said it, then why.
            let (word, author, body) = reply_parts(reply);
            // The pill at the card's top says "Addressed by" while that's the last word, so
            // the answer's chip doesn't say it again: one card said "Addressed" twice.
            let pill_says = n + 1 == answers && thread.addressed_by().is_some();
            let word = word.filter(|word| !(pill_says && word == ADDRESSED_WORD));
            let author = match age(reply.at, view.now) {
                Some(ago) => format!("{author} · {ago}"),
                None => author,
            };
            // The reviewer's reply on a remote doc says where it stands, as a comment's
            // pill does.
            let sent = reply_posting(reply, &thread.file, view);
            let author = match sent {
                Some(PostState::Draft) => format!("{author} \u{b7} Draft"),
                Some(PostState::Posting) => format!("{author} \u{b7} Posting\u{2026}"),
                Some(PostState::Doubted(_)) => format!("{author} \u{b7} {MAYBE_POSTED}"),
                Some(PostState::Failed) => format!("{author} \u{b7} Not posted"),
                Some(PostState::Posted) if reply.author == YOU => format!("{author} \u{b7} Posted"),
                _ => author,
            };
            out.push(Line::Answer(id, word, author, n, reply.author == YOU));
            let (words, pictures) = answer_shown(reply, &body, view);
            // Being changed: what's written stands in its place, in the same box a reply is
            // written in; Save and Cancel take the card's buttons' place, as a comment's do.
            let changing =
                draft.filter(|d| d.thread == Some(id) && d.editing && d.reply == Some(n));
            if let Some(edit) = changing {
                draft_lines(edit, view, width, measure, &mut out);
                edit_end = Some(out.len());
                which += pictures.len();
                continue;
            }
            // A rewrite still to be decided stands in a box of its own over its buttons.
            if deciding && n + 1 == answers {
                let room = width - box_padding(measure) * 2.0;
                // At the size they're set at, as an answer's are.
                let text = worded(&words, room, SMALL, measure);
                out.extend(text.into_iter().map(|row| Line::Proposed(id, row)));
                continue;
            }
            // At the size an answer is set at: measured at the card's own size, its rows ended
            // a tenth of the card short, and a long word broke where it would have fitted.
            let text = paged(&words, width, SMALL, (measure, view.markdown));
            let boxed = ends_in_a_box(&text) && !measure.in_cells();
            out.extend(text.into_iter().map(|row| Line::Reply(id, row)));
            if boxed {
                out.push(Line::Gap);
            }
            picture_lines(id, &pictures, &mut which, (view, width), &mut out);
            // Not on the doc yet: why a post failed, and the buttons that post it or copy it.
            if let Some(said) = unposted_why(reply.remote.as_ref()) {
                out.extend(
                    wrap(&said, small_width(width, measure), measure)
                        .into_iter()
                        .map(Line::Failure),
                );
            }
            // The reviewer's own reply has Validate and Polish as a comment does, with what they
            // said under its words, and Post Reply and Copy where it's for a remote doc.
            if reply.author == YOU && !thread.resolved {
                let said = Said {
                    id,
                    reply: Some(n),
                    text: &reply.text,
                    validation: reply.validation.as_ref(),
                    polished: reply.polished.as_ref(),
                };
                check_boxes(&said, view, width, measure, &mut out);
                let rows = reply_post_rows(sent, width, measure).len();
                out.extend((0..rows).map(|row| Line::ReplyPost(id, n, sent, row)));
                opened |= sent == Some(PostState::Doubted(true));
                // A posted reply is the doc's: nothing here changes its words there, so
                // Polish is for it before it's posted.
                if sent == Some(PostState::Posted) {
                    out.push(Line::Status(POSTED_REPLY_NOTE.to_string()));
                }
                // Air before the line that parts it from the next reply.
                if n + 1 < answers {
                    out.push(Line::Gap);
                }
            }
        }
        // A suggestion is the agent's own, so there's nothing to wait for. What no agent has
        // yet says how it gets to one, so nobody wonders whether it went.
        // A suggestion asked about is waited on like the reviewer's own comment.
        let asked_about = !suggested || thread.replies.iter().any(|r| r.author == YOU);
        // A short card says what it waits on once it's lit.
        let waiting = !short && asked_about && !thread.resolved && thread.waiting_answer();
        let unsent = view.unsent.is_some_and(|unsent| unsent.has(id));
        // Sent, and waiting on the agent's answer.
        let sent = asked_about
            && !thread.resolved
            && thread.waiting_answer()
            && !(thread.waiting() || unsent)
            && thread.all_told();
        if waiting && (thread.waiting() || unsent) {
            // Asked of an agent outside the pane, it goes with that one's next prompt.
            let goes = if thread.asked { Goes::Later } else { view.goes };
            let note = wrap(&goes_note(goes, agent), width, measure);
            out.extend(note.into_iter().map(Line::Status));
        } else if waiting && thread.all_told() && !agent.is_empty() {
            out.push(Line::Status(format!("Waiting for {agent}…")));
        }
        if let Some(reply) = draft.filter(|d| d.thread == Some(id) && !d.editing) {
            draft_lines(reply, view, width, measure, &mut out);
        }
        if deciding {
            // Its marks would stand in the code of a cell, which runs (#311, #333).
            let suggests = !thread.file.ends_with(".ipynb");
            let rows = rewrite_rows(width, suggests, measure).len();
            out.extend((0..rows).map(|row| Line::Rewrite(id, row, suggests)));
        }
        // While it's answered or changed its own buttons give way to the two that send
        // what's being written or drop it: one thing is being done to it at a time.
        let writing = draft.filter(|d| d.thread == Some(id));
        // On a remote doc, by where it stands; resolved there, it's answered still.
        let deck = match posting {
            // Each reply that may have been posted has its own, beside its warning and its
            // Retry; the card's plain one, to the same place, gives way (claude-1).
            Some(posting @ (PostState::Posted | PostState::Theirs)) if opened => {
                Some(Deck::Opened(posting))
            }
            Some(posting) => Some(Deck::Remote(posting)),
            None if thread.resolved || suggested || thread.addressed_by().is_some() => None,
            // Send is the card's one filled button until it has gone: while the card waits on
            // the agent's answer, filled, it invited sending twice (the ui-expert, 14 December).
            None => Some(Deck::Local(send_words(agent), !deciding && !sent)),
        };
        if let Some(written) = writing {
            let at = edit_end.unwrap_or(out.len());
            if at < out.len() {
                out.insert(at, Line::Gap);
            }
            let following = out.len() - at;
            out.insert(
                at,
                Line::Send(id, send_label(written, posting.is_some()), following),
            );
        } else if let Some(deck) = deck {
            let rows = deck_labels(deck, short, width, measure).rows.len().max(1);
            out.extend((0..rows).map(|row| Line::Deck(id, deck, row)));
        } else {
            out.push(if thread.resolved {
                Line::Reopen(id)
            } else if suggested {
                Line::Choices(id)
            } else {
                Line::Addressed(id)
            });
        }
        out.push(Line::Gap);
    }
    // A kind none of them is: say so, and how to list them all again.
    if let Some(kind) = view.kind.filter(|_| listed == 0 && !threads.is_empty()) {
        let none = format!("No {kind} comments. Press {kind} again to list them all.");
        out.extend(
            wrap(&none, hint_width, measure)
                .into_iter()
                .map(Line::EmptyHint),
        );
        out.push(Line::Gap);
    }
    if resolved.0 > 0 && !unfolded {
        out.push(Line::Resolved(resolved.0, false));
        out.push(Line::Gap);
    }
    out
}

/// The head of a remote doc's comments, over `head_width` columns, by how many of the reviewer's
/// are posted, being posted, maybe posted and drafts, and how many are others': on one row
/// where both fit with air between them, else the others' on a row of their own. Drawn over
/// each other, neither count could be read (codex-review).
fn remote_head(
    head_width: f32,
    (posted, posting, unsure, drafts, others): (usize, usize, usize, usize, usize),
    measure: &dyn Measure,
) -> Vec<Line> {
    let mut yours = vec![format!("Yours: {posted} posted")];
    if posting > 0 {
        yours.push(format!("{posting} posting"));
    }
    if unsure > 0 {
        yours.push(format!("{unsure} unsure"));
    }
    yours.push(format!(
        "{drafts} {}",
        if drafts == 1 { "draft" } else { "drafts" }
    ));
    // As it's drawn: from a card's words' edge to its other, inside the head's own.
    let width = head_width - 2.0 * crate::measures::card_inset(measure);
    let columns = |words: &str| {
        // The cells hold a letter each, whatever is painted over them.
        measure
            .width(words, small())
            .max(words.chars().count() as f32)
    };
    let mut rows: Vec<String> = Vec::new();
    for count in yours {
        match rows.last_mut() {
            Some(row) if columns(&format!("{row} \u{b7} {count}")) <= width => {
                row.push_str(&format!(" \u{b7} {count}"));
            }
            _ => rows.push(count),
        }
    }
    let theirs = format!("Others: {others}");
    let last = rows.pop().unwrap_or_default();
    let mut out: Vec<Line> = (rows.into_iter())
        .map(|row| Line::RemoteHead(row, None))
        .collect();
    if columns(&last) + 2.0 + columns(&theirs) <= width {
        out.push(Line::RemoteHead(last, Some(theirs)));
    } else {
        out.push(Line::RemoteHead(last, None));
        out.push(Line::RemoteHead(String::new(), Some(theirs)));
    }
    out
}

/// The bulk button and its action must agree, including after a filter change.
pub fn listed_for_check(t: &Thread, view: View, kind: cellix_wire::comments::CheckKind) -> bool {
    use cellix_wire::comments::CheckKind;
    let (wanted, pending) = match kind {
        CheckKind::Validate => (wants_validation(t), view.validate),
        CheckKind::Polish => (wants_polish(t), view.polish),
    };
    wanted
        && view.kind.is_none_or(|kind| t.kind == kind)
        && !pending.is_some_and(|p| matches!(p.get(&(t.id, None)), Some(Pending::Running(_))))
}

/// The row at the top of the pane that acts on many comments at once: Validate All and Polish
/// All where a comment of the reviewer's has nothing from them yet, and on a remote doc Post
/// All Drafts where there's a draft; or, while one of them goes, how far it's got. A press on
/// a kind's pill lists only that kind, and the buttons act on what's listed: what a press
/// acts on is what the pane shows. As many labels as fit `head_width` share a row, the rest
/// flow to another, as a card's buttons do.
fn bulk_line(
    head_width: f32,
    open: &[&Thread],
    remote: bool,
    view: View,
    measure: &dyn Measure,
) -> Vec<Line> {
    if let Some((doing, started, total, stop)) = view.bulk {
        return vec![Line::BulkRun(format!("{doing} {started} of {total}"), stop)];
    }
    let listed = |t: &&&Thread| view.kind.is_none_or(|kind| t.kind == kind);
    use cellix_wire::comments::CheckKind;
    let mut labels = Vec::new();
    if open
        .iter()
        .any(|t| listed_for_check(t, view, CheckKind::Validate))
    {
        labels.push(VALIDATE_ALL);
    }
    if open
        .iter()
        .any(|t| listed_for_check(t, view, CheckKind::Polish))
    {
        labels.push(POLISH_ALL);
    }
    if remote && open.iter().filter(listed).any(|t| t.unposted()) {
        labels.push(POST_ALL);
    }
    if labels.is_empty() {
        return Vec::new();
    }
    // The head's span in cells, as the buttons are laid out in cells on every tier.
    let room = head_width.floor() as u16;
    let wide = |label: &'static str| button_cells(label, measure).chars().count() as u16;
    let mut rows = Vec::new();
    let mut row: Vec<&'static str> = Vec::new();
    let mut used = 0u16;
    for label in labels {
        let more = if row.is_empty() { 0 } else { BUTTON_GAP };
        if used + more + wide(label) > room && !row.is_empty() {
            rows.push(Line::Bulk(std::mem::take(&mut row)));
            used = 0;
        }
        row.push(label);
        used += more + wide(label);
    }
    rows.push(Line::Bulk(row));
    rows
}

/// Those buttons as (label, cells, start column), from where the list's head starts.
fn bulk_row(area: Rect, labels: &[&'static str], measure: &dyn Measure) -> Vec<Placed> {
    let mut x = head(area);
    labels
        .iter()
        .map(|label| {
            let cells = button_cells(label, measure);
            let at = x;
            x += cells.chars().count() as u16 + BUTTON_GAP;
            (*label, cells, at)
        })
        .collect()
}

/// Stop, at the row's end where the cards end, as (cells, start column).
fn bulk_stop(area: Rect, view: View, measure: &dyn Measure) -> (String, u16) {
    end_button(STOP, area, view, measure)
}

/// A button of the head's row at its end, where the cards end.
fn end_button(label: &str, area: Rect, view: View, measure: &dyn Measure) -> (String, u16) {
    let cells = button_cells(label, measure);
    let (end, _) = head_end(area, view);
    let x = end.saturating_sub(cells.chars().count() as u16);
    (cells, x)
}

/// How long ago something written at `at` was, as a card says it: "now", "5 min", "2 h",
/// "3 d". None where when it was written isn't known.
pub fn age(at: u64, now: u64) -> Option<String> {
    if at == 0 {
        return None;
    }
    let ago = now.saturating_sub(at);
    Some(match ago {
        0..60 => "now".to_string(),
        60..3600 => format!("{} min", ago / 60),
        3600..86400 => format!("{} h", ago / 3600),
        _ => format!("{} d", ago / 86400),
    })
}

/// Where each kind's pill stands on its row, as its kind and the columns it starts and ends.
/// `picked` is the kind listed alone, whose pill has room for its ×.
fn pills(
    area: Rect,
    kinds: &[(&'static str, usize)],
    picked: Option<&str>,
    measure: &dyn Measure,
) -> Vec<(&'static str, f32, f32)> {
    let mut x = f32::from(head(area));
    kinds
        .iter()
        .map(|(kind, count)| {
            let width = coverage_width(kind, *count, picked == Some(*kind), measure);
            let at = x;
            x += width + PILL_GAP;
            (*kind, at, at + width)
        })
        .collect()
}

/// What the button for resolved comments says, and then what it says the other way: the
/// count stays, so it's as wide folded as unfolded.
fn resolved_labels(count: usize, shown: bool) -> [String; 2] {
    let (show, hide) = (
        format!("Show {count} resolved"),
        format!("Hide {count} resolved"),
    );
    if shown { [hide, show] } else { [show, hide] }
}

/// That button's cells and start column.
fn resolved_button(area: Rect, count: usize, shown: bool, measure: &dyn Measure) -> (String, u16) {
    let labels = resolved_labels(count, shown);
    let labels = [labels[0].as_str(), labels[1].as_str()];
    control(area, &labels, Chevron::Unfolds(shown), measure)
}

/// The buttons under a rewrite, a row at a time, flowing left to right: as many on a row
/// as fit a card `width` wide, the rest on the next. Accept Rewrite, the filled one, stands
/// first. Kept alone on a narrow card's first row, it had 400 px free beside it. Apply as
/// Suggestion is among them only where the file `suggests`.
fn rewrite_rows(width: f32, suggests: bool, measure: &dyn Measure) -> Vec<Vec<&'static str>> {
    let mut rows: Vec<Vec<&'static str>> = Vec::new();
    let mut used = 0.0;
    for label in REWRITE {
        if label == APPLY_REWRITE && !suggests {
            continue;
        }
        let wide = button_cells(label, measure).chars().count() as f32;
        let gap = f32::from(BUTTON_GAP);
        match rows.last_mut() {
            Some(row) if used + gap + wide <= width + 1.0 => {
                row.push(label);
                used += gap + wide;
            }
            _ => {
                rows.push(vec![label]);
                used = wide;
            }
        }
    }
    rows
}

/// The comment and the reply a row of the cards is part of: its answer's line, its words, its
/// pictures, by the answer's line over them.
fn reply_of(all: &[Line], row: usize) -> Option<(u32, usize)> {
    let mut at = row;
    loop {
        match all.get(at)? {
            Line::Answer(id, _, _, n, _) => return Some((*id, *n)),
            Line::Reply(..) | Line::Picture { .. } | Line::Proposed(..) => {
                at = at.checked_sub(1)?
            }
            _ => return None,
        }
    }
}

/// A reply's Edit and Delete, or only Delete for an agent's, at the end of the line that says
/// who wrote it, as (label, cells, start column), with how far right of their cells they're
/// painted; the "⋯" in their place where they'd reach the author's words.
fn reply_edits(
    area: Rect,
    (author, own): (&str, bool),
    view: View,
    measure: &dyn Measure,
) -> (Vec<(&'static str, String, u16)>, f32) {
    let labels: &[&'static str] = if own { &EDITS } else { &EDITS[1..] };
    let a = across(area, view, measure);
    let said = a.text + measure.width(author, small()) + f32::from(BUTTON_GAP);
    let (placed, nudge) = edits(area, (labels, false), view, measure);
    let fits = placed
        .first()
        .is_some_and(|(_, _, x)| f32::from(*x) >= said);
    if fits {
        (placed, nudge)
    } else {
        edits(area, (&[MORE], false), view, measure)
    }
}

/// Columns either side of a plain-word button's letters, for its wash under the pointer.
const PLAIN_ROOM: f32 = 0.5;
/// Columns between two of them.
const PLAIN_GAP: u16 = 1;

/// The cells a button of plain words takes: Edit and Delete, the least of a card's actions,
/// and the "⋯" in their place.
fn plain_cells(label: &str, measure: &dyn Measure) -> String {
    if measure.in_cells() {
        return format!(" {label} ");
    }
    " ".repeat(plain_width(label, measure).ceil().max(2.0) as usize)
}

/// How wide what a plain-word button shows is, in columns: its words, or the "⋯"'s mark.
fn plain_shown(label: &str, measure: &dyn Measure) -> f32 {
    if label == MORE && !measure.in_cells() {
        // Its dots take the middle 16 of the 24 its square is drawn to.
        return icon_columns(MORE_MARK, measure) * 16.0 / 24.0;
    }
    let font = Font {
        size: BUTTON_TEXT,
        ..Font::default()
    };
    measure.width(label, font)
}

/// That and the room either side of it.
fn plain_width(label: &str, measure: &dyn Measure) -> f32 {
    plain_shown(label, measure) + PLAIN_ROOM * 2.0
}

/// How tall the square the "⋯" is drawn in is, in rows.
const MORE_MARK: f32 = 0.6;

/// How wide an icon `tall` rows tall is on screen, in columns: the painter sizes an icon by
/// the line words are set for, not the row.
fn icon_columns(tall: f32, measure: &dyn Measure) -> f32 {
    measure.cell_pixels().map_or(tall * 2.0, |(wide, high)| {
        tall * high as f32 / measure.row_air().max(1.0) / wide.max(1) as f32
    })
}

/// Edit and Delete, or the "⋯", as (label, cells, start column), ending at the card's right,
/// so they stand apart from what answers the comment; and how far right of their cells
/// they're painted, so what the last shows ends on the card's right column, `CARD_INSET` in:
/// its words or dots, or its box where it's `boxed`.
fn edits(
    area: Rect,
    (labels, boxed): (&[&'static str], bool),
    view: View,
    measure: &dyn Measure,
) -> (Vec<(&'static str, String, u16)>, f32) {
    let last = labels.last().copied().unwrap_or_default();
    let slack = match boxed {
        true => 0.0,
        false => {
            (plain_cells(last, measure).chars().count() as f32 - plain_shown(last, measure)) / 2.0
        }
    };
    let (mut end, nudge) = cell_of(across(area, view, measure).end + slack);
    let mut placed = Vec::new();
    for label in labels.iter().rev() {
        let cells = plain_cells(label, measure);
        let x = end.saturating_sub(cells.chars().count() as u16);
        placed.push((*label, cells, x));
        end = x.saturating_sub(PLAIN_GAP);
    }
    placed.reverse();
    (placed, nudge)
}

/// What the row over the comments says of the document's suggestions: how many, or which
/// of them the caret is in.
fn suggestions_said(count: usize, at: Option<usize>) -> String {
    match (count, at) {
        (_, Some(at)) => format!("Suggestion {} of {count}", at + 1),
        (1, None) => "1 suggestion".to_string(),
        (_, None) => format!("{count} suggestions"),
    }
}

/// Accept All, Reject All and Next as (label, cells, start column): at the right of the
/// row, ending where Check My Review under them does.
fn settle_buttons(
    area: Rect,
    view: View,
    measure: &dyn Measure,
) -> Vec<(&'static str, String, u16)> {
    let (cells, x) = check_button(area, view, measure);
    let mut end = x + cells.chars().count() as u16;
    let mut placed: Vec<_> = SETTLE
        .iter()
        .rev()
        .map(|label| {
            let cells = button_cells(label, measure);
            let x = end.saturating_sub(cells.chars().count() as u16);
            end = x.saturating_sub(BUTTON_GAP);
            (*label, cells, x)
        })
        .collect();
    placed.reverse();
    placed
}

/// The same three on a row of their own, from where the list's head starts.
fn settle_row(area: Rect, measure: &dyn Measure) -> Vec<(&'static str, String, u16)> {
    let mut x = head(area);
    SETTLE
        .iter()
        .map(|label| {
            let cells = button_cells(label, measure);
            let at = x;
            x += cells.chars().count() as u16 + BUTTON_GAP;
            (*label, cells, at)
        })
        .collect()
}

/// What the button that sends what waits says: how many, and to whom.
fn deliver_label(count: usize, agent: &str) -> String {
    format!("Send {count} to {agent}")
}

/// That button, under Check My Review and ending where it does, as (padded cells, start
/// column): the two the pane's actions, one over the other.
fn deliver_button(
    area: Rect,
    (count, agent): (usize, &str),
    view: View,
    measure: &dyn Measure,
) -> (String, u16) {
    let cells = button_cells(&deliver_label(count, agent), measure);
    let width = cells.chars().count() as u16;
    let (check, x) = check_button(area, view, measure);
    let end = x + check.chars().count() as u16;
    (cells, end.saturating_sub(width).max(head(area)))
}

/// Check My Review, at the right of its row, as (padded cells, start column). In pixels it
/// has room for the agent's icon before its words. It ends where the cards end, and is
/// painted as far past its cells as they are (`head_end`).
fn check_button(area: Rect, view: View, measure: &dyn Measure) -> (String, u16) {
    let mut cells = button_cells(CHECK, measure);
    if !measure.in_cells() {
        cells.push_str(&" ".repeat(CHECK_ICON as usize));
    }
    let width = cells.chars().count() as u16;
    let (end, _) = head_end(area, view);
    let x = end.saturating_sub(width).max(area.x + SIDE);
    (cells, x)
}

/// The cells a button takes: its letters and a space either side where every letter is a
/// cell, since a card's buttons are filled there, and in pixels the room every button has.
pub fn button_cells(label: &str, measure: &dyn Measure) -> String {
    let padding = " ".repeat(BUTTON_PADDING);
    if measure.in_cells() {
        return format!("{padding}{label}{padding}");
    }
    crate::measures::button_cells(label, measure)
}

fn row_of(
    area: Rect,
    labels: &[&'static str],
    measure: &dyn Measure,
) -> Vec<(&'static str, String, u16)> {
    let mut x = area.x + SIDE + 1;
    labels
        .iter()
        .map(|label| {
            // Room for its mark before its words, where it has one and marks are painted.
            let cells = chip_cells(label, measure);
            let at = x;
            x += cells.chars().count() as u16 + BUTTON_GAP;
            (*label, cells, at)
        })
        .collect()
}

/// The furthest a panel `height` rows tall scrolls over `rows` of comments: the last card
/// whole, with the air under it.
fn last_of(rows: usize, height: u16) -> usize {
    (rows + 1).saturating_sub(height as usize)
}

/// The furthest the panel scrolls with what it shows.
pub fn last_top(area: Rect, shown: Shown, measure: &dyn Measure) -> usize {
    let width = text_width(area, shown.4, measure);
    last_of(lines(shown, width, measure).len(), area.h)
}

/// The byte of what's being written that a press or a drag at `x`, with its fraction of a
/// column, on row `y` stands at: the nearer edge of the letter there, on the row pressed. Only
/// on its rows unless `clamp`, as a drag that's left them: then over them is its start and
/// under them its end.
pub fn input_place(
    area: Rect,
    shown: Shown,
    top: usize,
    (x, y): (f32, u16),
    measure: &dyn Measure,
    clamp: bool,
) -> Option<usize> {
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let rows: Vec<(usize, &str, usize)> = all
        .iter()
        .enumerate()
        .filter_map(|(i, line)| match line {
            Line::Input(text, _, _, start) => Some((i, text.as_str(), *start)),
            _ => None,
        })
        .collect();
    let (first, last) = (rows.first()?, rows.last()?);
    let row = top as isize + y as isize - area.y as isize;
    let a = across(area, shown.4, measure);
    let found = rows.iter().find(|(i, ..)| *i as isize == row);
    let (_, text, start) = match found {
        Some(found) if clamp || (x >= a.text && x < a.end) => *found,
        _ if !clamp => return None,
        _ if row < first.0 as isize => return Some(first.2),
        _ if row > last.0 as isize => return Some(last.2 + last.1.len()),
        _ => return None,
    };
    let begin = a.text + field_pad(measure);
    let mut edge = if measure.in_cells() {
        f32::from(cell_of(begin).0)
    } else {
        begin
    };
    let advances = measure.advances(text, Font::default());
    let mut letters = 0;
    for advance in advances.iter() {
        if x < edge + advance / 2.0 {
            break;
        }
        edge += advance;
        letters += 1;
    }
    let at = text
        .char_indices()
        .nth(letters)
        .map_or(text.len(), |(at, _)| at);
    Some(start + at)
}

/// What a press at column `fine_x`, row `y` lands on. `fine_x` is the column with its
/// fraction, where the terminal says, and `fine_y` the row, its middle where it doesn't.
pub fn hit(
    area: Rect,
    shown: Shown,
    top: usize,
    (fine_x, y, fine_y): (f32, u16, f32),
    measure: &dyn Measure,
) -> Option<Hit> {
    let x = fine_x as u16;
    let width = text_width(area, shown.4, measure);
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let mut row = top + y.checked_sub(area.y)? as usize;
    // A control on the pane's last row isn't painted, as it would stand past its foot.
    if cut_at_foot(&all, (row, y), area, measure) {
        return None;
    }
    // A control painted part of a row down is pressed where it's painted: not on the top
    // of its own row, and on the top of the row under it.
    let within = (fine_y - f32::from(y)).clamp(0.0, 1.0);
    // The foot of a card's button is in the row under its own, where another may stand at the
    // same columns: a press on the foot of Open in Doc was Retry's under it, and posted what
    // may have been posted (codex-review). It's the button's over it, or nothing: those of
    // this row are painted further down.
    if within < actions_foot(measure) {
        let over = row.checked_sub(1).and_then(|over| all.get(over));
        if y > area.y && over.is_some_and(is_dropped) {
            let middle = (fine_x, y - 1, f32::from(y) - 0.5);
            if let Some(pressed) = hit(area, shown, top, middle, measure) {
                return Some(pressed);
            }
        }
        if all.get(row).is_some_and(is_dropped) {
            return None;
        }
    }
    // The top of one that's lifted is in the row over its own: Send's was Check My Review's.
    let lifted = matches!(all.get(row + 1), Some(Line::Check(..) | Line::Deliver(_)));
    if lifted && within > 1.0 - lifted_top(measure) {
        // Past the pane's foot it isn't drawn, and what's empty there presses nothing: it was
        // Send's, never shown (codex-review).
        if y + 1 >= area.bottom() {
            return None;
        }
        row += 1;
    }
    if within < control_drop(&all, row, measure) {
        return None;
    }
    if let Some(over) = row.checked_sub(1)
        && within < control_drop(&all, over, measure)
    {
        row = over;
    }
    let view = shown.4;
    let a = across(area, view, measure);
    let nudge = actions_nudge(area, view, measure);
    match all.get(row)? {
        Line::Deck(id, deck, row) => {
            let short = is_short(*id, shown.1, view);
            let (rows, at_end) = deck_rows(area, (*deck, short), view, measure);
            let pressed = rows
                .into_iter()
                .nth(*row)?
                .into_iter()
                .enumerate()
                .find(|(index, (label, cells, at))| {
                    let by = match ends_row(label, *deck, (*row, *index)) {
                        true => at_end,
                        false => nudge,
                    };
                    on_button(fine_x, (cells, *at), by)
                })
                .map(|(_, placed)| placed);
            Some(deck_hit(pressed?.0, *id))
        }
        Line::ReplyPost(id, n, posting, row) => {
            let labels = reply_post_rows(*posting, width, measure)
                .into_iter()
                .nth(*row)?;
            let pressed = row_of(area, &labels, measure)
                .into_iter()
                .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            Some(match pressed?.0 {
                OPEN_IN_DOC => Hit::OpenInDoc(*id),
                COPY => Hit::CopyWords(*id, Some(*n)),
                VALIDATE => Hit::Validate(*id, Some(*n)),
                POLISH => Hit::Polish(*id, Some(*n)),
                _ => Hit::Post(*id, Some(*n)),
            })
        }
        Line::BoxChoice(id, boxed, reply) => {
            let pressed = box_row(area, *boxed, measure)
                .into_iter()
                .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            Some(match pressed?.0 {
                USE_THIS => Hit::UsePolish(*id, *reply),
                DISMISS => Hit::DismissValidation(*id, *reply),
                _ => Hit::KeepMine(*id, *reply),
            })
        }
        Line::BoxHead(id, ..) | Line::BoxRow(id, ..) | Line::Replies(id, ..) => {
            Some(Hit::Open(*id))
        }
        Line::Send(_, label, _) => {
            let pressed = row_of(
                area,
                &[label, CANCEL][usize::from(view.draft_hint.is_some())..],
                measure,
            )
            .into_iter()
            .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            match pressed?.0 {
                CANCEL => Some(Hit::Cancel),
                _ => Some(Hit::Send),
            }
        }
        Line::Choices(id) => {
            let pressed = row_of(area, &CHOICES, measure)
                .into_iter()
                .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            match pressed?.0 {
                "Keep" => Some(Hit::Keep(*id)),
                "Reply" => Some(Hit::Reply(*id)),
                _ => Some(Hit::Dismiss(*id)),
            }
        }
        Line::Rewrite(id, row, suggests) => {
            let labels = rewrite_rows(width, *suggests, measure)
                .into_iter()
                .nth(*row)?;
            let pressed = row_of(area, &labels, measure)
                .into_iter()
                .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            match pressed?.0 {
                ACCEPT_REWRITE => Some(Hit::AcceptRewrite(*id)),
                APPLY_REWRITE => Some(Hit::Apply(*id)),
                _ => Some(Hit::Decline(*id)),
            }
        }
        Line::Check(..) => {
            let (cells, at) = check_button(area, view, measure);
            on_button(fine_x, (&cells, at), head_nudge(area, view, measure)).then_some(Hit::Check)
        }
        line @ (Line::Suggestions(_, _, true) | Line::Settle) => {
            let placed = if matches!(line, Line::Settle) {
                settle_row(area, measure)
            } else {
                settle_buttons(area, view, measure)
            };
            let pressed = placed
                .into_iter()
                .find(|(_, cells, at)| x >= *at && x < at + cells.chars().count() as u16);
            match pressed?.0 {
                "Accept All" => Some(Hit::AcceptAll),
                "Reject All" => Some(Hit::RejectAll),
                _ => Some(Hit::NextSuggestion),
            }
        }
        Line::Bulk(labels) => {
            let pressed = bulk_row(area, labels, measure)
                .into_iter()
                .find(|(_, cells, at)| x >= *at && x < at + cells.chars().count() as u16);
            Some(match pressed?.0 {
                VALIDATE_ALL => Hit::ValidateAll,
                POLISH_ALL => Hit::PolishAll,
                _ => Hit::PostAll,
            })
        }
        Line::BulkRun(_, true) => {
            let (cells, at) = bulk_stop(area, view, measure);
            (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::StopAll)
        }
        Line::Undone(_) => {
            let (cells, at) = end_button(UNDO, area, view, measure);
            (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::Undo)
        }
        Line::Choose(_, button) => {
            let (cells, at) = end_button(button, area, view, measure);
            (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::ChooseComments)
        }
        Line::Deliver(count) => {
            let (cells, at) = deliver_button(area, (*count, shown.2), view, measure);
            on_button(fine_x, (&cells, at), head_nudge(area, view, measure)).then_some(Hit::SendAll)
        }
        Line::Sort(addressed) => {
            if let Some((cells, at)) = resolve_all(area, (*addressed, view), measure)
                && x >= at
                && x < at + cells.chars().count() as u16
            {
                return Some(Hit::ResolveAddressed);
            }
            let (cells, at) = control(area, &[shown.4.sort.label()], Chevron::Opens, measure);
            (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::Sort)
        }
        Line::Addressed(id) => {
            let pressed = row_of(area, &ADDRESSED_BUTTONS, measure)
                .into_iter()
                .find(|(_, cells, at)| on_button(fine_x, (cells, *at), nudge));
            match pressed?.0 {
                "Resolve" => Some(Hit::Resolve(*id)),
                _ => Some(Hit::NotDone(*id)),
            }
        }
        Line::Tools => tools(area, view, measure)
            .into_iter()
            .find(|(_, at)| x >= *at && x < at + TOOL)
            .map(|(tool, _)| match tool {
                Tool::Quick(which) => Hit::Quick(which),
                Tool::Emoji => Hit::Emoji,
                Tool::Picture => Hit::AddPicture,
            }),
        Line::Picture {
            thread,
            which,
            name,
            ..
        } => {
            if *thread == DRAFT_PICTURE {
                return None;
            }
            // The picture opens itself; the card beside it goes to the comment's place.
            let figure = view.pictures.and_then(|pictures| pictures.get(name))?;
            let (left, (wide, _)) = picture_place(area, (*thread, view), figure, measure);
            let at = f32::from(x) + 0.5;
            if at >= left && at < left + wide {
                Some(Hit::Picture(*thread, *which))
            } else {
                Some(Hit::Open(*thread))
            }
        }
        Line::Suggest(found) => {
            let at = f32::from(x) + 0.5;
            suggest_spots((a.text + SUGGEST_LEAD, a.end), found, measure)
                .into_iter()
                .position(|(from, wide)| at >= from && at < from + wide)
                .map(Hit::Suggested)
        }
        Line::File(opens, ..) => opens.map(Hit::File),
        Line::Kinds(kinds) => {
            let at = f32::from(x) + 0.5;
            chips(a.text, kinds, measure)
                .into_iter()
                .find(|(_, from, to)| at >= *from && at < *to)
                .map(|(kind, ..)| Hit::DraftKind(kind))
        }
        Line::Coverage(kinds) => {
            let at = f32::from(x) + 0.5;
            pills(area, kinds, shown.4.kind, measure)
                .into_iter()
                .find(|(_, from, to)| at >= *from && at < *to)
                .map(|(kind, ..)| Hit::Kind(kind))
        }
        Line::Reopen(id) => {
            let (_, cells, at) = row_of(area, &REOPEN, measure).pop()?;
            on_button(fine_x, (&cells, at), nudge).then_some(Hit::Reopen(*id))
        }
        Line::Resolved(count, shown) => {
            let (cells, at) = resolved_button(area, *count, *shown, measure);
            (x >= at && x < at + cells.chars().count() as u16).then_some(Hit::ToggleResolved)
        }
        Line::Text(id, text) | Line::Reply(id, text) | Line::Proposed(id, text) => {
            // A link takes the click; anywhere else on the row goes to the comment's place.
            let (from, size) = match all.get(row)? {
                Line::Reply(..) => (a.text, SMALL),
                Line::Proposed(..) => (a.text + box_padding(measure), SMALL),
                _ => (a.text, 100),
            };
            let parts = parts_of(&all);
            // How many links the comment's words and its answers before this part hold.
            let earlier = |(of, part): (u32, usize)| -> usize {
                (0..part)
                    .filter_map(|k| part_words(shown.0, (of, k), view))
                    .map(|words| link_spans(&words).len())
                    .sum()
            };
            // A row of Markdown: the link its glyph's place in the words is on.
            if let (Some(page), Some(part)) = (text.page.as_deref(), parts[row]) {
                let at = f32::from(x) + 0.5 - from;
                let place = page.source_at(at);
                let words = part_words(shown.0, part, view).unwrap_or_default();
                let spans = link_spans(&words);
                let link = place.and_then(|at| crate::markdown::link_span(&words, at, &spans));
                let index = link.and_then(|link| spans.iter().position(|span| *span == link));
                return Some(match index {
                    Some(index) => Hit::Link(*id, earlier(part) + index),
                    None => Hit::Open(*id),
                });
            }
            let Some(here) = link_at(text, (from, x), size, measure) else {
                return Some(Hit::Open(*id));
            };
            // Its place among all the comment's links: those in the parts before this one,
            // and those on this part's rows before this one.
            let before: usize = match parts[row] {
                Some(part) => {
                    let rows = (0..row).filter(|r| parts[*r] == Some(part));
                    let starting = |r: usize| match &all[r] {
                        Line::Text(_, text) | Line::Reply(_, text) | Line::Proposed(_, text) => {
                            text.starting()
                        }
                        _ => 0,
                    };
                    earlier(part) + rows.map(starting).sum::<usize>()
                }
                None => 0,
            };
            // A link that goes on from the row before is the last one that started.
            let started = text.links[..=here].iter().filter(|(.., on)| !on).count();
            Some(Hit::Link(*id, (before + started).saturating_sub(1)))
        }
        Line::Pill(id, text, _) if text.starts_with(CHANGED_SINCE) => {
            let from = a.text;
            let at = f32::from(x) + 0.5;
            let on = at >= from && at < from + pill_width(text, measure);
            Some(if on {
                Hit::Changes(*id)
            } else {
                Hit::Open(*id)
            })
        }
        Line::Header(id, _, _, Some((text, _))) if text.starts_with(CHANGED_SINCE) => {
            let from = a.end - pill_width(text, measure);
            let at = f32::from(x) + 0.5;
            Some(if at >= from {
                Hit::Changes(*id)
            } else {
                Hit::Open(*id)
            })
        }
        Line::Answer(id, _, author, n, own) => {
            let changing = shown.1.is_some_and(|d| d.thread == Some(*id) && d.editing);
            let placed = if changing {
                Vec::new()
            } else {
                reply_edits(area, (author, *own), view, measure).0
            };
            let pressed = placed
                .into_iter()
                .find(|(_, cells, at)| x >= *at && x < at + cells.chars().count() as u16);
            Some(match pressed.map(|(label, ..)| label) {
                Some("Edit") => Hit::EditReply(*id, *n),
                Some("Delete") => Hit::DeleteReply(*id, *n),
                Some(_) => Hit::ReplyMore(*id, *n),
                None => Hit::Open(*id),
            })
        }
        Line::Quote(id, ..) | Line::Diff(id, _) | Line::Pill(id, ..) | Line::Header(id, ..) => {
            Some(Hit::Open(*id))
        }
        _ => None,
    }
}

/// Where an agent's answer on a card ends, on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnswerEnd {
    /// Its comment, and which of the comment's replies it is.
    pub thread: u32,
    pub reply: usize,
    /// The row its last words are on, or its picture's foot.
    pub row: u16,
    /// An answer that's only a picture: where that stands, as much as is in the pane.
    pub picture: Option<Bounds>,
}

/// The list as it was drawn: its rows and which was at the pane's top. What's asked of a draw is
/// asked of these: laid out again, the list may be another by then, as a notice at its top
/// goes with time.
pub struct Drawn {
    rows: Rc<Vec<Line>>,
    top: usize,
}

impl Drawn {
    /// The agents' answers that end inside `area`, where the list was drawn: with their last
    /// words, not a blank row or a picture after them; with their picture where they're nothing
    /// else; with their verdict where there's no more, on its chip or, for Addressed, on the pill
    /// at the card's top. Who wrote it isn't what it says, nor are a card's frame and its buttons:
    /// an answer that shows nothing ends nowhere, and a short card has none.
    pub fn answers(&self, area: Rect, shown: Shown, measure: &dyn Measure) -> Vec<AnswerEnd> {
        let (threads, view) = (shown.0, shown.4);
        let (all, top) = (&self.rows, self.top);
        let seen = top..top + usize::from(area.h);
        /// An answer, by its comment and number.
        struct End<'a> {
            thread: u32,
            reply: usize,
            /// The row it ends on, if any.
            at: Option<usize>,
            /// Whether that row has words.
            worded: bool,
            /// The picture that starts there, where it has none.
            picture: Option<&'a str>,
        }
        let mut ends: Vec<End> = Vec::new();
        let mut open = false;
        // The pill that says a comment's last answer is that it was addressed, which that answer's
        // own chip leaves out.
        let mut pill = None;
        for (at, line) in all.iter().enumerate() {
            match line {
                Line::Header(id, _, _, Some((_, Words::Addressed)))
                | Line::Pill(id, _, Words::Addressed) => pill = Some((*id, at)),
                _ => {}
            }
            if let Line::Answer(id, word, _, n, own) = line {
                open = !own;
                if open {
                    let last = (threads.iter()).any(|t| t.id == *id && t.replies.len() == n + 1);
                    let said = pill.filter(|(of, _)| last && of == id);
                    ends.push(End {
                        thread: *id,
                        reply: *n,
                        at: word.as_ref().map(|_| at).or(said.map(|(_, at)| at)),
                        worded: false,
                        picture: None,
                    });
                }
                continue;
            }
            let Some(end) = ends.last_mut().filter(|_| open) else {
                continue;
            };
            match line {
                Line::Reply(id, text) | Line::Proposed(id, text)
                    if *id == end.thread && !text.trim().is_empty() =>
                {
                    (end.at, end.worded) = (Some(at), true);
                }
                Line::Picture {
                    thread,
                    name,
                    row: 0,
                    ..
                } if *thread == end.thread && !end.worded => {
                    (end.at, end.picture) = (Some(at), Some(name.as_str()));
                }
                _ => {}
            }
        }
        let row_of = |at: usize| area.y + (at - top) as u16;
        (ends.into_iter())
            .filter_map(|end| {
                let (thread, reply, at) = (end.thread, end.reply, end.at?);
                let figure = (end.picture)
                    .filter(|_| !end.worded)
                    .and_then(|name| view.pictures?.get(name));
                let Some(figure) = figure else {
                    return seen.contains(&at).then(|| AnswerEnd {
                        thread,
                        reply,
                        row: row_of(at),
                        picture: None,
                    });
                };
                // Its rows have air under it: it ends where it's painted to.
                let (left, (wide, tall)) = picture_place(area, (thread, view), figure, measure);
                let foot = at + ((PICTURE_DROP + tall).ceil() as usize).saturating_sub(1);
                if !seen.contains(&foot) {
                    return None;
                }
                let from = f32::from(area.y) + at as f32 - top as f32 + PICTURE_DROP;
                let cut = from.max(f32::from(area.y));
                Some(AnswerEnd {
                    thread,
                    reply,
                    row: row_of(foot),
                    picture: Some(Bounds::cells(left, cut, wide, from + tall - cut)),
                })
            })
            .collect()
    }
}

pub fn draw(
    grid: &mut Grid,
    area: Rect,
    shown: Shown,
    top: usize,
    hover: Option<(u16, u16)>,
    (measure, theme): (&dyn Measure, &Theme),
) -> Drawn {
    grid.fill(area, theme.sidebar);
    // A card is painted whole, and one half out of the pane would land on the bar under it.
    let begun = grid.painted_so_far();
    let width = text_width(area, shown.4, measure);
    let threads = shown.0;
    let shown_draft = shown.1;
    let shown_agent = shown.2;
    let view = shown.4;
    let all = lines(shown, width, measure);
    let top = top.min(last_of(all.len(), area.h));
    let (side, right) = (area.x + SIDE, area.right().saturating_sub(SIDE));
    let dim = Style {
        fg: theme.gutter.fg,
        ..theme.sidebar
    };
    let body = theme.sidebar;
    // Each card is drawn whole before what's on it, so text sits on top. A card is raised
    // over the pane, as a menu is over the page. A suggestion's is the same ground, with a
    // dashed edge until it's kept, so it reads as offered rather than chosen: the accent's
    // tint and edge are the lit card's alone. Tinted too, a suggestion under a lit card was
    // a shade from it (#2a2f38 beside #2d3440), and told apart by its dashes only.
    let card = theme.popup;
    let offered_edge = mix(theme.gutter.fg, card, 0.5);
    let row_y = |index: usize| area.y as f32 + index as f32 - top as f32;
    let shown = |y: f32, height: f32| y + height > area.y as f32 && y < area.bottom() as f32;
    // Where the cards stand across the pane and their words in them, `CARD_INSET` in from
    // every edge: their tops over their first words' capitals and their feet under their
    // buttons too.
    let a = across(area, view, measure);
    let (over, under) = crate::measures::card_air(ACTIONS_DROP, measure);
    // Each card's rows, so a short card shows its buttons while the pointer is on it.
    let mut cards: Vec<(usize, usize, u32)> = Vec::new();
    let mut start = None;
    for (index, line) in all.iter().enumerate() {
        match line {
            Line::Header(..) => start = Some(index),
            Line::Quote(..) if start.is_none() => start = Some(index),
            // A row of buttons with another under it is inside the card.
            Line::Deck(..) if matches!(all.get(index + 1), Some(Line::Deck(..))) => {}
            Line::Deck(..)
            | Line::Choices(_)
            | Line::Addressed(_)
            | Line::Reopen(_)
            | Line::Send(..) => {
                if let Some(first) = start.take() {
                    let index = match line {
                        Line::Send(_, _, following) => index + following,
                        _ => index,
                    };
                    let (y, height) = (row_y(first), (index - first + 1) as f32);
                    let bounds =
                        Bounds::cells(a.left, y - over, a.right - a.left, height + over + under);
                    let of = match line {
                        Line::Deck(id, ..) | Line::Choices(id) | Line::Addressed(id) => Some(*id),
                        Line::Reopen(id) | Line::Send(id, ..) => Some(*id),
                        _ => None,
                    };
                    if let Some(of) = of {
                        cards.push((first, index, of));
                    }
                    let lit = view.lit.is_some() && of == view.lit;
                    let (fill, edge) = if lit {
                        // The one whose words were pressed in the document.
                        (mix(theme.accent, card, 0.1), theme.accent)
                    } else if matches!(line, Line::Choices(_)) {
                        (card, offered_edge)
                    } else if matches!(
                        line,
                        Line::Deck(
                            _,
                            Deck::Remote(
                                PostState::Draft | PostState::Failed | PostState::Doubted(_)
                            ),
                            _
                        )
                    ) {
                        // A remote draft is yours to post still: ringed in the accent.
                        (card, theme.accent)
                    } else {
                        // An unlit card's edge is the raised surface's, as an Ask or scan
                        // card's is: the sheet's own line was 1.16 to 1 on white.
                        (card, theme.popup_border)
                    };
                    // Offered, not yet the reviewer's: a suggestion's edge is dashed until kept.
                    let offered = matches!(line, Line::Choices(_));
                    if shown(y, height) && offered {
                        grid.dashed_panel(bounds, CARD_RADIUS, Some(fill), edge);
                    } else if shown(y, height) {
                        grid.panel(bounds, CARD_RADIUS, Some(fill), Some(edge));
                    }
                }
            }
            _ => {}
        }
    }
    // A card's words are laid out from this cell, and painted from `a.text`; its buttons are
    // laid out in whole cells from it, and painted as far right of them.
    let text_x = side + 1;
    let nudge = actions_nudge(area, view, measure);
    let on_its_button = |y: u16, cells: &str, x: u16, nudge: f32| {
        hover.is_some_and(|h| h.1 == y && on_button(f32::from(h.0) + 0.5, (cells, x), nudge))
    };
    // What's being written stands in a box with the tools under it, as a field does: on the
    // card's columns, with its words a field's padding inside it.
    let pad = field_pad(measure);
    let first_input = all.iter().position(|line| matches!(line, Line::Input(..)));
    if let Some(first) = first_input {
        let last = all[first..]
            .iter()
            .position(|line| matches!(line, Line::Tools))
            .map_or(first, |tools| first + tools);
        let (y, height) = (row_y(first), (last - first + 1) as f32);
        if shown(y, height) {
            let bounds = Bounds::cells(
                a.text,
                y + FIELD_INSET,
                a.end - a.text,
                height - FIELD_INSET * 2.0,
            );
            // It has the keyboard, so it has the focus ring every box with the keyboard has.
            grid.panel(bounds, 16, Some(theme.input), Some(theme.focus));
        }
    }
    // An agent's rewrite still to be decided stands in a box, `BOX_PADDING` round its words
    // and over its buttons, on the card's columns; the answer over it is lifted with it.
    let boxed = box_padding(measure);
    let lift = rewrite_lift(measure);
    let mut index = 0;
    while index < all.len() {
        if let Line::Proposed(..) = all[index] {
            let rows = all[index..]
                .iter()
                .take_while(|l| matches!(l, Line::Proposed(..)))
                .count();
            let (y, height) = (row_y(index), rows as f32);
            if shown(y, height)
                && let (Some((caps, _)), Some(tails)) =
                    (crate::measures::words_in_row(measure), small_tails(measure))
                && let Some(padding) = crate::measures::rows(crate::measures::BOX_PADDING, measure)
                && let Some((_, row)) = measure.cell_pixels()
            {
                let row = row as f32;
                let top = y + caps / row - padding - lift;
                let foot = y + height - 1.0 + tails / row + padding - lift;
                let bounds = Bounds::cells(a.text, top, a.end - a.text, foot - top);
                grid.panel(bounds, 22, Some(theme.quiet_button(card)), None);
            }
            index += rows.max(1);
        } else {
            index += 1;
        }
    }
    // What Validate said and Polish's words each stand in a box of the page's own ground, from
    // the row with its chip to its buttons, the buttons' foot inside it.
    let mut index = 0;
    while index < all.len() {
        if let Line::BoxHead(..) = all[index] {
            let rows = all[index..]
                .iter()
                .position(|l| matches!(l, Line::BoxChoice(..)))
                .map_or(1, |last| last + 1);
            let (y, height) = (row_y(index), rows as f32);
            if shown(y, height) {
                let top = y + POLISH_BOX.0;
                let foot = y + height + POLISH_DROP + POLISH_BOX.1;
                let bounds = Bounds::cells(a.text, top, a.end - a.text, foot - top);
                grid.panel(bounds, 22, Some(theme.sidebar.bg), None);
            }
            index += rows;
        } else {
            index += 1;
        }
    }
    let inner = Style {
        fg: theme.text.fg,
        bg: card,
        ..body
    };
    let inner_dim = Style {
        fg: theme.gutter.fg,
        ..inner
    };
    // The colour a card is painted in: the lit one's tint, else its own.
    let card_fill = |id: u32| {
        if view.lit == Some(id) {
            mix(theme.accent, card, 0.1)
        } else {
            card
        }
    };
    let pointed = hover
        .filter(|(x, y)| area.contains(*x, *y))
        .map(|(_, y)| top + usize::from(y - area.y));
    let draft = shown_draft;
    // A short card's buttons stand only while the pointer is on the card.
    let hidden = |index: usize| {
        cards.iter().any(|(first, last, id)| {
            (*first..=*last).contains(&index)
                && is_short(*id, draft, view)
                && !pointed.is_some_and(|row| (*first..=*last).contains(&row))
        })
    };
    // Muted text loses contrast on a raised or tinted surface, so it's lifted there.
    let raised_muted = mix(theme.text.fg, theme.gutter.fg, 0.3);
    // A comment's or an answer's Markdown: what its rows stand on, a table's box and lines and
    // code's ground, drawn first as a page draws them; and the links in its words, by letter.
    let parts = parts_of(&all);
    let in_view = |index: usize| index >= top && row_y(index) < area.bottom() as f32;
    let mut index = top;
    while index < all.len() {
        let Some(part) = parts[index].filter(|_| page_of(&all[index]).is_some()) else {
            index += 1;
            continue;
        };
        let end = (index..all.len())
            .find(|r| parts[*r] != Some(part) || page_of(&all[*r]).is_none())
            .unwrap_or(all.len());
        let rows: Vec<(&dyn PageRow, f32)> = (index..end)
            .filter(|r| in_view(*r))
            .filter_map(|r| Some((page_of(&all[r])?, row_y(r))))
            .collect();
        let place = (a.text, a.end, card_fill(part.0));
        view.markdown
            .draw_blocks(grid, &rows, place, (measure, theme));
        index = end;
    }
    let mut part_links: Vec<PartLinks> = Vec::new();
    let mut links_of = |part: (u32, usize)| -> Vec<(usize, usize)> {
        if let Some((_, found)) = part_links.iter().find(|(p, _)| *p == part) {
            return found.clone();
        }
        let words = part_words(threads, part, view).unwrap_or_default();
        let found = crate::markdown::char_spans(&words, &link_spans(&words));
        part_links.push((part, found.clone()));
        found
    };
    for (index, line) in all.iter().enumerate().skip(top) {
        let y = area.y + (index - top) as u16;
        if y >= area.bottom() {
            break;
        }
        if cut_at_foot(&all, (index, y), area, measure) {
            continue;
        }
        let from = grid.painted_so_far();
        // A short card's buttons stand while the pointer is on it. Till then their row says
        // how many answers it has and what it waits on, where there's that to say; where
        // there isn't, the buttons stand, so the row is never empty.
        if hidden(index)
            && let Some(note) = short_note(line, threads, shown_agent, view)
        {
            // Down to where the buttons' foot is, so the card's foot is as far under these
            // words as under its buttons: 44 px under them where it had 19 over its first.
            grid.label_at(a.text, text_x, y, &note, inner_dim, right, SMALL);
            grid.lift_since(from, -note_drop(measure));
            continue;
        }
        let actions = is_dropped(line) || matches!(line, Line::BoxChoice(..));
        match line {
            Line::Kinds(kinds) => {
                // As the coverage strip's pills are: outlined and quiet, the one picked in the
                // accent's colours, as a kind listed alone is.
                let picked = shown_draft.map(|draft| draft.kind.as_str());
                for (kind, x, end) in chips(a.text, kinds, measure) {
                    let bounds = Bounds::cells(x, y as f32 + PILL.0, end - x, PILL.1);
                    let on_it = hover.is_some_and(|h| {
                        let at = f32::from(h.0) + 0.5;
                        h.1 == y && at >= x && at < end
                    });
                    let chosen = picked == Some(kind);
                    if chosen {
                        let fill = mix(theme.accent, card, 0.28);
                        grid.panel(bounds, 34, Some(fill), Some(theme.accent));
                    } else {
                        let fill = on_it.then(|| theme.quiet_button(card));
                        grid.panel(bounds, 34, fill, Some(theme.popup_border));
                    }
                    let style = Style {
                        fg: if chosen || on_it {
                            theme.text.fg
                        } else {
                            raised_muted
                        },
                        ..inner
                    };
                    let at = x + PILL_ROOM;
                    grid.label_at(at, at.floor() as u16, y, kind, style, right, SMALL);
                }
            }
            Line::Status(text) => {
                grid.label_at(a.text, text_x, y, text, inner_dim, right, SMALL);
            }
            Line::Replies(_, count, warned) => {
                grid.label_at(a.text, text_x, y, count, inner_dim, right, SMALL);
                let said = Style {
                    fg: theme.error,
                    ..inner
                };
                let x = a.text + measure.width(count, small());
                let at = text_x + count.chars().count() as u16;
                grid.label_at(x, at, y, warned, said, right, SMALL);
            }
            Line::Failure(text) => {
                let said = Style {
                    fg: theme.error,
                    ..inner
                };
                grid.label_at(a.text, text_x, y, text, said, right, SMALL);
            }
            Line::Input(text, caret, selected, _) => {
                // A field's padding inside its box, which stands on the card's columns.
                let start = a.text + pad;
                let (cell, _) = cell_of(start);
                // What's selected, as the file shows its selection.
                let mark = |grid: &mut Grid, drawn| {
                    if let Some(range) = *selected {
                        let pair = (measure, theme);
                        crate::palette::box_selection(
                            grid,
                            (start, cell, y),
                            text,
                            range,
                            (100, right, COMMENT_SELECTION_INSET),
                            inner.bg,
                            pair,
                            drawn,
                        );
                    }
                };
                mark(grid, false);
                grid.label_at(start, cell, y, text, inner, right, 100);
                mark(grid, true);
                if let Some(at) = caret {
                    let font = Font::default();
                    let edge = start + measure.width(&text[..*at], font);
                    // Clear of the letters either side of it, as in every box.
                    let advances = measure.advances(text, font);
                    let before = text[..*at].chars().count();
                    let held = selected.is_some();
                    let x = match crate::palette::caret_nudge_in(text, &advances, before, held) {
                        Some(nudge) if !measure.in_cells() => (edge + nudge).max(start),
                        _ => edge,
                    };
                    grid.set_caret(x, y, 0.62);
                    // The caret goes down into the box with the words it's among.
                    if let Some(caret) = &mut grid.caret {
                        caret.y += cellix_render::units(FIELD_SHIFT);
                    }
                }
                grid.lift_since(from, -FIELD_SHIFT);
            }
            Line::Pad => {}
            Line::Tools => {
                // Vim's mode at the box's right, where it stays in view, as the status bar
                // says the file's.
                // Only where it stands two columns clear of the last tool: a narrow pane drops it.
                let last = tools(area, view, measure)
                    .last()
                    .map_or(0.0, |(_, at)| f32::from(at + TOOL));
                let word = shown_draft.and_then(|d| d.text.mode_word());
                if let Some(word) =
                    word.filter(|w| a.end - pad - measure.width(w, small()) >= last + 2.0)
                {
                    let quiet = Style {
                        fg: raised_muted,
                        ..inner
                    };
                    grid.label_right_at(a.end - pad, right, y, word, quiet, SMALL);
                }
                // In the box with the words, from where they start.
                let (_, past) = cell_of(a.text + pad);
                for (tool, at) in tools(area, view, measure) {
                    let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= at && h.0 < at + TOOL);
                    // Each in the middle of its first two columns, with its chip round it.
                    let middle = f32::from(at) + 1.0 + past;
                    if on_it {
                        let chip = crate::measures::glyph_chip(middle, y, measure);
                        grid.panel(chip, 18, Some(theme.popup_hover), None);
                    }
                    match tool {
                        Tool::Quick(which) => {
                            // A size up from the words, where the small ones blur.
                            let emoji = view.quick.map_or("", |quick| quick[which]);
                            let x =
                                crate::measures::emoji_start(emoji, middle, QUICK_SIZE, measure);
                            let x = x.max(f32::from(at));
                            let label = if measure.in_cells() {
                                crate::emoji::short(emoji)
                            } else {
                                emoji
                            };
                            grid.label_at(x, at, y, label, inner, at + TOOL, QUICK_SIZE);
                        }
                        Tool::Emoji | Tool::Picture => {
                            let colour = if on_it { theme.text.fg } else { raised_muted };
                            let style = Style {
                                fg: colour,
                                ..inner
                            };
                            let (icon, cells) = if tool == Tool::Emoji {
                                (Icon::Smile, if measure.in_cells() { ":)" } else { "☺" })
                            } else {
                                (Icon::Picture, "▣")
                            };
                            // The size the emoji beside it are, and in its chip's middle.
                            let painted = Style {
                                painted: true,
                                ..style
                            };
                            grid.put_str(at, y, cells, painted, at + TOOL);
                            let wide = TOOL_ICON * crate::measures::rows_to_columns(measure);
                            let top = f32::from(y) + (1.0 - TOOL_ICON) / 2.0;
                            grid.paint.push(Paint::Icon {
                                bounds: Bounds::cells(middle - wide / 2.0, top, wide, TOOL_ICON),
                                icon,
                                color: colour,
                            });
                        }
                    }
                }
                // Up into the row kept over them, clear of the box's bottom line.
                grid.lift_since(from, FIELD_SHIFT);
            }
            Line::Picture {
                thread, name, row, ..
            } => {
                // Drawn whole from whichever of its rows is the first in view, and cut at
                // the pane's edges, which a card scrolled half out of it runs past.
                let figure = view.pictures.and_then(|pictures| pictures.get(name));
                if let Some(figure) = figure.filter(|_| *row == 0 || index == top) {
                    let (left, (wide, tall)) =
                        picture_place(area, (*thread, view), figure, measure);
                    let above = f32::from(y) - *row as f32;
                    let bounds = Bounds::cells(left, above + PICTURE_DROP, wide, tall);
                    let clip = Bounds::cells(
                        f32::from(area.x),
                        f32::from(area.y),
                        f32::from(area.w),
                        f32::from(area.h),
                    );
                    grid.paint.push(Paint::Image {
                        bounds,
                        clip,
                        bitmap: figure.bitmap.clone(),
                        color: theme.text.fg,
                    });
                    // A line round it, so a dark picture has an edge on a dark card. Only
                    // where it's whole: a line can't be cut at the pane's edge as it is.
                    if *row == 0 && f32::from(y) + tall < f32::from(area.bottom()) {
                        grid.panel(bounds, 0, None, Some(theme.popup_border));
                    }
                }
            }
            Line::Suggest(found) => {
                // The first is the one Tab takes, so its name is the plain one.
                let spots = suggest_spots((a.text + SUGGEST_LEAD, a.end), found, measure);
                // And Tab is named at the row's end, where there's room for it.
                let end = spots.last().map_or(0.0, |(x, wide)| x + wide);
                if end + SUGGEST_KEY <= a.end {
                    let (cell, past) = cell_of(a.end);
                    let named = grid.painted_so_far();
                    grid.label_right(cell, y, "Tab", inner_dim, SMALL);
                    grid.nudge_since(named, past);
                }
                for (index, ((emoji, code), (x, wide))) in found.iter().zip(spots).enumerate() {
                    let pointed = hover.is_some_and(|h| {
                        let at = f32::from(h.0) + 0.5;
                        h.1 == y && at >= x && at < x + wide
                    });
                    if index == 0 || pointed {
                        let fill = if index == 0 {
                            theme.pick
                        } else {
                            theme.popup_hover
                        };
                        let chip = Bounds::cells(
                            x - SUGGEST_LEAD,
                            f32::from(y) + 0.08,
                            wide + SUGGEST_LEAD * 2.0,
                            0.84,
                        );
                        grid.panel(chip, 18, Some(fill), None);
                    }
                    let cell = x.floor() as u16;
                    let label = if measure.in_cells() {
                        crate::emoji::short(emoji)
                    } else {
                        emoji
                    };
                    grid.label_at(x, cell, y, label, inner, right, 100);
                    let name = Style {
                        fg: if index == 0 || pointed {
                            theme.text.fg
                        } else {
                            raised_muted
                        },
                        ..inner
                    };
                    let after = suggest_emoji(emoji, measure);
                    let at = x + after;
                    let code = format!(":{code}:");
                    grid.label_at(at, cell + after as u16, y, &code, name, right, SMALL);
                }
            }
            Line::Hint => {
                // What the tool under the pointer does, when it's on one of the row above.
                let pointed = hover
                    .filter(|h| h.1 + 1 == y && matches!(all.get(index - 1), Some(Line::Tools)))
                    .and_then(|h| {
                        tools(area, view, measure)
                            .into_iter()
                            .find(|(_, at)| h.0 >= *at && h.0 < at + TOOL)
                    })
                    .and_then(|(tool, _)| tool_hint(tool));
                // What the keys do now: with Vim's, Esc goes to Normal before it cancels.
                let usual = match shown_draft.and_then(|d| d.text.mode_word()) {
                    Some("INSERT") if measure.in_cells() => {
                        "Enter sends. Shift+Enter newline. Esc Normal."
                    }
                    None if measure.in_cells() => "Enter sends. Shift+Enter newline. Esc cancels.",
                    Some("INSERT") => "Enter sends. Shift+Enter starts a new line. Esc for Normal.",
                    Some("NORMAL") => "Enter sends. i to type. Esc cancels.",
                    Some("VISUAL") => "d deletes what's selected, y copies it. Esc ends it.",
                    _ => "Enter sends. Shift+Enter starts a new line. Esc cancels.",
                };
                // What's changed is saved, not sent.
                let saves = shown_draft.is_some_and(|d| d.editing);
                let remote = shown_draft.is_some_and(|d| crate::remote::slug_of(&d.file).is_some());
                let usual = if remote && !saves {
                    usual.replace("Enter sends", "Enter saves draft")
                } else if saves {
                    usual.replace("Enter sends", "Enter saves")
                } else {
                    usual.to_string()
                };
                let detached = view
                    .detached
                    .then_some("Original gone. Enter saves a new comment.");
                let hint = view.draft_hint.or(detached).or(pointed).unwrap_or(&usual);
                grid.label_at(a.text, text_x, y, hint, inner_dim, right, SMALL);
            }
            Line::Empty(resolved) => {
                let none = if *resolved {
                    "No open comments."
                } else {
                    "No comments yet."
                };
                grid.label(side, y, none, dim, right);
            }
            Line::Unsaved(said) => {
                let style = Style {
                    fg: theme.error,
                    ..dim
                };
                grid.label_at(side as f32, side, y, said, style, right, SMALL);
            }
            Line::EmptyHint(hint) => {
                grid.label_at(side as f32, side, y, hint, dim, right, SMALL);
            }
            Line::Header(id, label, suggested, pill) => {
                let style = Style {
                    fg: if *suggested {
                        theme.accent
                    } else {
                        theme.gutter.fg
                    },
                    ..inner
                };
                let mut end = right;
                if let Some((text, words)) = pill {
                    // At the row's end, on the card's right column: what it's about has
                    // changed or left the plan.
                    let width = pill_width(text, measure);
                    let x = a.end - width;
                    let tone = pill_tone(*words, theme);
                    draw_pill(grid, x, y, text, (right, inner, tone), measure);
                    end = x.floor() as u16;
                }
                // Its number, last and muted, as VS Code's comment says when it was made: a
                // suggestion's who is in the accent, and its number isn't.
                let (who, number) = label.rsplit_once(NUMBER_GAP).unwrap_or((label, ""));
                // Someone's on a remote doc: their name bold in the words' colour, as the
                // board has it, and what follows it as the rest of the header is.
                let named = threads
                    .iter()
                    .find(|t| t.id == *id)
                    .filter(|t| !t.author.is_empty())
                    .and_then(|_| who.split_once(" \u{b7} "));
                let (mut at, mut cell) = (a.text, text_x);
                if let Some((name, _)) = named {
                    let bold = Style {
                        fg: theme.text.fg,
                        bold: true,
                        ..inner
                    };
                    grid.label_at(at, cell, y, name, bold, end, SMALL);
                    at += measure.width(name, small_bold());
                    cell += name.chars().count() as u16;
                }
                let rest = named.map_or(who, |(name, _)| &who[name.len()..]);
                grid.label_at(at, cell, y, rest, style, end, SMALL);
                if !number.is_empty() {
                    let at = at + measure.width(rest, small());
                    let cell = cell + rest.chars().count() as u16;
                    let muted = Style {
                        fg: theme.gutter.fg,
                        ..inner
                    };
                    let tail = format!("{NUMBER_GAP}{number}");
                    grid.label_at(at, cell, y, &tail, muted, end, SMALL);
                }
            }
            Line::Pill(_, text, words) => {
                let tone = pill_tone(*words, theme);
                draw_pill(grid, a.text, y, text, (right, inner, tone), measure);
            }
            Line::Quote(_, quote, words) => {
                let bar = Bounds::cells(a.text, y as f32 + 0.16, 0.22, 0.68);
                let x = a.text + QUOTE_IN;
                if *words == Words::Here {
                    grid.panel(bar, 10, Some(theme.accent), None);
                    grid.label_at(x, text_x + 1, y, quote, inner_dim, right, SMALL);
                } else {
                    // Words no longer as said: a quiet bar, the words still readable, and a
                    // line through them once they're gone. The pill says which.
                    let quiet = mix(theme.gutter.fg, inner.bg, 0.55);
                    grid.panel(bar, 10, Some(quiet), None);
                    grid.label_at(x, text_x + 1, y, quote, inner_dim, right, SMALL);
                    if *words == Words::Removed {
                        let width = measure.width(quote, small()).min(right as f32 - x);
                        let through = Bounds::cells(x, y as f32 + 0.5, width, 0.0);
                        grid.hairline(through, theme.gutter.fg);
                    }
                }
            }
            Line::Diff(_, row) => {
                // On the quote's quiet bar, as words no longer as said are. What went in the
                // removed colour, struck through; what came in the added colour; what stayed
                // as the quote's words are.
                let bar = Bounds::cells(a.text, y as f32 + 0.16, 0.22, 0.68);
                grid.panel(bar, 10, Some(mix(theme.gutter.fg, inner.bg, 0.55)), None);
                let mut x = a.text + QUOTE_IN;
                for (kind, piece) in row {
                    let fg = match kind {
                        -1 => theme.error,
                        1 => theme.git_added,
                        _ => theme.gutter.fg,
                    };
                    let style = Style { fg, ..inner };
                    grid.label_at(x, x.floor() as u16, y, piece, style, right, SMALL);
                    let wide = measure.width(piece, small());
                    if *kind == -1 && !piece.trim().is_empty() {
                        let through = Bounds::cells(x, y as f32 + 0.5, wide, 0.0);
                        grid.hairline(through, theme.error);
                    }
                    x += wide;
                }
            }
            Line::Text(id, text) | Line::Reply(id, text) if text.page.is_some() => {
                let Some(page) = text.page.as_deref() else {
                    continue;
                };
                let links = parts[index].map(&mut links_of).unwrap_or_default();
                let linked = |at: Option<usize>| {
                    at.is_some_and(|at| links.iter().any(|(s, e)| *s <= at && at < *e))
                };
                // What's selected of it, by its glyphs.
                let selected = view.selected.and_then(|(first, last)| {
                    if index < first.0 || index > last.0 {
                        return None;
                    }
                    let count = page.count();
                    let start = if index == first.0 {
                        first.1.min(count)
                    } else {
                        0
                    };
                    let end = if index == last.0 {
                        last.1.min(count)
                    } else {
                        count
                    };
                    (start < end).then_some((start, end))
                });
                let look = crate::markdown::Look {
                    x: a.text,
                    y,
                    right: f32::from(right),
                    ground: card_fill(*id),
                    words: inner.fg,
                    selected,
                    linked: &linked,
                };
                view.markdown.draw_row(grid, page, &look, (measure, theme));
                if over_answer(&all, index) {
                    let size = if matches!(line, Line::Reply(..)) {
                        SMALL
                    } else {
                        100
                    };
                    grid.lift_since(from, over_answer_lift(size, measure));
                }
            }
            Line::Text(id, text) => {
                let place = (a.text, text_x, y);
                let tint = |grid: &mut Grid, under| {
                    let sizes = (100, right, over_answer(&all, index));
                    tint_selected(
                        grid,
                        (index, text.as_str(), &text.links),
                        place,
                        sizes,
                        view,
                        (measure, theme),
                        (card_fill(*id), inner.fg),
                        under,
                    );
                };
                tint(grid, true);
                draw_linked(grid, place, text, (inner, 100, right), (measure, theme));
                tint(grid, false);
                if over_answer(&all, index) {
                    grid.lift_since(from, over_answer_lift(100, measure));
                }
            }
            Line::Answer(id, word, author, n, own) => {
                // A line across the card over it, between what was said and the answer, its
                // words on the card's column: it stood in a box whose words were 10 px from its
                // edge where the card's are 24 from its own. `ANSWER_AIR` from the words
                // either side of it (`answer_lifts`).
                // Where a row has no room, the line stays at the row's top and the words go up
                // with a rewrite's box only.
                let boxed = matches!(all.get(index + 1), Some(Line::Proposed(..)));
                let (line_lift, words_lift) =
                    answer_lifts(measure).unwrap_or((0.0, if boxed { lift } else { 0.0 }));
                let at = f32::from(y) - line_lift;
                let rule = Bounds::cells(a.text, at, a.end - a.text, 0.0);
                grid.hairline(rule, theme.popup_border);
                let lines_from = grid.painted_so_far();
                let muted = Style {
                    fg: raised_muted,
                    ..inner
                };
                let mut x = a.text;
                if let Some(word) = word {
                    let tone = verdict_tone(word, theme);
                    let chip = measure.width(word, small()) + 0.8;
                    // Low in the row, so it keeps air under the line over it, and tall enough
                    // for the tail of "Agrees", which stood under it.
                    let bounds = Bounds::cells(x, y as f32 + 0.22, chip, 0.74);
                    grid.panel(bounds, 32, Some(mix(tone, card, 0.18)), None);
                    let style = Style {
                        fg: mix(tone, theme.text.fg, 0.6),
                        bold: true,
                        ..muted
                    };
                    grid.label_at(x + 0.4, x.floor() as u16, y, word, style, right, SMALL);
                    grid.drop_last(VERDICT_DROP);
                    x += chip + 0.4;
                }
                let at = (x.ceil() as u16).max(text_x);
                // Someone's reply on a remote doc: their name bold in the words' colour.
                let someone = threads
                    .iter()
                    .find(|t| t.id == *id)
                    .and_then(|t| t.replies.get(*n))
                    .is_some_and(|r| r.remote.is_some() && r.author != YOU);
                let named = someone.then(|| {
                    author
                        .split_once(" \u{b7} ")
                        .unwrap_or((author.as_str(), ""))
                });
                let (mut x, mut at) = (x, at);
                if let Some((name, _)) = named {
                    let bold = Style {
                        fg: theme.text.fg,
                        bold: true,
                        ..muted
                    };
                    grid.label_at(x, at, y, name, bold, right, SMALL);
                    grid.drop_last(VERDICT_DROP);
                    x += measure.width(name, small_bold());
                    at += name.chars().count() as u16;
                }
                let rest = named.map_or(author.as_str(), |(name, _)| &author[name.len()..]);
                // That a reply may have been posted is in the warning's colour, as a comment's
                // pill is: grey as its age, it was easily passed over (claude-1).
                let unsure = rest.strip_suffix(MAYBE_POSTED).filter(|_| *own);
                let rest = unsure.unwrap_or(rest);
                grid.label_at(x, at, y, rest, muted, right, SMALL);
                grid.drop_last(VERDICT_DROP);
                if unsure.is_some() {
                    let warned = Style {
                        fg: theme.error,
                        ..muted
                    };
                    let x = x + measure.width(rest, small());
                    let at = at + rest.chars().count() as u16;
                    grid.label_at(x, at, y, MAYBE_POSTED, warned, right, SMALL);
                    grid.drop_last(VERDICT_DROP);
                }
                // Edit and Delete for the reply the pointer is on, plain words at the row's
                // end as the comment's own are: only Delete for an agent's, whose words aren't
                // the reviewer's to change.
                let changing = draft.is_some_and(|d| d.thread == Some(*id) && d.editing);
                let on_reply = pointed.and_then(|row| reply_of(&all, row)) == Some((*id, *n));
                if on_reply && !changing {
                    let card = card_fill(*id);
                    let (placed, at_end) = reply_edits(area, (author, *own), view, measure);
                    for (label, cells, x) in placed {
                        let width = cells.chars().count() as u16;
                        let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                        let fill = if on_it {
                            theme.secondary(card, false)
                        } else {
                            card
                        };
                        let style = Style {
                            bg: fill,
                            fg: if on_it {
                                inner.fg
                            } else {
                                theme.secondary_words()
                            },
                            ..inner
                        };
                        let drawn = grid.painted_so_far();
                        if label == MORE {
                            draw_more(grid, (x, y), &cells, (fill, style), measure);
                        } else {
                            grid.button(x, y, &cells, label, fill, style);
                        }
                        grid.nudge_since(drawn, at_end);
                    }
                }
                // Up with the line over it, and over a rewrite's box no nearer it than
                // `LINE_AIR`: up with the box, it stood 10 px under the line.
                grid.lift_since(lines_from, words_lift);
            }
            Line::Reply(id, text) => {
                let place = (a.text, text_x, y);
                let tint = |grid: &mut Grid, under| {
                    let sizes = (SMALL, right, over_answer(&all, index));
                    tint_selected(
                        grid,
                        (index, text.as_str(), &text.links),
                        place,
                        sizes,
                        view,
                        (measure, theme),
                        (card_fill(*id), inner.fg),
                        under,
                    );
                };
                tint(grid, true);
                draw_linked(grid, place, text, (inner, SMALL, right), (measure, theme));
                tint(grid, false);
                if over_answer(&all, index) {
                    grid.lift_since(from, over_answer_lift(SMALL, measure));
                }
            }
            Line::Proposed(_, text) => {
                // In its box, its padding in from the card's column, and up with it.
                let start = a.text + boxed;
                let style = Style {
                    bg: theme.quiet_button(card),
                    ..inner
                };
                let place = (start, cell_of(start).0, y);
                let tint = |grid: &mut Grid, under| {
                    let sizes = (SMALL, right, over_answer(&all, index));
                    tint_selected(
                        grid,
                        (index, text.as_str(), &text.links),
                        place,
                        sizes,
                        view,
                        (measure, theme),
                        (style.bg, style.fg),
                        under,
                    );
                };
                tint(grid, true);
                draw_linked(grid, place, text, (style, SMALL, right), (measure, theme));
                tint(grid, false);
                grid.lift_since(from, lift);
            }
            Line::File(opens, place, count) => {
                let from = grid.painted_so_far();
                let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= side && h.0 < right);
                if opens.is_some() && on_it {
                    let wash = Bounds::cells(
                        side as f32 - 0.5,
                        y as f32 + 0.055,
                        (right - side) as f32 + 1.0,
                        0.89,
                    );
                    grid.panel(wash, 18, Some(theme.row_hover), None);
                }
                // How many, on a chip at the row's end.
                let number = count.to_string();
                let wide = measure.width(&number, small());
                let chip = (wide + 0.9).max(1.3);
                // Ending where the cards under it end.
                let chip_x = a.right - chip;
                let bounds = Bounds::cells(chip_x, y as f32 + 0.19, chip, 0.62);
                grid.panel(bounds, 40, Some(theme.tint), None);
                let at = chip_x + (chip - wide) / 2.0;
                let cell = right.saturating_sub(number.chars().count() as u16 + 1);
                grid.label_at(at, cell, y, &number, body, right, SMALL);
                let stop = (chip_x.floor() as u16).saturating_sub(1);
                // A file's own icon in its own colour, then its folder quietly and its name.
                let (folder, name) = match place.rsplit_once('/') {
                    Some((folder, name)) if opens.is_some() => (format!("{folder}/"), name),
                    _ => (String::new(), place.as_str()),
                };
                let (icon, colour, fallback) = if opens.is_some() {
                    let icon = crate::icons::file_icon(name);
                    (icon, crate::icons::file_color(name), "▪")
                } else {
                    (Icon::Terminal, theme.gutter.fg, ">")
                };
                grid.glyph(side as f32, y, icon, colour, fallback, body);
                let start = side + 2;
                let end = grid.label(start, y, &folder, dim, stop);
                let at = start as f32 + measure.width(&folder, Font::default());
                grid.label_at(at, end, y, name, body, stop, 100);
                // Its card starts right under its row, so it stands a little up in it, with
                // air from the card's edge and still more from the card before.
                grid.lift_since(from, FILE_LIFT);
            }
            Line::Check(mine, suggested, files, filter) => {
                let from = grid.painted_so_far();
                let (cells, x) = check_button(area, view, measure);
                // Nothing is painted under the pane, so the button's corners need a ground.
                let width = cells.chars().count() as u16;
                let ground = Bounds::cells(x as f32, y as f32, f32::from(width), 1.0);
                grid.panel(ground, 0, Some(body.bg), None);
                // Quiet, as every button on the pane is: filled, it was a second blue button
                // in view with a rewrite's Accept Rewrite, the one a card offers first.
                let by = head_nudge(area, view, measure);
                let on_it = on_its_button(y, &cells, x, by);
                let fill = theme.secondary(body.bg, on_it);
                let style = Style {
                    bg: fill,
                    fg: theme.text.fg,
                    ..body
                };
                if measure.in_cells() {
                    grid.button(x, y, &cells, CHECK, fill, style);
                } else {
                    // The pill, then the agent's icon and the words beside it, as one. Its
                    // cells keep the pane's colour, since the pill is lifted off its row.
                    let style = Style {
                        bg: body.bg,
                        ..style
                    };
                    grid.button(x, y, &cells, "", fill, style);
                    let font = Font {
                        size: BUTTON_TEXT,
                        ..Font::default()
                    };
                    let words = measure.width(CHECK, font);
                    let whole = cells.chars().count() as f32;
                    let start = x as f32 + (whole - words - CHECK_ICON as f32) / 2.0;
                    grid.glyph(start - 0.2, y, Icon::Agents, theme.text.fg, " ", style);
                    let at = start + CHECK_ICON as f32;
                    let text = Style {
                        painted: true,
                        ..style
                    };
                    let painted = grid.painted_so_far();
                    grid.label_at(
                        at,
                        at.floor() as u16,
                        y,
                        CHECK,
                        text,
                        x + whole as u16,
                        BUTTON_TEXT,
                    );
                    grid.centre_span_since(painted);
                }
                // Ending on the cards' right edge.
                grid.nudge_since(from, head_end(area, view).1);
                // With a kind's pill pressed, what's listed: that kind, and how many of all.
                let mut note = match (filter, suggested) {
                    (Some((kind, listed)), _) => {
                        format!("{kind} · {listed} of {}", mine + suggested)
                    }
                    (None, 0) => format!("{mine} of yours"),
                    (None, n) => format!("{mine} of yours · {n} suggested"),
                };
                let end = x.saturating_sub(1);
                let start = head(area);
                let in_files = match files {
                    0 => String::new(),
                    1 => format!("{note} · 1 file"),
                    n => format!("{note} · {n} files"),
                };
                // Said where there's room for it whole: each file's heading is under it anyway.
                let small = Font {
                    size: SMALL,
                    ..Font::default()
                };
                let wide = measure.width(&in_files, small);
                if *files > 0 && wide <= f32::from(end.saturating_sub(start)) {
                    note = in_files;
                }
                grid.label_at(f32::from(start), start, y, &note, dim, end, SMALL);
                // Half a row clear over the pills under it.
                grid.lift_since(from, CHECK_LIFT);
            }
            line @ (Line::Suggestions(..) | Line::Settle) => {
                let placed = match line {
                    Line::Suggestions(count, at, beside) => {
                        let words = suggestions_said(*count, *at);
                        let placed = if *beside {
                            settle_buttons(area, view, measure)
                        } else {
                            Vec::new()
                        };
                        let end = placed
                            .first()
                            .map_or(right, |(_, _, x)| x.saturating_sub(1));
                        // Where the summary under it starts, as the head of the list does.
                        let start = head(area);
                        grid.label_at(f32::from(start), start, y, &words, dim, end, SMALL);
                        placed
                    }
                    _ => settle_row(area, measure),
                };
                let from = grid.painted_so_far();
                let alone = matches!(line, Line::Settle);
                // Quiet, as every button on the pane is, and a control's height in its row, as
                // Check My Review is.
                for (label, cells, x) in placed {
                    let width = cells.chars().count() as u16;
                    let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                    let fill = theme.secondary(body.bg, on_it);
                    // Nothing is painted under the pane, so the chip's corners need a ground,
                    // and its cells keep the pane's colour round it.
                    let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                    grid.panel(ground, 0, Some(body.bg), None);
                    let style = Style {
                        bg: if measure.in_cells() { fill } else { body.bg },
                        fg: theme.text.fg,
                        ..body
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
                // On a row of their own they start where the head does, as its controls do;
                // beside the words they end where Check My Review does.
                if !alone {
                    grid.nudge_since(from, head_end(area, view).1);
                }
            }
            Line::Bulk(labels) => {
                // Quiet, as every button on the pane is, from where the head starts.
                for (label, cells, x) in bulk_row(area, labels, measure) {
                    let width = cells.chars().count() as u16;
                    let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                    let fill = theme.secondary(body.bg, on_it);
                    let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                    grid.panel(ground, 0, Some(body.bg), None);
                    let style = Style {
                        bg: if measure.in_cells() { fill } else { body.bg },
                        fg: theme.text.fg,
                        ..body
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::BulkRun(said, stop) => {
                // A spinner and how far it's got where the head's words start, and Stop at the
                // row's end, where the cards end.
                let start = head(area);
                grid.spinner(
                    f32::from(start),
                    y,
                    crate::measures::WAIT_SPIN,
                    theme.accent,
                    body,
                );
                let at = start + 2;
                grid.label_at(f32::from(at), at, y, said, body, right, SMALL);
                if *stop {
                    let from = grid.painted_so_far();
                    let (cells, x) = bulk_stop(area, view, measure);
                    let width = cells.chars().count() as u16;
                    let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                    let fill = theme.secondary(body.bg, on_it);
                    let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                    grid.panel(ground, 0, Some(body.bg), None);
                    let style = Style {
                        bg: if measure.in_cells() { fill } else { body.bg },
                        fg: theme.text.fg,
                        ..body
                    };
                    grid.button(x, y, &cells, STOP, fill, style);
                    grid.nudge_since(from, head_end(area, view).1);
                }
            }
            Line::Undone(_) | Line::Choose(..) => {
                // What was done and the key that undoes it, small, with Undo at the row's end.
                let (said, button) = match line {
                    Line::Choose(said, button) => (*said, *button),
                    Line::Undone(said) => (said.as_str(), UNDO),
                    _ => unreachable!("matched above"),
                };
                let start = head(area);
                let (cells, x) = end_button(button, area, view, measure);
                let room = x.saturating_sub(1).min(right);
                grid.label_at(f32::from(start), start, y, said, body, room, SMALL);
                let from = grid.painted_so_far();
                let width = cells.chars().count() as u16;
                let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                let fill = theme.secondary(body.bg, on_it);
                let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                grid.panel(ground, 0, Some(body.bg), None);
                let style = Style {
                    bg: if measure.in_cells() { fill } else { body.bg },
                    fg: theme.text.fg,
                    ..body
                };
                grid.button(x, y, &cells, button, fill, style);
                grid.nudge_since(from, head_end(area, view).1);
            }
            Line::Deliver(count) => {
                // Quiet, as Check My Review over it is. As high in its row as
                // that one is in its own, so the pills under it keep the same air.
                let from = grid.painted_so_far();
                let (cells, x) = deliver_button(area, (*count, shown_agent), view, measure);
                let width = cells.chars().count() as u16;
                let by = head_nudge(area, view, measure);
                let on_it = on_its_button(y, &cells, x, by);
                let fill = theme.secondary(body.bg, on_it);
                let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                grid.panel(ground, 0, Some(body.bg), None);
                let style = Style {
                    bg: if measure.in_cells() { fill } else { body.bg },
                    fg: theme.text.fg,
                    ..body
                };
                let label = deliver_label(*count, shown_agent);
                grid.button(x, y, &cells, &label, fill, style);
                grid.nudge_since(from, head_end(area, view).1);
                grid.lift_since(from, CHECK_LIFT);
            }
            Line::Coverage(kinds) => {
                // A pill for each kind, outlined: filled grey, those with comments read as
                // switched on beside the empty ones. Its kind is in the words' colour where
                // there are comments of it and quiet where there are none, so what isn't
                // covered stands out, and its count is quiet in every one. The one whose
                // comments alone are listed is the accent's, as a pick is, with a × that says
                // a press lists them all again.
                for (kind, x, end) in pills(area, kinds, view.kind, measure) {
                    let count = kinds
                        .iter()
                        .find(|(k, _)| *k == kind)
                        .map_or(0, |(_, n)| *n);
                    let picked = view.kind == Some(kind);
                    // Leave room above capitals in the filter row while keeping the foot
                    // aligned with the other pills. The old top left only 6 px above Clarity.
                    let bounds = Bounds::cells(x, y as f32 + 0.06, end - x, 0.82);
                    let on_it = hover.is_some_and(|h| {
                        let at = f32::from(h.0) + 0.5;
                        h.1 == y && at >= x && at < end
                    });
                    if picked {
                        let fill = mix(theme.accent, body.bg, 0.28);
                        grid.panel(bounds, 34, Some(fill), Some(theme.accent));
                    } else {
                        let fill = on_it.then(|| theme.quiet_button(body.bg));
                        grid.panel(bounds, 34, fill, Some(theme.popup_border));
                    }
                    let quiet = Style {
                        fg: theme.gutter.fg,
                        ..body
                    };
                    let named = if count > 0 || picked || on_it {
                        Style {
                            fg: theme.text.fg,
                            ..body
                        }
                    } else {
                        quiet
                    };
                    let at = x + PILL_ROOM;
                    grid.label_at(at, at.floor() as u16, y, kind, named, right, SMALL);
                    let number = count.to_string();
                    let after = at + measure.width(&format!("{kind} "), small());
                    let counted = if picked { named } else { quiet };
                    let cell = at.floor() as u16 + kind.chars().count() as u16 + 1;
                    grid.label_at(after, cell, y, &number, counted, right, SMALL);
                    if picked {
                        let cell = cell + number.chars().count() as u16 + 1;
                        let ends = after + measure.width(&number, small());
                        let clear = (Icon::Close, theme.text.fg);
                        draw_clear(grid, (ends, cell, y), clear, named, measure);
                    }
                }
            }
            Line::Rewrite(_, row, suggests) => {
                let labels = rewrite_rows(width, *suggests, measure)
                    .into_iter()
                    .nth(*row);
                for (label, cells, x) in row_of(area, &labels.unwrap_or_default(), measure) {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    // Accept Rewrite is the card's one primary, filled, as the answer a dialog
                    // offers first is; the other two are quiet. All three quiet, Accept Rewrite
                    // read as one choice among equals under a filled Check My Review, which is
                    // quiet now too: one filled button in view.
                    let (fill, fg) = if label == ACCEPT_REWRITE {
                        let filled = if on_it {
                            theme.quiet_button(theme.button)
                        } else {
                            theme.button
                        };
                        (filled, theme.button_text)
                    } else {
                        (theme.secondary(card, on_it), inner.fg)
                    };
                    let style = Style {
                        bg: fill,
                        fg,
                        ..inner
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::Choices(_) => {
                // Keep, Reply and Dismiss: the first two answer it, the last drops it.
                for (label, cells, x) in row_of(area, &CHOICES, measure) {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    // Neither is the panel's main action, so both are the one quiet kind, with
                    // its hover: Dismiss was plain words beside a filled Keep.
                    let fill = theme.secondary(card, on_it);
                    let style = Style {
                        bg: fill,
                        fg: inner.fg,
                        ..inner
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::Send(_, label, _) => {
                // What's being written is the one thing under way, so its button is filled.
                for (name, cells, x) in row_of(
                    area,
                    &[label, CANCEL][usize::from(view.draft_hint.is_some())..],
                    measure,
                ) {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    let main = name != CANCEL;
                    let fill = if main {
                        theme.button
                    } else {
                        theme.secondary(card, on_it)
                    };
                    let style = Style {
                        bg: fill,
                        fg: if main { theme.button_text } else { inner.fg },
                        ..inner
                    };
                    grid.button(x, y, &cells, name, fill, style);
                }
            }
            Line::Reopen(_) => {
                for (label, cells, x) in row_of(area, &REOPEN, measure) {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    let fill = theme.secondary(card, on_it);
                    let style = Style {
                        bg: fill,
                        fg: inner.fg,
                        ..inner
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::Resolved(count, shown) => {
                // A button that unfolds the resolved comments under it, and folds them away.
                let (cells, x) = resolved_button(area, *count, *shown, measure);
                let width = cells.chars().count() as u16;
                let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                let labels = resolved_labels(*count, *shown);
                let labels = [labels[0].as_str(), labels[1].as_str()];
                let what = (cells.as_str(), &labels[..], Chevron::Unfolds(*shown));
                let how = (on_it, control_drop(&all, index, measure));
                draw_control(grid, (x, y), what, how, (measure, theme));
            }
            Line::Sort(addressed) => {
                // A button that opens the list of orders, saying the one in use.
                let names = [view.sort.label()];
                let (cells, x) = control(area, &names, Chevron::Opens, measure);
                let width = cells.chars().count() as u16;
                let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                let what = (cells.as_str(), &names[..], Chevron::Opens);
                let drop = control_drop(&all, index, measure);
                draw_control(grid, (x, y), what, (on_it, drop), (measure, theme));
                // At the row's end, the button that resolves what agents say they addressed.
                if let Some((cells, x)) = resolve_all(area, (*addressed, view), measure) {
                    let from = grid.painted_so_far();
                    let width = cells.chars().count() as u16;
                    let on_it = hover.is_some_and(|h| h.1 == y && h.0 >= x && h.0 < x + width);
                    let fill = theme.secondary(body.bg, on_it);
                    let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(width), 1.0);
                    grid.panel(ground, 0, Some(body.bg), None);
                    let style = Style {
                        bg: if measure.in_cells() { fill } else { body.bg },
                        fg: theme.text.fg,
                        ..body
                    };
                    let label = resolve_all_label(*addressed);
                    grid.button(x, y, &cells, &label, fill, style);
                    grid.nudge_since(from, head_end(area, view).1);
                    grid.lift_since(from, -drop);
                }
            }
            Line::Addressed(_) => {
                for (label, cells, x) in row_of(area, &ADDRESSED_BUTTONS, measure) {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    let fill = theme.secondary(card, on_it);
                    let style = Style {
                        bg: fill,
                        fg: inner.fg,
                        ..inner
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::RemoteHead(yours, theirs) => {
                grid.label_at(a.text, text_x, y, yours, dim, right, SMALL);
                let Some(theirs) = theirs else { continue };
                let quiet = Style {
                    // A step quieter than the head's words, with a 4.5 to 1 floor on the
                    // sidebar's ground: half a step from the words was 3.55 to 1 in light.
                    fg: crate::theme::readable(
                        mix(theme.gutter.fg, theme.sidebar.bg, 0.75),
                        theme.sidebar.bg,
                        4.5,
                    ),
                    ..dim
                };
                if yours.is_empty() {
                    grid.label_at(a.text, text_x, y, theirs, quiet, right, SMALL);
                    continue;
                }
                let x = a.end - measure.width(theirs, small());
                // Its words end on the card's right edge; its cells, a letter each, end at the
                // pane's text edge, or the last letters were cut where small words are narrow.
                let cells = right.saturating_sub(theirs.chars().count() as u16);
                let cell = (x.floor() as u16).min(cells);
                grid.label_at(x, cell, y, theirs, quiet, right, SMALL);
            }
            Line::Deck(id, deck, row) => {
                // All quiet, on the card's own colour, which a lit card's tint is, but Post to
                // Doc or Retry, the one thing to do with a draft, or Open in Doc where it may be
                // there already, filled; Edit, Delete and Open
                // in Doc plain words until pointed at, at the last row's end.
                let card = card_fill(*id);
                let short = is_short(*id, draft, view);
                let (rows, at_end) = deck_rows(area, (*deck, short), view, measure);
                let placed = rows.into_iter().nth(*row).unwrap_or_default();
                for (index, (label, cells, x)) in placed.into_iter().enumerate() {
                    let by = match ends_row(label, *deck, (*row, index)) {
                        true => at_end,
                        false => nudge,
                    };
                    let on_it = on_its_button(y, &cells, x, by);
                    let main = is_main(label, *deck, (*row, index));
                    let boxed = is_boxed(label, *deck);
                    let plain = !boxed && ends_row(label, *deck, (*row, index));
                    let fill = match (main, on_it, plain) {
                        (true, true, _) => theme.quiet_button(theme.button),
                        (true, false, _) => theme.button,
                        (_, true, true) => theme.secondary(card, false),
                        (_, _, false) => theme.secondary(card, on_it),
                        (_, false, true) => card,
                    };
                    let fg = if main {
                        theme.button_text
                    } else if plain && !on_it {
                        // On a lit card's accent tint the plain words fell to 4.28 to 1;
                        // they're lifted against the ground they actually stand on.
                        crate::theme::readable(theme.secondary_words(), card, 4.5)
                    } else {
                        inner.fg
                    };
                    let style = Style {
                        bg: fill,
                        fg,
                        ..inner
                    };
                    let drawn = grid.painted_so_far();
                    if label == MORE {
                        draw_more(grid, (x, y), &cells, (fill, style), measure);
                    } else if let Some(icon) = button_icon(label) {
                        icon_button(grid, (x, y), (&cells, label, icon), (fill, style), measure);
                    } else {
                        grid.button(x, y, &cells, label, fill, style);
                    }
                    grid.nudge_since(drawn, by);
                }
            }
            Line::ReplyPost(id, _, posting, row) => {
                // On the card's own colour, as its other buttons are.
                let card = card_fill(*id);
                let rows = reply_post_rows(*posting, width, measure);
                let labels = rows.into_iter().nth(*row).unwrap_or_default();
                for (index, (label, cells, x)) in
                    row_of(area, &labels, measure).into_iter().enumerate()
                {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    let doubted = matches!(posting, Some(PostState::Doubted(_)));
                    let main = (*row, index) == (0, 0)
                        && match label {
                            POST_REPLY => true,
                            RETRY => !doubted,
                            OPEN_IN_DOC => doubted,
                            _ => false,
                        };
                    let fill = match (main, on_it) {
                        (true, true) => theme.quiet_button(theme.button),
                        (true, false) => theme.button,
                        _ => theme.secondary(card, on_it),
                    };
                    let style = Style {
                        bg: fill,
                        fg: if main { theme.button_text } else { inner.fg },
                        ..inner
                    };
                    match button_icon(label) {
                        Some(icon) => {
                            let what = (cells.as_str(), label, icon);
                            icon_button(grid, (x, y), what, (fill, style), measure);
                        }
                        None => grid.button(x, y, &cells, label, fill, style),
                    }
                }
            }
            Line::BoxHead(_, boxed, what) => {
                // Its word on a chip in its colour, then the kind and who said it, or who made
                // the words and how many there are.
                let ground = theme.sidebar.bg;
                let chip = boxed.chip();
                let tone = boxed.tone(theme);
                let x = a.text + POLISH_IN;
                let wide = pill_width(chip, measure);
                let bounds = Bounds::cells(x, y as f32 + PILL.0, wide, PILL.1);
                grid.panel(bounds, 34, Some(mix(tone, ground, 0.22)), None);
                let tag = Style {
                    fg: tone,
                    bg: ground,
                    ..inner
                };
                let at = x + PILL_ROOM;
                grid.label_at(at, at.floor() as u16, y, chip, tag, right, SMALL);
                let after = x + wide + PILL_AIR;
                let said = Style {
                    fg: theme.gutter.fg,
                    bg: ground,
                    ..inner
                };
                // Its cells after the chip's, a letter each, so the screen's text has both.
                let cell =
                    (at.floor() as u16 + chip.chars().count() as u16 + 1).max(after.floor() as u16);
                grid.label_at(after, cell, y, what, said, right, SMALL);
            }
            Line::BoxRow(_, row) => {
                let words = Style {
                    bg: theme.sidebar.bg,
                    ..inner
                };
                let x = a.text + POLISH_IN;
                grid.label_at(x, x.floor() as u16, y, row, words, right, 100);
            }
            Line::BoxChoice(_, boxed, _) => {
                let ground = theme.sidebar.bg;
                let filled = *boxed == Boxed::Polished;
                for (index, (label, cells, x)) in
                    box_row(area, *boxed, measure).into_iter().enumerate()
                {
                    let on_it = on_its_button(y, &cells, x, nudge);
                    // Use This a quiet button; Keep Mine and Dismiss plain words until pointed
                    // at.
                    let quiet = filled && index == 0;
                    let fill = match (quiet, on_it) {
                        (true, _) => theme.secondary(ground, on_it),
                        (_, true) => theme.secondary(ground, false),
                        _ => ground,
                    };
                    let style = Style {
                        bg: fill,
                        fg: if !quiet && !on_it {
                            theme.secondary_words()
                        } else {
                            inner.fg
                        },
                        ..inner
                    };
                    grid.button(x, y, &cells, label, fill, style);
                }
            }
            Line::Gap => {}
        }
        if actions {
            // A row of buttons stands on the card's left column, but for those at its end,
            // which `Buttons` puts in their place itself.
            if !matches!(line, Line::Deck(..)) {
                grid.nudge_since(from, nudge);
            }
            // A box's buttons stand with its words, `POLISH_DROP` down, inside it.
            if !matches!(line, Line::BoxChoice(..)) {
                grid.lift_since(from, -ACTIONS_DROP);
            }
        }
        if matches!(
            line,
            Line::BoxHead(..) | Line::BoxRow(..) | Line::BoxChoice(..)
        ) && !measure.in_cells()
        {
            grid.lift_since(from, -POLISH_DROP);
        }
    }
    // The thumb in the middle of the air right of the cards.
    let thumb_x = (a.right + f32::from(area.right())) / 2.0;
    draw_thumb(grid, area, (all.len(), top), thumb_x, (measure, theme));
    grid.keep_to_rows(begun, area.y, area.bottom());
    Drawn { rows: all, top }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    /// A card's Markdown is laid out and drawn by what the client gives it (`View::markdown`):
    /// the page's layout in the terminal and on the frame route, and the words as written on a
    /// client without one, as Desktop's state route is.
    #[test]
    fn a_cards_markdown_is_drawn_by_what_the_client_gives() {
        #[derive(Debug)]
        struct Loud;
        struct Said(String);
        impl PageRow for Said {
            fn letters(&self) -> String {
                self.0.clone()
            }
            fn count(&self) -> usize {
                self.0.chars().count()
            }
            fn glyphs_before(&self, x: f32) -> usize {
                (x.max(0.0) as usize).min(self.count())
            }
            fn source_of(&self, range: (usize, usize)) -> Option<(usize, usize)> {
                Some(range)
            }
            fn source_at(&self, x: f32) -> Option<usize> {
                Some(x.max(0.0) as usize)
            }
            fn boxed(&self) -> bool {
                false
            }
            fn line(&self) -> usize {
                0
            }
            fn as_any(&self) -> &dyn std::any::Any {
                self
            }
        }
        impl Markdown for Loud {
            fn is_markdown(&self, words: &str) -> bool {
                words.contains("**")
            }
            fn lay_out(&self, words: &str, _: f32, _: u8, _: &dyn Measure) -> Vec<Rc<dyn PageRow>> {
                vec![Rc::new(Said(words.replace("**", "").to_uppercase()))]
            }
            fn plain(&self, words: &str, _: &dyn Measure) -> String {
                words.replace("**", "")
            }
            fn draw_blocks(
                &self,
                _: &mut Grid,
                _: &[(&dyn PageRow, f32)],
                _: (f32, f32, cellix_render::Rgb),
                _: (&dyn Measure, &Theme),
            ) {
            }
            fn draw_row(
                &self,
                grid: &mut Grid,
                row: &dyn PageRow,
                look: &crate::markdown::Look,
                _: (&dyn Measure, &Theme),
            ) {
                let x = look.x as u16;
                grid.put_str(
                    x,
                    look.y,
                    &row.letters(),
                    Style::default(),
                    look.right as u16,
                );
            }
        }
        let thread: Thread = serde_json::from_str(
            r#"{"id":1,"file":"a.md","line":1,"quote":"","text":"a **bold** word"}"#,
        )
        .unwrap();
        let threads = [&thread];
        let drawn = |markdown: &dyn Markdown| {
            let view = View {
                markdown,
                ..View::default()
            };
            let shown: Shown = (&threads, None, "", (0, false), view);
            let area = Rect::new(0, 0, 60, 24);
            let mut grid = Grid::new(60, 24, Style::default());
            draw(
                &mut grid,
                area,
                shown,
                0,
                None,
                (&CellMeasure, &Theme::default()),
            );
            grid.text()
        };
        let loud = drawn(&Loud);
        assert!(loud.contains("A BOLD WORD"), "{loud}");
        let plain = drawn(&Plain);
        assert!(plain.contains("a **bold** word"), "{plain}");
        assert!(!plain.contains("BOLD"), "{plain}");
    }

    /// The "⋯" on the reviewer's card is a box, and the box ends on the card's right column with
    /// the line and the words over it: placed as plain dots are, by its dots, it stood 9 px
    /// past them (#333).
    #[test]
    fn the_box_that_opens_a_cards_menu_ends_with_the_card() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        for measure in measures {
            for width in 16..100 {
                let area = Rect::new(7, 0, width, 40);
                let end = across(area, View::default(), measure).end;
                let deck = Deck::Local("Send to Agent", true);
                let (rows, nudge) = deck_rows(area, (deck, false), View::default(), measure);
                let (label, cells, x) = rows.last().unwrap().last().unwrap();
                assert_eq!(*label, MORE);
                let at = f32::from(*x + cells.chars().count() as u16) + nudge;
                assert!((at - end).abs() < 0.01, "{width}: {at} for {end}");
            }
        }
    }

    /// No two of a card's buttons share a column, however narrow the panel and long the
    /// agent's name, and a press on the "⋯" where it's painted opens the menu. In a panel of
    /// 28 columns the button that sends reached under it, and took the press (#333).
    #[test]
    fn a_press_on_a_cards_menu_never_sends_the_comment() {
        let thread: Thread =
            serde_json::from_str(r#"{"id":1,"file":"a.md","line":1,"quote":"","text":"open"}"#)
                .unwrap();
        let threads = [&thread];
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let agents = ["", "Pi", "Claude Code", "An agent with a very long name"];
        for measure in measures {
            for (agent, compact, lit) in agents.iter().flat_map(|agent| {
                [
                    (true, None),
                    (true, Some(1)),
                    (false, None),
                    (false, Some(1)),
                ]
                .map(|(compact, lit)| (agent, compact, lit))
            }) {
                for width in 16..100 {
                    let view = View {
                        compact,
                        lit,
                        ..View::default()
                    };
                    let shown: Shown = (&threads, None, agent, (0, false), view);
                    let area = Rect::new(0, 0, width, 40);
                    let what = format!("{width} columns, {agent:?}, {compact}, {lit:?}");
                    let deck = Deck::Local(send_words(agent), true);
                    let (rows, _) = deck_rows(area, (deck, is_short(1, None, view)), view, measure);
                    for row in &rows {
                        for two in row.windows(2) {
                            let end = two[0].2 + two[0].1.chars().count() as u16;
                            assert!(end < two[1].2, "{what}: {row:?}");
                        }
                    }
                    // One button sends, on the card wherever "Send" fits beside the "⋯", and
                    // in its menu where it doesn't.
                    let a = across(area, view, measure);
                    let columns = |cells: &str| cells.chars().count() as f32;
                    let on_card: Vec<_> = rows
                        .iter()
                        .flatten()
                        .filter(|(label, ..)| is_send(label))
                        .collect();
                    let menu = more_of(area, shown, 1, measure);
                    let in_menu = menu.iter().filter(|(label, _)| is_send(label));
                    let hits: Vec<Hit> = on_card
                        .iter()
                        .map(|(label, ..)| deck_hit(label, 1))
                        .chain(in_menu.map(|(_, hit)| *hit))
                        .collect();
                    assert_eq!(hits, [Hit::Ask(1)], "{what}: {rows:?}, {menu:?}");
                    let least = columns(&chip_cells(SEND_SHORT, measure))
                        + 1.0
                        + columns(&plain_cells(MORE, measure));
                    if least <= a.end - a.text {
                        assert_eq!(on_card.len(), 1, "{what}: it fits: {rows:?}");
                    }
                    for (_, cells, _) in on_card {
                        let end = a.text + columns(cells);
                        assert!(end <= a.end + 0.01, "{what}: past the card: {rows:?}");
                    }
                    // The pointer is on the card, as it is for a press: a short one's buttons
                    // stand only then.
                    let on = lines(shown, text_width(area, view, measure), measure)
                        .iter()
                        .position(|line| matches!(line, Line::Header(..)))
                        .map(|row| (3, row as u16));
                    let mut grid = Grid::new(width, 40, Style::default());
                    let look = (measure, &Theme::default());
                    draw(&mut grid, area, shown, 0, on, look);
                    let (x, y) = if measure.in_cells() {
                        (0..40)
                            .flat_map(|y| (0..width).map(move |x| (x, y)))
                            .filter(|(x, y)| grid.cell(*x, *y).symbol == MORE)
                            .map(|(x, y)| (x, f32::from(y) + 0.5))
                            .next_back()
                    } else {
                        grid.paint.iter().rev().find_map(|paint| match paint {
                            Paint::Icon {
                                bounds: b,
                                icon: Icon::More,
                                ..
                            } => {
                                let unit = cellix_render::UNIT;
                                let y = (b.y + b.h / 2) as f32 / unit as f32;
                                Some((((b.x + b.w / 2) / unit) as u16, y))
                            }
                            _ => None,
                        })
                    }
                    .unwrap_or_else(|| panic!("{what}: no ⋯ painted"));
                    let press = (f32::from(x) + 0.5, y as u16, y);
                    assert_eq!(
                        hit(area, shown, 0, press, measure),
                        Some(Hit::More(1)),
                        "{what}"
                    );
                }
            }
        }
    }

    use cellix_wire::review::threads::Sent;

    #[derive(Debug)]
    struct Linked(bool);
    impl Docs for Linked {
        fn has_link(&self, _: &str) -> bool {
            self.0
        }
    }

    /// One of the reviewer's comments on a remote doc, `state` as its post stands, or its
    /// reply's.
    fn on_a_doc(id: u32, state: &str, reply: bool) -> Thread {
        let posted = r#"{"state":{"is":"posted","at":1}}"#;
        let (own, replies) = if reply {
            let said = format!(r#"[{{"author":"{YOU}","text":"Under it","remote":{state}}}]"#);
            (posted, said)
        } else {
            (state, "[]".to_string())
        };
        let mut thread: Thread = serde_json::from_str(&format!(
            r#"{{"id":{id},"file":"a.md","line":1,"quote":"","text":"Mine","remote":{own},"replies":{replies}}}"#
        ))
        .unwrap();
        // Never in the file: it's this program that can't know.
        let its = thread.replies.iter_mut().map(|r| &mut r.remote);
        for remote in its.chain([&mut thread.remote]).flatten() {
            remote.doubted = state == DOUBTED && remote.state == Sent::Posting;
        }
        thread
    }

    const DOUBTED: &str = r#"{ "state": {"is":"posting"} }"#;

    /// A card of a comment that may have been posted says to look in the document first
    /// wherever it can be posted again, a short one too, whose Retry is on it or behind its
    /// "\u{22ef}" (codex-review).
    #[test]
    fn a_retry_that_could_post_twice_is_never_without_its_warning() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let thread = on_a_doc(1, DOUBTED, false);
        let threads = [&thread];
        for measure in measures {
            for (link, lit) in [
                (true, None),
                (false, None),
                (true, Some(1)),
                (false, Some(1)),
            ] {
                for width in 24..80 {
                    let docs = Linked(link);
                    let view = View {
                        compact: true,
                        lit,
                        docs: Some(&docs),
                        ..View::default()
                    };
                    let shown: Shown = (&threads, None, "", (0, false), view);
                    let area = Rect::new(0, 0, width, 40);
                    let what = format!("{width} columns, link {link}, {lit:?}");
                    let all = lines(shown, text_width(area, view, measure), measure);
                    let deck = all.iter().find_map(|line| match line {
                        Line::Deck(1, deck, _) => Some(*deck),
                        _ => None,
                    });
                    assert_eq!(deck, Some(Deck::Remote(PostState::Doubted(link))), "{what}");
                    let said: Vec<&str> = (all.iter())
                        .filter_map(|line| match line {
                            Line::Failure(words) => Some(words.trim()),
                            _ => None,
                        })
                        .collect();
                    let why = "Look in the document first: Retry could post it twice.";
                    assert_eq!(said.join(" "), why, "{what}");
                }
            }
        }
    }

    /// The buttons on a card in the pixels, as each is painted: pressed at its edges, at its
    /// foot and in its middle it does the same, whatever stands beside it or under it, on every
    /// kind of card, from narrow to wide. A foot reached into the row under it, whose button took
    /// the press, and an edge past the button's cells.
    #[test]
    fn a_cards_button_is_pressed_where_its_painted() {
        const DRAFT: &str = r#"{"state":{"is":"draft"}}"#;
        const FAILED: &str = r#"{"state":{"is":"failed","why":"away"}}"#;
        let local = |more: &str| -> Thread {
            serde_json::from_str(&format!(
                r#"{{"id":1,"file":"a.md","line":1,"quote":"","text":"Mine"{more}}}"#
            ))
            .unwrap()
        };
        let mut under_a_draft = on_a_doc(1, DRAFT, true);
        under_a_draft.remote = on_a_doc(1, DRAFT, false).remote;
        let mut two = on_a_doc(1, DOUBTED, true);
        two.replies.extend(on_a_doc(1, DOUBTED, true).replies);
        let rewrite = r#","replies":[{"author":"Claude","text":"Rewrite: Said better"}]"#;
        let cards = [
            on_a_doc(1, DOUBTED, false),
            on_a_doc(1, DOUBTED, true),
            two,
            on_a_doc(1, DRAFT, false),
            on_a_doc(1, FAILED, false),
            on_a_doc(1, DRAFT, true),
            under_a_draft,
            local(""),
            local(rewrite),
        ];
        let docs = Linked(true);
        let mut feet = 0;
        for (cell, step) in [((17, 37), 4), ((8, 18), 11), ((6, 13), 11)] {
            let measure = cellix_render::FontMeasure::new(cell.0, cell.1);
            for (card, thread) in cards.iter().enumerate() {
                let threads = [thread];
                let widths = (24..110).step_by(step);
                for (width, compact) in widths.flat_map(|w| [(w, false), (w, true)]) {
                    let view = View {
                        compact,
                        docs: Some(&docs),
                        send: Some(2),
                        ..View::default()
                    };
                    let shown: Shown = (&threads, None, "Claude", (0, false), view);
                    let area = Rect::new(2, 3, width, 60);
                    let mut grid = Grid::new(width + 4, 66, Style::default());
                    draw(
                        &mut grid,
                        area,
                        shown,
                        0,
                        None,
                        (&measure, &Theme::default()),
                    );
                    let unit = cellix_render::UNIT as f32;
                    for region in grid.regions() {
                        if !matches!(region.kind, cellix_render::RegionKind::Button(_)) {
                            continue;
                        }
                        let its = region.bounds;
                        let (left, wide) = (its.x as f32 / unit, its.w as f32 / unit);
                        let (top, tall) = (its.y as f32 / unit, its.h as f32 / unit);
                        let at = |x: f32, y: f32| hit(area, shown, 0, (x, y as u16, y), &measure);
                        let middle = at(left + wide / 2.0, top + tall / 2.0);
                        let what = format!("{cell:?}, card {card}, {width}, {compact}, {region:?}");
                        assert!(middle.is_some(), "{what}");
                        let foot = top + tall - 0.01;
                        feet += usize::from(foot as u16 > top as u16);
                        for x in [left + 0.05, left + wide / 2.0, left + wide - 0.05] {
                            for y in [top + 0.05, top + tall / 2.0, foot] {
                                assert_eq!(at(x, y), middle, "{x}, {y}: {what}");
                            }
                        }
                    }
                }
            }
        }
        assert!(feet > 200, "{feet} reach into the row under theirs");
    }

    /// Check My Review on the pane's last row, with Send under it and so never drawn: the strip
    /// at the row's foot, where Send's lifted top would be, presses nothing, and it sent the
    /// comments (codex-review). A row taller, Send is there and has its press, and both are
    /// pressed to the edges they're painted to.
    #[test]
    fn a_send_that_isnt_drawn_is_never_pressed() {
        let measure = cellix_render::FontMeasure::new(17, 37);
        let thread: Thread =
            serde_json::from_str(r#"{"id":1,"file":"a.md","line":1,"quote":"","text":"Mine"}"#)
                .unwrap();
        let threads = [&thread];
        for edge in [0.0, 0.5] {
            let view = View {
                send: Some(1),
                edge,
                ..View::default()
            };
            let shown: Shown = (&threads, None, "", (0, false), view);
            let tall = Rect::new(0, 0, 60, 60);
            let all = lines(shown, text_width(tall, view, &measure), &measure);
            let check = all.iter().position(|l| matches!(l, Line::Check(..)));
            let check = check.unwrap() as u16;
            assert!(matches!(all[check as usize + 1], Line::Deliver(1)));
            let painted = |rows: u16| {
                let area = Rect::new(0, 0, 60, rows);
                let mut grid = Grid::new(60, 60, Style::default());
                draw(
                    &mut grid,
                    area,
                    shown,
                    0,
                    None,
                    (&measure, &Theme::default()),
                );
                let unit = cellix_render::UNIT as f32;
                let buttons = grid.regions().iter().filter(|region| {
                    matches!(region.kind, cellix_render::RegionKind::Button(_))
                        && region.bounds.x as f32 / unit > 20.0
                        && (region.bounds.y as f32 / unit) < f32::from(check + 2) - 0.3
                });
                let place = |b: Bounds| (b.x as f32 / unit, (b.x + b.w) as f32 / unit);
                buttons.map(|b| place(b.bounds)).collect::<Vec<_>>()
            };
            let press = |rows: u16, x: f32, y: f32| {
                hit(
                    Rect::new(0, 0, 60, rows),
                    shown,
                    0,
                    (x, y as u16, y),
                    &measure,
                )
            };
            let strip = f32::from(check) + 0.95;
            let middle = f32::from(check) + 0.4;
            let cut = painted(check + 1);
            assert_eq!(cut.len(), 1, "Check My Review alone, {edge}");
            let (left, right) = cut[0];
            let mut x = 0.5;
            while x < 60.0 {
                assert_eq!(press(check + 1, x, strip), None, "column {x}, {edge}");
                x += 0.5;
            }
            for x in [left + 0.05, right - 0.05] {
                assert_eq!(press(check + 1, x, middle), Some(Hit::Check), "{x}, {edge}");
            }
            let whole = painted(check + 2);
            assert_eq!(whole.len(), 2, "and Send under it, {edge}");
            let (left, right) = whole[1];
            for x in [left + 0.05, right - 0.05] {
                for y in [strip, middle + 1.0] {
                    assert_eq!(
                        press(check + 2, x, y),
                        Some(Hit::SendAll),
                        "{x}, {y}, {edge}"
                    );
                }
            }
        }
    }

    /// Copy alone on a draft reply's last row, over the wider Post to Doc (codex-review): the
    /// column past Copy's cells is Copy's still, as it's painted there, and one past what's
    /// painted is nothing's at its foot. Both posted the comment.
    #[test]
    fn the_edge_of_copy_never_posts_whats_under_it() {
        const DRAFT: &str = r#"{"state":{"is":"draft"}}"#;
        let measure = cellix_render::FontMeasure::new(8, 18);
        let mut thread = on_a_doc(1, DRAFT, true);
        thread.remote = on_a_doc(1, DRAFT, false).remote;
        let threads = [&thread];
        let docs = Linked(true);
        let view = View {
            docs: Some(&docs),
            ..View::default()
        };
        let shown: Shown = (&threads, None, "", (0, false), view);
        let area = Rect::new(0, 0, 24, 60);
        let inside = text_width(area, view, &measure);
        let all = lines(shown, inside, &measure);
        let last = |line: &Line| matches!(line, Line::ReplyPost(..));
        let copy = all.iter().rposition(last).unwrap();
        let Line::ReplyPost(_, _, posting, row) = &all[copy] else {
            unreachable!()
        };
        let labels = reply_post_rows(*posting, inside, &measure)[*row].clone();
        assert_eq!(labels, [COPY]);
        let post = copy + 1;
        assert!(matches!(all[post], Line::Deck(_, _, 0)), "right under it");
        let (_, cells, start) = row_of(area, &labels, &measure).remove(0);
        let past = f32::from(start) + cells.chars().count() as f32;
        let at = |x: f32, y: f32| hit(area, shown, 0, (x, y as u16, y), &measure);
        let foot = post as f32 + 0.02;
        let copied = Some(Hit::CopyWords(1, Some(0)));
        assert_eq!(at(past + 0.5, foot), copied);
        assert_eq!(at(past + 0.5, copy as f32 + 0.5), copied);
        assert_eq!(at(past + 2.5, foot), None);
        assert_eq!(at(past + 2.5, post as f32 + 0.5), Some(Hit::Post(1, None)));
        assert_eq!(at(past - 1.0, post as f32 + 0.5), Some(Hit::Post(1, None)));
    }

    /// The very press that posted it again (codex-review): the foot of Open in Doc at 24
    /// columns, with Retry in the row under it. And Retry's own middle is Retry's.
    #[test]
    fn the_foot_of_open_in_doc_never_posts_again() {
        let measure = cellix_render::FontMeasure::new(17, 37);
        for reply in [None, Some(0)] {
            let thread = on_a_doc(1, DOUBTED, reply.is_some());
            let threads = [&thread];
            let docs = Linked(true);
            let view = View {
                docs: Some(&docs),
                ..View::default()
            };
            let shown: Shown = (&threads, None, "", (0, false), view);
            let area = Rect::new(0, 0, 24, 60);
            let all = lines(shown, text_width(area, view, &measure), &measure);
            let row = |which: usize| {
                all.iter().position(|line| match line {
                    Line::Deck(_, _, row) => reply.is_none() && *row == which,
                    Line::ReplyPost(_, _, _, row) => reply.is_some() && *row == which,
                    _ => false,
                })
            };
            let (open, retry) = (row(0).unwrap() as u16, row(1).unwrap() as u16);
            assert_eq!(retry, open + 1);
            let at = |y: u16, within: f32| {
                let press = (f32::from(area.x) + 7.5, y, f32::from(y) + within);
                hit(area, shown, 0, press, &measure)
            };
            assert_eq!(at(open, 0.5), Some(Hit::OpenInDoc(1)));
            assert_eq!(at(open + 1, 0.02), Some(Hit::OpenInDoc(1)), "{reply:?}");
            assert_eq!(at(retry, 0.5), Some(Hit::Post(1, reply)));
        }
    }

    /// Of two replies that may both have been posted, each has its own warning, its own Open in
    /// Doc and a Retry that posts it and not the other; the card's own Open in Doc is left out.
    #[test]
    fn each_reply_that_may_have_been_posted_is_retried_by_itself() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let mut thread = on_a_doc(1, DOUBTED, true);
        thread.replies.extend(on_a_doc(1, DOUBTED, true).replies);
        let threads = [&thread];
        let docs = Linked(true);
        for measure in measures {
            for width in 24..100 {
                let view = View {
                    docs: Some(&docs),
                    ..View::default()
                };
                let shown: Shown = (&threads, None, "", (0, false), view);
                let area = Rect::new(0, 0, width, 60);
                let inside = text_width(area, view, measure);
                let mut pressed = Vec::new();
                let mut warned = Vec::new();
                for (y, line) in lines(shown, inside, measure).iter().enumerate() {
                    match line {
                        Line::Failure(words) => warned.push(words.trim().to_string()),
                        Line::ReplyPost(_, _, posting, row) => {
                            let labels = &reply_post_rows(*posting, inside, measure)[*row];
                            for (label, _, x) in row_of(area, labels, measure) {
                                let press = (f32::from(x) + 1.5, y as u16, y as f32 + 0.5);
                                pressed.push((label, hit(area, shown, 0, press, measure)));
                            }
                        }
                        Line::Deck(_, deck, _) => {
                            assert_eq!(*deck, Deck::Opened(PostState::Posted), "{width}");
                        }
                        _ => {}
                    }
                }
                let its = |n| {
                    [
                        (OPEN_IN_DOC, Some(Hit::OpenInDoc(1))),
                        (RETRY, Some(Hit::Post(1, Some(n)))),
                        (COPY, Some(Hit::CopyWords(1, Some(n)))),
                    ]
                };
                assert_eq!(pressed, [its(0), its(1)].concat(), "{width}");
                let why = "Look in the document first: Retry could post it twice.";
                assert_eq!(warned.join(" "), format!("{why} {why}"), "{width}");
            }
        }
    }

    /// A card's own Open in Doc gives way to that of a reply that may have been posted, and
    /// stands where the reply isn't shown or has none (claude-1).
    #[test]
    fn a_cards_open_in_doc_gives_way_to_its_replys() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let mut theirs = on_a_doc(1, DOUBTED, true);
        theirs.author = "Ann".to_string();
        for (thread, posting) in [
            (on_a_doc(1, DOUBTED, true), PostState::Posted),
            (theirs, PostState::Theirs),
        ] {
            let threads = [&thread];
            for measure in measures {
                for (link, compact) in [(true, false), (false, false), (true, true)] {
                    for width in 24..100 {
                        let docs = Linked(link);
                        let view = View {
                            compact,
                            docs: Some(&docs),
                            ..View::default()
                        };
                        let shown: Shown = (&threads, None, "", (0, false), view);
                        let area = Rect::new(0, 0, width, 60);
                        let what = format!("{width}, {posting:?}, link {link}, short {compact}");
                        let wide = text_width(area, view, measure);
                        let all = lines(shown, wide, measure);
                        let deck = all.iter().find_map(|line| match line {
                            Line::Deck(1, deck, _) => Some(*deck),
                            _ => None,
                        });
                        let deck = deck.unwrap();
                        let its = link && !compact;
                        let expected = if its {
                            Deck::Opened(posting)
                        } else {
                            Deck::Remote(posting)
                        };
                        assert_eq!(deck, expected, "{what}");
                        let laid = deck_labels(deck, is_short(1, None, view), wide, measure);
                        let at_foot = (laid.rows.iter().flatten())
                            .chain(&laid.ends)
                            .chain(&laid.more)
                            .filter(|label| **label == OPEN_IN_DOC)
                            .count();
                        let on_reply = (all.iter())
                            .filter(|line| {
                                matches!(
                                    line,
                                    Line::ReplyPost(_, _, Some(PostState::Doubted(true)), 0)
                                )
                            })
                            .count();
                        assert_eq!((at_foot, on_reply), (!its as usize, its as usize), "{what}");
                    }
                }
            }
        }
    }

    /// A reply's plain buttons are filled as the card's own are, on a card that's lit too: they
    /// had the resting card's fill there, and Retry was hardly seen (claude-1).
    #[test]
    fn a_replys_buttons_are_filled_as_their_cards_are() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let thread = on_a_doc(1, DOUBTED, true);
        let threads = [&thread];
        let docs = Linked(true);
        let theme = Theme::default();
        for measure in measures {
            let mut fills = Vec::new();
            for lit in [None, Some(1)] {
                let view = View {
                    lit,
                    docs: Some(&docs),
                    ..View::default()
                };
                let shown: Shown = (&threads, None, "", (0, false), view);
                let area = Rect::new(0, 0, 100, 40);
                let wide = text_width(area, view, measure);
                let mut grid = Grid::new(100, 40, Style::default());
                draw(&mut grid, area, shown, 0, None, (measure, &theme));
                let mut on_reply = Vec::new();
                let mut own = None;
                for (y, line) in lines(shown, wide, measure).iter().enumerate() {
                    let fill = |x: u16| grid.cell(x + 1, y as u16).style.bg;
                    match line {
                        Line::ReplyPost(_, _, posting, row) => {
                            let labels = &reply_post_rows(*posting, wide, measure)[*row];
                            let placed = row_of(area, labels, measure);
                            on_reply.extend(placed.iter().map(|(label, _, x)| (*label, fill(*x))));
                        }
                        Line::Deck(_, deck, 0) => {
                            let short = is_short(1, None, view);
                            let (rows, _) = deck_rows(area, (*deck, short), view, measure);
                            own = Some(fill(rows[0][0].2));
                        }
                        _ => {}
                    }
                }
                let own = own.unwrap();
                assert_eq!(
                    on_reply,
                    [(OPEN_IN_DOC, theme.button), (RETRY, own), (COPY, own)],
                    "{lit:?}"
                );
                fills.push(own);
            }
            assert_ne!(fills[0], fills[1], "a lit card has a fill of its own");
        }
    }

    /// Where words `said` on row `y` are painted, from where to where, and in what colour: as
    /// much of them as is shown, which is all, or it fails. None where they're not painted.
    fn drawn_whole(
        grid: &Grid,
        y: usize,
        said: &str,
        measure: &dyn Measure,
    ) -> Option<(f32, f32, cellix_render::Rgb)> {
        let unit = cellix_render::UNIT;
        grid.paint.iter().find_map(|paint| match paint {
            Paint::Text {
                x,
                y: at,
                max_width,
                text,
                color,
                ..
            } if text == said && *at == y as i32 * unit => {
                let from = *x as f32 / unit as f32;
                let wide = measure.width(text.trim_end(), small());
                let shown = *max_width as f32 / unit as f32;
                assert!(wide <= shown + 0.01, "{said:?}: {wide} wide, {shown} shown");
                Some((from, from + wide, *color))
            }
            _ => None,
        })
    }

    /// A short card, which leaves its replies out, says how many it has and that the reviewer's
    /// own may have been posted, or wasn't: with no sign of it, who doesn't press the card never
    /// learns it (the ui-expert). A press on that opens the card, which has them all.
    #[test]
    fn a_short_card_says_when_a_reply_isnt_on_the_doc_for_sure() {
        const FAILED: &str = r#"{"state":{"is":"failed","why":"away"}}"#;
        const POSTED: &str = r#"{"state":{"is":"posted","at":1}}"#;
        let pixels = cellix_render::FontMeasure::new(17, 37);
        // Cells this narrow hold few of the small words' letters.
        let narrow = cellix_render::FontMeasure::new(8, 30);
        let measures: [&dyn Measure; 3] = [&pixels, &narrow, &CellMeasure];
        let theme = Theme::default();
        let two = |first: &str, then: &str| {
            let mut thread = on_a_doc(1, first, true);
            thread.replies.extend(on_a_doc(1, then, true).replies);
            thread
        };
        // An agent's answer among them is a reply, and none of the reviewer's.
        let mut answered = on_a_doc(1, DOUBTED, true);
        let mut agents = answered.replies[0].clone();
        (agents.author, agents.remote) = ("Claude Code".to_string(), None);
        answered.replies.insert(0, agents);
        let cases = [
            (answered, "2 replies", "yours may have been posted"),
            (on_a_doc(1, POSTED, true), "1 reply", ""),
            (
                on_a_doc(1, DOUBTED, true),
                "1 reply",
                "yours may have been posted",
            ),
            (on_a_doc(1, FAILED, true), "1 reply", "yours wasn't posted"),
            (two(POSTED, FAILED), "2 replies", "1 of yours wasn't posted"),
            (
                two(FAILED, FAILED),
                "2 replies",
                "2 of yours weren't posted",
            ),
        ];
        for measure in measures {
            for ((thread, count, warned), lit) in
                (cases.iter()).flat_map(|case| [(case, None), (case, Some(1))])
            {
                for width in 24..80 {
                    let view = View {
                        compact: true,
                        lit,
                        ..View::default()
                    };
                    let threads = [thread];
                    let shown: Shown = (&threads, None, "", (0, false), view);
                    let area = Rect::new(0, 0, width, 60);
                    let what = format!("{width} columns, {count} {warned}, {lit:?}");
                    let a = across(area, view, measure);
                    let all = lines(shown, text_width(area, view, measure), measure);
                    let mut grid = Grid::new(width, 60, Style::default());
                    draw(&mut grid, area, shown, 0, None, (measure, &theme));
                    let mut said = (Vec::new(), Vec::new());
                    for (y, line) in all.iter().enumerate() {
                        let Line::Replies(id, plain, red) = line else {
                            continue;
                        };
                        // Whole, inside the card and one after the other, as they're painted.
                        let row = grid.row_text(y as u16);
                        let mut end = a.text;
                        for (part, ink) in [(plain, theme.gutter.fg), (red, theme.error)] {
                            if part.is_empty() {
                                continue;
                            }
                            let place = drawn_whole(&grid, y, part, measure);
                            let (from, to, color) =
                                place.unwrap_or_else(|| panic!("{what}: {part} isn't drawn"));
                            assert!(from >= end - 0.01, "{what}: {part} over what's before it");
                            assert!(to <= a.end + 0.01, "{what}: {part} to {to} of {}", a.end);
                            assert_eq!(color, ink, "{what}: {part}");
                            if measure.in_cells() {
                                assert!(row.contains(part.trim_end()), "{what}: {row}");
                            }
                            end = to;
                        }
                        let press = (a.text.ceil() + 1.5, y as u16, y as f32 + 0.5);
                        let hit = hit(area, shown, 0, press, measure);
                        assert_eq!(hit, Some(Hit::Open(*id)), "{what}");
                        said.0.push(plain.trim_end_matches(" \u{b7} ").trim());
                        said.1.push(red.trim());
                    }
                    let joined = |parts: &[&str]| parts.join(" ").trim().to_string();
                    let expected = if lit.is_some() {
                        (String::new(), String::new())
                    } else if warned.is_empty() {
                        (format!("{count} \u{203a}"), String::new())
                    } else {
                        (count.to_string(), format!("{warned} \u{203a}"))
                    };
                    assert_eq!((joined(&said.0), joined(&said.1)), expected, "{what}");
                    // On more rows than one only where one doesn't hold it.
                    if said.0.len() > 1 {
                        let whole = format!("{count} \u{b7} {warned} \u{203a}");
                        let wide = measure.width(&whole, small());
                        assert!(wide > a.end - a.text - 0.01, "{what}: {wide} fits one row");
                    }
                }
            }
        }
    }

    /// What a short card says of its replies ends as a thing to press does, once, after its last
    /// words, and a press on that mark opens the card: Reply stood nearest, and a reply that may
    /// be on the doc already would have been written again (the ui-expert).
    #[test]
    fn what_a_short_card_says_of_its_replies_shows_that_it_opens() {
        const FAILED: &str = r#"{"state":{"is":"failed","why":"away"}}"#;
        const POSTED: &str = r#"{"state":{"is":"posted","at":1}}"#;
        let pixels = cellix_render::FontMeasure::new(17, 37);
        // Cells this narrow hold few of the small words' letters.
        let narrow = cellix_render::FontMeasure::new(8, 30);
        let measures: [&dyn Measure; 3] = [&pixels, &narrow, &CellMeasure];
        let mut both = on_a_doc(1, DOUBTED, true);
        both.replies.extend(on_a_doc(1, FAILED, true).replies);
        let cases = [
            on_a_doc(1, POSTED, true),
            on_a_doc(1, DOUBTED, true),
            on_a_doc(1, FAILED, true),
            both,
        ];
        let view = View {
            compact: true,
            ..View::default()
        };
        for measure in measures {
            for (case, thread) in cases.iter().enumerate() {
                for width in 24..80 {
                    let what = format!("case {case}, {width} columns");
                    let threads = [thread];
                    let shown: Shown = (&threads, None, "", (0, false), view);
                    let area = Rect::new(0, 0, width, 60);
                    let a = across(area, view, measure);
                    let all = lines(shown, text_width(area, view, measure), measure);
                    let mut grid = Grid::new(width, 60, Style::default());
                    draw(
                        &mut grid,
                        area,
                        shown,
                        0,
                        None,
                        (measure, &Theme::default()),
                    );
                    let rows: Vec<(usize, String)> = (all.iter().enumerate())
                        .filter_map(|(y, line)| match line {
                            Line::Replies(_, plain, red) => Some((y, format!("{plain}{red}"))),
                            _ => None,
                        })
                        .collect();
                    let marks: usize = rows
                        .iter()
                        .map(|(_, r)| r.matches('\u{203a}').count())
                        .sum();
                    assert_eq!(marks, 1, "{what}: {rows:?}");
                    let (y, last) = rows.last().unwrap();
                    let words = last.strip_suffix(" \u{203a}");
                    assert!(
                        words.is_some_and(|w| w.ends_with(char::is_alphabetic)),
                        "{what}: after words, on their row: {rows:?}"
                    );
                    // The mark where it's painted, and shown.
                    let Line::Replies(_, plain, red) = &all[*y] else {
                        unreachable!()
                    };
                    let part = if red.is_empty() { plain } else { red };
                    let (_, end, _) = drawn_whole(&grid, *y, part, measure)
                        .unwrap_or_else(|| panic!("{what}: {part} isn't drawn"));
                    assert!(end <= a.end + 0.01, "{what}: {part} to {end} of {}", a.end);
                    let at = |x: f32, y: f32| hit(area, shown, 0, (x, y as u16, y), measure);
                    let under = *y as f32 + 1.0;
                    let on_mark = at(end - 0.25, *y as f32 + 0.5);
                    assert_eq!(on_mark, Some(Hit::Open(1)), "{what}: a press on the mark");
                    // Each button under it, on both sides of its top edge: the row's foot is
                    // the row's, and the button's top the button's.
                    let unit = cellix_render::UNIT as f32;
                    let mut buttons = 0;
                    for region in grid.regions() {
                        let its = region.bounds;
                        let (top, x) = (its.y as f32 / unit, (its.x + its.w / 2) as f32 / unit);
                        let button = matches!(region.kind, cellix_render::RegionKind::Button(_));
                        if !button || top < under - 0.5 || top >= under + 1.0 {
                            continue;
                        }
                        buttons += 1;
                        assert!(
                            top >= under,
                            "{what}: {region:?} reaches into the row over it"
                        );
                        let over = at(x, under - 0.02);
                        assert_eq!(over, Some(Hit::Open(1)), "{what}: over {region:?}");
                        let on = at(x, top + 0.02);
                        assert!(on.is_some() && on != over, "{what}: {on:?} on {region:?}");
                        assert_eq!(on, at(x, under + 0.5), "{what}: {region:?}");
                    }
                    assert!(
                        buttons > 0 || measure.in_cells(),
                        "{what}: no button under it"
                    );
                }
            }
        }
    }

    /// The counts over a remote doc's comments are never drawn over each other: the others'
    /// takes a row of its own where they don't fit side by side (codex-review).
    #[test]
    fn an_attributed_remote_comment_is_counted_once_and_never_offered_for_posting() {
        let mut theirs = on_a_doc(3, r#"{"state":{"is":"draft"}}"#, false);
        theirs.author = "Ann".into();
        let area = Rect::new(0, 0, 96, 24);
        let mut grid = Grid::new(96, 24, Style::default());
        draw(
            &mut grid,
            area,
            (&[&theirs], None, "", (0, false), View::default()),
            0,
            None,
            (&CellMeasure, &Theme::default()),
        );
        let said = grid.text();
        assert!(
            said.contains("Others: 1") && said.contains("0 drafts"),
            "{said}"
        );
        assert!(
            !said.contains("Post All") && !said.contains("Post to Doc"),
            "{said}"
        );
    }

    #[test]
    fn a_remote_docs_counts_never_stand_on_each_other() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let mut theirs = on_a_doc(5, r#"{"state":{"is":"posted","at":1}}"#, false);
        theirs.author = "Ann".to_string();
        let mine = [
            on_a_doc(1, r#"{"state":{"is":"posted","at":1}}"#, false),
            on_a_doc(2, r#"{"state":{"is":"posting"}}"#, false),
            on_a_doc(3, DOUBTED, false),
            on_a_doc(4, r#"{"state":{"is":"draft"}}"#, false),
        ];
        let threads: Vec<&Thread> = mine.iter().chain([&theirs]).collect();
        for measure in measures {
            let mut heads = Vec::new();
            for width in 24..120 {
                let view = View {
                    compact: width < 60,
                    ..View::default()
                };
                let shown: Shown = (&threads, None, "", (0, false), view);
                let area = Rect::new(0, 0, width, 60);
                let a = across(area, view, measure);
                let all = lines(shown, text_width(area, view, measure), measure);
                let mut grid = Grid::new(width, 60, Style::default());
                let look = (measure, &Theme::default());
                draw(&mut grid, area, shown, 0, None, look);
                let mut said = Vec::new();
                for (y, line) in all.iter().enumerate() {
                    let Line::RemoteHead(yours, theirs) = line else {
                        continue;
                    };
                    let drawn = grid.row_text(y as u16);
                    for words in [Some(yours), theirs.as_ref()].into_iter().flatten() {
                        assert!(drawn.contains(words.as_str()), "{width}: {drawn}");
                        said.extend((!words.is_empty()).then(|| words.clone()));
                    }
                    let wide = |words: &str| measure.width(words, small());
                    let both = wide(yours) + theirs.as_ref().map_or(0.0, |t| wide(t));
                    assert!(
                        both <= a.end - a.text + 0.01,
                        "{width}: {yours}, {theirs:?}"
                    );
                }
                assert_eq!(
                    said.join(" \u{b7} "),
                    "Yours: 1 posted \u{b7} 1 posting \u{b7} 1 unsure \u{b7} 1 draft \u{b7} Others: 1",
                    "{width}"
                );
                let rows = all
                    .iter()
                    .filter(|line| matches!(line, Line::RemoteHead(..)));
                heads.push(rows.count());
            }
            assert!(heads[0] > 1 && heads.last() == Some(&1), "{heads:?}");
            assert!(heads.is_sorted_by(|a, b| a >= b), "{heads:?}");
        }
    }

    /// A reply's buttons stay on its card, on as many rows as they need, and each is pressed
    /// where it's drawn: Open in Doc opens, and only Retry posts (codex-review).
    #[test]
    fn a_replys_buttons_are_pressed_where_they_stand_on_a_narrow_card() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        let states = [
            DOUBTED,
            r#"{"state":{"is":"draft"}}"#,
            r#"{"state":{"is":"failed","why":"away"}}"#,
        ];
        for measure in measures {
            for (state, link) in states.iter().flat_map(|s| [(s, true), (s, false)]) {
                let thread = on_a_doc(1, state, true);
                let threads = [&thread];
                for width in 24..80 {
                    let docs = Linked(link);
                    let view = View {
                        compact: true,
                        lit: Some(1),
                        docs: Some(&docs),
                        ..View::default()
                    };
                    let shown: Shown = (&threads, None, "", (0, false), view);
                    let area = Rect::new(0, 0, width, 60);
                    let what = format!("{width} columns, {state}, link {link}");
                    let inside = text_width(area, view, measure);
                    let a = across(area, view, measure);
                    let all = lines(shown, inside, measure);
                    let mut grid = Grid::new(width, 60, Style::default());
                    let look = (measure, &Theme::default());
                    draw(&mut grid, area, shown, 0, None, look);
                    let mut pressed = Vec::new();
                    for (y, line) in all.iter().enumerate() {
                        let Line::ReplyPost(1, 0, posting, row) = line else {
                            continue;
                        };
                        let labels = &reply_post_rows(*posting, inside, measure)[*row];
                        for (label, cells, x) in row_of(area, labels, measure) {
                            let wide = cells.chars().count() as u16;
                            assert!(f32::from(x + wide) <= a.end + 0.01, "{what}: {label}");
                            assert!(grid.row_text(y as u16).contains(label), "{what}: {label}");
                            let its = match label {
                                OPEN_IN_DOC => Hit::OpenInDoc(1),
                                COPY => Hit::CopyWords(1, Some(0)),
                                VALIDATE => Hit::Validate(1, Some(0)),
                                POLISH => Hit::Polish(1, Some(0)),
                                POST_REPLY | RETRY => Hit::Post(1, Some(0)),
                                _ => panic!("{what}: {label}"),
                            };
                            for x in [x, x + wide - 1] {
                                let press = (f32::from(x) + 0.5, y as u16, y as f32 + 0.5);
                                let hit = hit(area, shown, 0, press, measure);
                                assert_eq!(hit, Some(its), "{what}: {label}");
                            }
                            pressed.push(label);
                        }
                    }
                    let posting = reply_posting(&thread.replies[0], &thread.file, view);
                    assert_eq!(pressed, reply_post_labels(posting), "{what}");
                }
            }
        }
    }

    /// A rewrite's three buttons share a row where they fit; on a narrower card they flow
    /// left to right, as many on a row as fit, Accept Rewrite first: it stood alone on a
    /// narrow card's first row with 400 px free beside it.
    #[test]
    fn a_rewrites_buttons_flow_left_to_right() {
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        for measure in measures {
            assert_eq!(rewrite_rows(200.0, true, measure), vec![REWRITE.to_vec()]);
            assert_eq!(
                rewrite_rows(200.0, false, measure),
                vec![vec![ACCEPT_REWRITE, "Not This"]],
                "a notebook takes no suggestions"
            );
            let one = |label: &str| button_cells(label, measure).chars().count() as f32;
            let gap = f32::from(BUTTON_GAP);
            // Where Accept Rewrite and Apply as Suggestion fit together, they share the first
            // row, which kept Accept Rewrite alone before.
            let two = one(ACCEPT_REWRITE) + gap + one(APPLY_REWRITE);
            assert_eq!(
                rewrite_rows(two, true, measure),
                vec![vec![ACCEPT_REWRITE, APPLY_REWRITE], vec!["Not This"]]
            );
            // At every width, in order, and each row takes the next button where it fits.
            for width in 10..200 {
                let rows = rewrite_rows(width as f32, true, measure);
                assert_eq!(rows.concat(), REWRITE.to_vec(), "{width}: in order");
                for pair in rows.windows(2) {
                    let used: f32 = pair[0].iter().map(|l| one(l) + gap).sum::<f32>() - gap;
                    assert!(
                        used + gap + one(pair[1][0]) > width as f32 + 1.0,
                        "{width}: {} would have fit on the row before",
                        pair[1][0]
                    );
                }
            }
        }
    }

    /// The row of emoji offered for a name ends with "Tab", the key that takes the first of
    /// them, and keeps room for it: in a pane too narrow for every name and the key, the
    /// last names give way. The key gave way before, which words a sixth larger showed in a
    /// window of 150 columns, where it had been in view.
    #[test]
    fn the_emoji_offered_for_a_name_leave_room_for_the_key_that_takes_one() {
        let found = [
            ("🚀", "rocket"),
            ("🪨", "rock"),
            ("🍀", "shamrock"),
            ("🥦", "broccoli"),
            ("🎸", "guitar"),
        ];
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&pixels, &CellMeasure];
        for measure in measures {
            let mut fewer = false;
            for width in 24..=110 {
                let area = Rect::new(0, 0, width, 10);
                let a = across(area, View::default(), measure);
                let right = a.end;
                let spots = suggest_spots((a.text + SUGGEST_LEAD, a.end), &found, measure);
                assert!(!spots.is_empty(), "the first is always offered");
                let (x, wide) = spots[spots.len() - 1];
                if spots.len() > 1 {
                    assert!(
                        x + wide + SUGGEST_KEY <= right,
                        "{width} columns: {} names end at {} of {right}",
                        spots.len(),
                        x + wide
                    );
                }
                fewer |= spots.len() > 1 && spots.len() < found.len();
            }
            assert!(fewer, "some width holds a few of them and the key");
            let wide = across(Rect::new(0, 0, 110, 10), View::default(), measure);
            let all = suggest_spots((wide.text + SUGGEST_LEAD, wide.end), &found, measure);
            assert_eq!(all.len(), found.len(), "a wide pane holds them all");
        }
    }

    #[test]
    fn a_verdict_reads_its_word_and_kind() {
        assert_eq!(
            verdict("Agree (Evidence): yes"),
            Some(("agrees", "Evidence", "yes"))
        );
        assert_eq!(verdict("Disagree: no"), Some(("pushes back", "", "no")));
        assert_eq!(verdict("Thanks"), None);
    }

    /// Counts what it's asked to measure, and measures as the cell tier does.
    struct Counting(Cell<usize>);

    impl Measure for Counting {
        fn advances(&self, text: &str, font: Font) -> Rc<Vec<f32>> {
            self.0.set(self.0.get() + 1);
            CellMeasure.advances(text, font)
        }

        fn in_cells(&self) -> bool {
            true
        }
    }

    /// A paragraph is measured once, whole, however many rows it breaks into: measured a
    /// word at a time, a long list of comments asked for more strings than the measure
    /// keeps, and shaped all of them again at every frame.
    #[test]
    fn a_paragraph_is_measured_once_however_many_rows_it_breaks_into() {
        let text =
            "one two three four five six seven eight\nand a second one, far too long for a row";
        let measure = Counting(Cell::new(0));
        let rows = wrap(text, 12.0, &measure);
        assert_eq!(
            rows,
            [
                "one two",
                "three four",
                "five six",
                "seven eight",
                "and a second",
                "one, far too",
                "long for a",
                "row"
            ]
        );
        assert_eq!(measure.0.get(), 2, "once a paragraph");
        // And they're the rows that measuring each row by itself gives.
        let by_row = |row: &String| CellMeasure.width(row, Font::default()) <= 12.0;
        assert!(rows.iter().all(by_row));

        // What's being written breaks at the same words, measured as few times.
        let measure = Counting(Cell::new(0));
        let spans = wrap_spans(text, 12.0, &measure);
        let typed: Vec<&str> = spans
            .iter()
            .map(|(start, end)| text[*start..*end].trim_end())
            .collect();
        assert_eq!(typed, rows);
        assert_eq!(measure.0.get(), 2);
    }

    /// In pixels the order's button is painted part of a row down, into the empty row
    /// under it, and is pressed where it's painted: not on the bare top of its own row, and
    /// on the part of it that's in the row below. On cells it's its own row, whole.
    #[test]
    fn a_control_painted_down_its_row_is_pressed_where_it_is_painted() {
        let thread: Thread =
            serde_json::from_str(r#"{"id":1,"file":"a.md","line":1,"quote":"","text":"open"}"#)
                .unwrap();
        let threads = [&thread];
        let shown: Shown = (&threads, None, "", (0, false), View::default());
        let area = Rect::new(0, 0, 60, 30);
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let pressed = |measure: &dyn Measure, fine: f32| {
            hit(
                area,
                shown,
                0,
                (f32::from(area.x + SIDE + 2) + 0.5, fine as u16, fine),
                measure,
            )
        };
        let middle = |measure: &dyn Measure| {
            (0..30u8)
                .map(f32::from)
                .find(|row| pressed(measure, row + 0.5) == Some(Hit::Sort))
                .expect("the order's button")
        };
        let row = middle(&pixels);
        assert_eq!(pressed(&pixels, row + 0.2), None, "over the chip");
        assert_eq!(pressed(&pixels, row + 0.6), Some(Hit::Sort));
        assert_eq!(
            pressed(&pixels, row + 1.2),
            Some(Hit::Sort),
            "its foot is in the row under"
        );
        assert_eq!(pressed(&pixels, row + 1.6), None, "under the chip");
        // Its list drops from under what's painted of it, on its row and with its drop, from
        // the pane's text edge where the list's head stands.
        let button = order_button(area, shown, 0, &pixels);
        assert_eq!(button, Some((area.x + SIDE, row as u16, CONTROL_DROP)));

        let row = middle(&CellMeasure);
        assert_eq!(pressed(&CellMeasure, row + 0.2), Some(Hit::Sort));
        assert_eq!(pressed(&CellMeasure, row + 1.2), None);
        assert_eq!(
            order_button(area, shown, 0, &CellMeasure),
            Some((area.x + SIDE, row as u16, 0.0))
        );
    }

    /// A card's buttons flow over rows where one doesn't hold them, in their order, Edit and
    /// Delete at the last row's end; a short card keeps one row, and what doesn't fit it goes
    /// behind its "⋯" in the same order, Edit and Delete last.
    #[test]
    fn a_cards_buttons_flow_and_a_short_one_keeps_one_row() {
        let measure = CellMeasure;
        let deck = Deck::Remote(PostState::Draft);
        let chips = deck_chips(deck);
        let wide = deck_labels(deck, false, 200.0, &measure);
        assert_eq!(wide.rows, [chips.to_vec()]);
        assert_eq!(wide.ends, EDITS);
        assert!(wide.more.is_empty());
        let narrow = deck_labels(deck, false, 26.0, &measure);
        assert!(narrow.rows.len() >= 2, "{:?}", narrow.rows);
        assert_eq!(narrow.rows.concat(), chips, "every one, in order");
        for row in &narrow.rows {
            let cells: usize = row
                .iter()
                .map(|l| chip_cells(l, &measure).chars().count() + 1)
                .sum();
            assert!(cells as f32 <= 26.0 + 2.0, "{row:?} fits");
        }
        let short = deck_labels(deck, true, 26.0, &measure);
        assert_eq!(short.rows.len(), 1);
        assert_eq!(short.ends, [MORE]);
        let all: Vec<&str> = short.rows[0].iter().chain(&short.more).copied().collect();
        let want: Vec<&str> = chips.iter().chain(&EDITS).copied().collect();
        assert_eq!(all, want);
    }

    /// The reviewer's own card has one button to press, Send to the agent by name, then Reply
    /// and Resolve; Validate, Polish, Copy, Edit and Delete are behind its "⋯", wide or short.
    #[test]
    fn the_reviewers_card_sends_to_the_agent_by_name_and_keeps_the_rest_in_its_menu() {
        let measure = CellMeasure;
        let send = send_words("Claude Code");
        assert_eq!(send, "Send to Claude Code");
        assert!(std::ptr::eq(send, send_words("Claude Code")), "made once");
        assert_eq!(send_words("the agent"), "Send to Agent");
        let deck = Deck::Local(send, true);
        for short in [false, true] {
            let laid = deck_labels(deck, short, 200.0, &measure);
            assert_eq!(laid.rows, [vec![send, REPLY, RESOLVE]]);
            assert_eq!(laid.ends, [MORE]);
            assert_eq!(laid.more, [VALIDATE, POLISH, COPY, "Edit", "Delete"]);
        }
        // Too narrow for all three, the short card's last ones go behind the "⋯" too, after
        // what's always there and before Edit and Delete.
        let short = deck_labels(deck, true, 26.0, &measure);
        assert_eq!(short.rows.len(), 1);
        assert_eq!(short.rows[0][0], send);
        let all: Vec<&str> = short.rows[0].iter().chain(&short.more).copied().collect();
        assert_eq!(all.len(), 8, "{all:?}");
        assert_eq!(deck_hit(send, 4), Hit::Ask(4));
        assert_eq!(deck_hit(SEND_ANY, 4), Hit::Ask(4));
    }

    #[test]
    fn text_wraps_at_spaces() {
        let rows = wrap("one two three four", 9.0, &CellMeasure);
        assert_eq!(rows, ["one two", "three", "four"]);
    }

    /// A word wider than the row breaks: an address or a path after a `/`, `?` or `&` that
    /// fills half the row or more, else a `=`, `-`, `_` or `.` that does, never just after its
    /// `://`, and anything else between letters. It starts a row of its own, as a browser's does.
    #[test]
    fn a_word_wider_than_a_row_breaks_where_an_address_reads_best() {
        assert_eq!(
            wrap("abcdefghij", 4.0, &CellMeasure),
            ["abcd", "efgh", "ij"]
        );
        let url = "see https://example.com/a/very/long/path?x=1&y=2 ok";
        assert_eq!(
            wrap(url, 20.0, &CellMeasure),
            [
                "see",
                "https://example.com/",
                "a/very/long/path?",
                "x=1&y=2 ok"
            ]
        );
        assert_eq!(
            wrap("https://abcdefghijklmnop", 9.0, &CellMeasure),
            ["https://a", "bcdefghij", "klmnop"],
            "not right after the scheme"
        );
        // A mark too near the row's start leaves too much of it empty.
        assert_eq!(
            wrap("a-bcdefghijkl", 8.0, &CellMeasure),
            ["a-bcdefg", "hijkl"]
        );
        // Never wider than the row, in pixels too, and nothing lost.
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let long = "Read https://example.com/quill/cellix/blob/main/crates/cellix/src/threads.rs#L954 \
                    and /Users/someone/dev/a_really_long_folder_name/with-more-of-it/file.rs \
                    supercalifragilisticexpialidocious";
        for width in [12.0, 20.0, 31.5] {
            let rows = wrap(long, width, &pixels);
            for row in &rows {
                assert!(
                    pixels.width(row, Font::default()) <= width + 0.05,
                    "{row:?} is wider than {width}"
                );
            }
            let joined: String = rows.concat();
            let letters: String = long.split_whitespace().collect();
            assert_eq!(joined.replace(' ', ""), letters, "nothing lost at {width}");
        }
    }

    /// What's written breaks where the card it becomes does, long words and all: the comment
    /// box's caret stands on `wrap_spans`' rows, and the card's on `wrap`'s.
    #[test]
    fn wrap_and_wrap_spans_break_at_the_same_places() {
        let texts = [
            "one two three four five six seven eight",
            "see https://example.com/a/very/long/path?x=1&y=2 ok",
            "abcdefghijklmnopqrstuvwxyz and then some",
            "a  doubled  space and  https://x.org/a_b-c.d/e?f=g&h=i trailing ",
            "first paragraph with https://example.com/one/two/three\nsecond, its own: supercalifragilistic",
            "  indented words that wrap around",
        ];
        let pixels = cellix_render::FontMeasure::new(17, 37);
        let measures: [&dyn Measure; 2] = [&CellMeasure, &pixels];
        for measure in measures {
            for text in texts {
                for width in [6.0, 9.0, 13.0, 20.0, 27.5] {
                    let rows = wrap(text, width, measure);
                    let spans = wrap_spans(text, width, measure);
                    let typed: Vec<&str> = spans
                        .iter()
                        .map(|(start, end)| text[*start..*end].trim_matches(' '))
                        .collect();
                    assert_eq!(typed, rows, "{text:?} at {width}");
                    // The spans cover what's written, end to end, but for the new lines.
                    let mut at = 0;
                    for (start, end) in &spans {
                        assert!(*start == at || *start == at + 1, "{text:?} at {width}");
                        at = *end;
                    }
                    assert_eq!(at, text.len());
                }
            }
        }
    }

    fn words_at<'t>(text: &'t str, spans: &[(usize, usize)]) -> Vec<&'t str> {
        spans
            .iter()
            .map(|(start, end)| &text[*start..*end])
            .collect()
    }

    #[test]
    fn a_word_that_ends_as_a_pictures_file_does_names_a_picture() {
        let text = "See (shots/a.PNG), then \"b c.jpg\" and .cellix/pasted/p-1.webp. Not a.txt";
        let named = words_at(text, &picture_spans(text));
        assert_eq!(named, ["shots/a.PNG", "c.jpg", ".cellix/pasted/p-1.webp"]);
        // A web address is a link wherever it leads, and an ending alone names nothing.
        let text = "https://example.com/a.png .png and folder/.gif";
        assert!(picture_spans(text).is_empty());
        assert_eq!(
            words_at(text, &link_spans(text)),
            ["https://example.com/a.png"]
        );
        // Both are links to a click, in the order they're written.
        let text = "a.png https://x.org/y b.svg";
        let links = words_at(text, &link_spans(text));
        assert_eq!(links, ["a.png", "https://x.org/y", "b.svg"]);
    }

    #[test]
    fn a_picture_that_is_shown_leaves_the_words_and_one_that_is_not_stays() {
        let figure = crate::markdown::Figure {
            bitmap: cellix_render::Bitmap {
                id: 1,
                width: 40,
                height: 20,
                kind: cellix_render::Pixels::Rgba,
                pixels: std::sync::Arc::new(vec![0; 40 * 20 * 4]),
            },
            width: 4.0,
            height: 1.0,
            baseline: 0.0,
        };
        let mut pictures = Pictures::new();
        pictures.insert("a.png".to_string(), figure.clone());
        let view = View {
            pictures: Some(&pictures),
            ..View::default()
        };
        let (words, held) = shown("Look a.png here, and b.png :+1:", view);
        assert_eq!(words, "Look here, and b.png 👍");
        assert_eq!(held, ["a.png"]);
        let (words, held) = shown("Look\na.png", view);
        assert_eq!((words.as_ref(), held.len()), ("Look", 1));
        // With no pictures to show, every name stays where it was written.
        let (words, held) = shown("Look a.png", View::default());
        assert_eq!((words.as_ref(), held.len()), ("Look a.png", 0));
        // A picture keeps its shape, at its own size where that fits and smaller where not.
        assert_eq!(picture_size(&figure, 40.0), (4.0, 1.0));
        assert_eq!(picture_size(&figure, 2.0), (2.0, 0.5));
        let tall = crate::markdown::Figure {
            width: 10.0,
            height: 32.0,
            ..figure
        };
        assert_eq!(picture_size(&tall, 40.0), (2.5, 8.0));
    }

    /// An answer that begins with a link or a file's name keeps its spelling, and its links
    /// are counted as its card shows them, so a click opens the one under it.
    /// A comment named by its number, as agents write it, and nothing that only looks so.
    #[test]
    fn a_comment_is_mentioned_by_its_number() {
        let ids = |text: &str| -> Vec<(String, u32)> {
            let refs = comment_refs(text).into_iter();
            refs.map(|(s, e, id)| (text[s..e].to_string(), id))
                .collect()
        };
        assert_eq!(
            ids("See #33, comment 4 and Comment #5."),
            [
                ("#33".to_string(), 33),
                ("comment 4".to_string(), 4),
                ("Comment #5".to_string(), 5)
            ]
        );
        assert_eq!(ids("(#7)"), [("#7".to_string(), 7)]);
        for none in [
            "page#33",
            "a/#3",
            "#33a",
            "#",
            "comment",
            "comments 3",
            "x_#2",
            "#1234567",
        ] {
            assert!(ids(none).is_empty(), "{none}");
        }
        // One inside an address is the address's.
        let text = "https://example.com/spec#3 and #4";
        let spans = link_spans(text);
        let words: Vec<&str> = spans.iter().map(|(s, e)| &text[*s..*e]).collect();
        assert_eq!(words, ["https://example.com/spec#3", "#4"]);
        assert_eq!(comment_ref("#4"), Some(4));
        assert_eq!(comment_ref("comment 12"), Some(12));
        assert_eq!(comment_ref("https://example.com/spec#3"), None);
        // Letters that take more than a byte don't trip the search.
        assert_eq!(ids("Ünïcødé, then #8 — ok"), [("#8".to_string(), 8)]);
    }

    #[test]
    fn an_answers_links_are_counted_as_its_card_shows_them() {
        let fields =
            r#""id":3,"file":"a.txt","line":1,"quote":"q","text":"See https://a.example/x""#;
        let mut thread: Thread = serde_json::from_str(&format!("{{{fields}}}")).unwrap();
        thread.replies.push(Reply::new(
            "Claude".to_string(),
            "Agree: https://b.example/y and plot.png".to_string(),
        ));
        let found = links(&thread, View::default());
        assert_eq!(
            found,
            ["https://a.example/x", "https://b.example/y", "plot.png"]
        );
        let (_, _, body) = reply_parts(&thread.replies[0]);
        assert_eq!(body, "https://b.example/y and plot.png");
        assert_eq!(sentence("yes, it does"), "Yes, it does");
    }
}
