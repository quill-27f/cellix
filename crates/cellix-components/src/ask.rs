//! The side question card and its targets in both kinds of window.
use crate::measures::BUTTON_GAP;
use crate::{dialog, field::TextBox, markdown, measures, theme::Theme, threads};
use cellix_render::{Bounds, Font, Grid, Measure, Paint, Rect, Style, on_large_button};
use cellix_wire::ask::{Cli, QUICK};
use std::rc::Rc;

/// The most columns of words the card has: wider than a comment's glance card, which shows a
/// few rows of a comment, since an answer can run to a paragraph or two.
const WIDE: u16 = 56;
/// The fewest columns of words, under which there's no card.
const NARROWEST: u16 = 24;
/// Columns from the card's edge to its words, as every card's.
pub const INSET: u16 = 2;
/// The most rows of answer shown at once; past it the wheel scrolls them.
pub const ANSWER_ROWS: usize = 14;
/// What the buttons say.
pub const ASK: &str = "Ask";
pub const COPY: &str = "Copy";
pub const FOLLOW_UP: &str = "Follow Up";
pub const MAKE_COMMENT: &str = "Make a Comment";
pub const DISMISS: &str = "Dismiss";
pub const TRY_AGAIN: &str = "Try Again";
pub const SET_UP: &str = "Open Integrations";
pub const CANCEL: &str = "Cancel";
/// Keeps the question and its answer in the document's own Notes entry.
pub const KEEP: &str = "Keep in Notes";
/// The choice that asks in a copy of the working agent's conversation.
pub const WITH_AGENT: &str = "With the agent's conversation";
/// The button that shows exactly what Ask will send before it sends it.
pub const PREVIEW: &str = "Preview";
pub const BACK: &str = "Back";

/// Where the card is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// The field, waiting for a question.
    Asking,
    /// Asked; the answer is coming.
    Waiting,
    Answered,
    /// No answer, and why, in words.
    Failed(String),
    /// Nothing installed to ask: the one the setting names, or none.
    Missing(Option<Cli>),
}

/// How many lines of a long question Ask's field shows; past them it keeps the caret's in view.
const FIELD_ROWS: usize = 5;

/// What the card holds, row by row between its edges.
#[derive(Clone)]
pub enum Row {
    /// The question, or what the card asks for, bold; at its end, quietly, who answers.
    Head(String, String),
    /// A line of a field: its words, or its hint while empty, the caret's place in them, what's
    /// selected of them, and where the line starts in the field's text. A field longer than its
    /// box is several, each a line of its words wrapped as a comment's are, under one box.
    Field(String, bool, Option<usize>, Option<(usize, usize)>, usize),
    /// The choice of the agent's conversation, and whether it's chosen.
    Choice(bool),
    /// A row of what's wrong, or of what Ask will send.
    Words(String),
    /// A row of the answer, laid out as a page lays out its Markdown (`card_page`): a table
    /// in its columns, a heading, a list, code. It's a row of the answer as written, its marks
    /// and all, where `Words` showed the marks of a table as rows of pipes.
    Page(Rc<dyn markdown::PageRow>),
    /// What it's doing, quietly, while nothing's come.
    Doing(String),
    /// The pages the question was sent, and the pages the answer cites among them — what a
    /// claim rests on. A supplied page alone is context, not evidence.
    Evidence { sent: Vec<usize>, cited: Vec<usize> },
    /// The page a local answer is about, where no agent saw anything: a real place, and
    /// nothing said to have been sent.
    Here(Vec<usize>),
    /// Pages the answer names that were never sent with the question: references the card
    /// can't back with the material the answer was given.
    Unsupported(Vec<usize>),
}

/// Why a page stands under an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// Sent with the question: the context the answer had.
    Sent,
    /// Cited by the answer among what was sent: evidence for a claim.
    Cited,
    /// The page a local answer is about.
    Here,
}

/// The card as it stands.
#[derive(Clone)]
pub struct Card {
    pub area: Rect,
    rows: Vec<Row>,
    more_above: bool,
    more_below: bool,
    /// The buttons, each as (label, cells, column), on their rows.
    buttons: Vec<Vec<(&'static str, String, u16)>>,
    /// The pages shown under an answer, where each is drawn and why it's there.
    evidence: Vec<(usize, Rect, Why)>,
    /// Which button on the last row is the one to press, filled.
    filled: Option<&'static str>,
}

impl Card {
    /// The pages shown under an answer, as drawn: each with where a press opens it and why.
    pub fn evidence(&self) -> &[(usize, Rect, Why)] {
        &self.evidence
    }

    /// Which button is the card's primary one, for a test: the filled one wherever it
    /// stands.
    pub fn filled(&self) -> Option<&'static str> {
        self.filled
    }

    /// The row of the card's first button row.
    fn button_row(&self) -> u16 {
        self.area
            .bottom()
            .saturating_sub(1 + self.buttons.len() as u16)
    }
}

/// The web addresses in an answer, as the letters they take of its words: a link's words and
/// a bare address both show as a link, and a press on either opens it.
fn answer_links(words: &str) -> Vec<(usize, usize)> {
    markdown::char_spans(words, &threads::web_spans(words))
}

/// The pages an answer cites as "p. 3" or "page 3", in the order it names them, once each.
fn cited_pages(answer: &str) -> Vec<usize> {
    let mut pages: Vec<usize> = Vec::new();
    let words: Vec<&str> = answer.split_whitespace().collect();
    let mut take = |token: &str| {
        let digits = token.trim_matches(|c: char| !c.is_ascii_digit());
        if let Ok(page) = digits.parse::<usize>()
            && page > 0
            && !pages.contains(&page)
        {
            pages.push(page);
        }
    };
    for pair in words.windows(2) {
        let word = pair[0].to_ascii_lowercase();
        if matches!(word.as_str(), "p." | "p" | "page" | "(p.") {
            take(pair[1]);
        }
    }
    for word in &words {
        let lower = word.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("p.")
            .or_else(|| lower.strip_prefix("(p."))
            && !rest.is_empty()
        {
            take(rest);
        }
    }
    pages
}

/// What a page under an answer says: the supplied context, the answer's evidence for a claim
/// among what was sent, or the place a local answer is about.
fn evidence_label(page: usize, why: Why) -> String {
    match why {
        Why::Sent => format!("Sent p. {page}"),
        Why::Cited => format!("Cited p. {page}"),
        Why::Here => format!("On p. {page}"),
    }
}

const CARD_TOP: f32 = 0.4;
const CARD_BOTTOM: f32 = 0.1;
/// The same on a row with room. A title's capitals stand 15 px into their row and a button
/// 5 px short of its row's end, so the panel takes less of its first row than of its last
/// and the two have the same air to its edge, about 22 px in a row of 50.
const CARD_EDGE: (f32, f32) = (0.86, 0.67);
/// As a percentage of a row, about 9 pixels.
pub const CARD_RADIUS: u8 = 26;
/// How far into its first column a card over the side pane starts, where there are pictures.
/// The pane's sheet starts half way into the pane's first column, so a card a column in from
/// the pane stood 6 px from the sheet's edge at its left and 15 at its right; half a column
/// further in, it's a column from the edge on both sides. That column's left half is the
/// pane's sheet, whatever stood there.
pub const PANE_CARD_LEAD: f32 = 0.5;
/// Pixels a card's line and the blended pixel inside it take at its top and its foot.
pub const CARD_LINE_INK: f32 = 2.0;
pub const COMMAND_PADDING: f32 = 12.0;
pub const STOP: &str = "Stop";

pub struct Model<'a> {
    pub phase: &'a Phase,
    pub quote: &'a str,
    pub asked: &'a str,
    pub cli: Option<Cli>,
    pub field: Option<&'a TextBox>,
    pub answer: &'a str,
    pub doing: &'a str,
    pub top: usize,
    pub choice: Option<bool>,
    pub pdf: Option<(&'a str, usize, bool)>,
    pub preview: Option<&'a dyn Fn(f32) -> Vec<Row>>,
    pub state: bool,
    pub sign_in: bool,
}

/// The file and the exact passage the question is about, before any
/// question is sent. No agent or host round trip is needed to show it.
pub fn page_preview(file: &str, quote: &str, width: f32, measure: &dyn Measure) -> Vec<Row> {
    let mut rows = vec![
        Row::Head("What Ask will send".into(), String::new()),
        Row::Words(file.to_string()),
    ];
    let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
    if !quote.is_empty() {
        for line in threads::wrap(
            &format!("The words the question is on: {quote}"),
            width,
            measure,
        ) {
            rows.push(Row::Words(line));
        }
    }
    rows.push(Row::Words(
        "The whole document is sent with the question.".to_string(),
    ));
    rows
}

/// The same about output: whose it is, and all of it.
pub fn output_preview(tab: &str, text: &str, width: f32, measure: &dyn Measure) -> Vec<Row> {
    let mut rows = vec![
        Row::Head("What Ask will send".into(), String::new()),
        Row::Words(format!("{tab}'s output")),
    ];
    for line in threads::wrap(text.trim(), width, measure) {
        rows.push(Row::Words(line));
    }
    rows
}

/// What a question about a PDF is on, in words: the passage picked, the region, or how the page
/// begins.
pub fn page_quote(name: &str, page: usize, picked: &str, region: bool, words: &str) -> String {
    if region {
        return format!("a region on page {page}");
    }
    if !picked.trim().is_empty() {
        return picked.to_string();
    }
    let begins: Vec<&str> = words.split_whitespace().take(6).collect();
    if begins.is_empty() {
        format!("Page {page} of {name}")
    } else {
        format!("{}…", begins.join(" "))
    }
}

/// A PDF's question before it's sent: what the agent will be given of the page.
pub struct PageSent<'a> {
    pub file: &'a str,
    pub page: usize,
    pub quote: &'a str,
    /// The page's words from its text layer; none where they haven't come to this window.
    pub text: Option<&'a str>,
    pub region: bool,
    /// Where the region's picture is, once it's been cropped.
    pub crop: Option<&'a str>,
    /// Whether the agent reads pictures.
    pub pictures: bool,
}

impl PageSent<'_> {
    pub fn rows(&self, width: f32, measure: &dyn Measure) -> Vec<Row> {
        let mut rows = vec![
            Row::Head("What Ask will send".to_string(), String::new()),
            Row::Words(format!("{}, page {}", self.file, self.page)),
        ];
        let mut say = |words: &str| {
            let lines = threads::wrap(words, width, measure);
            rows.extend(lines.into_iter().map(Row::Words));
        };
        let picture = self.region && (self.crop.is_some() || self.pictures);
        if self.region {
            match self.crop {
                Some(at) => say(&format!(
                    "A region on the page, not a passage. Its picture, cropped from the rendered \
                     page, is at {at} and will be sent."
                )),
                None if picture => say("A region on the page. Its picture will be sent."),
                None => say("Words only: the region's picture isn't sent."),
            }
        } else if !self.quote.trim().is_empty() {
            say(&format!("Quoted words: {}", self.quote));
        }
        match self.text.map(str::trim) {
            None => say("The whole page's words are sent with the question."),
            Some("") if picture => say("This page has no text layer; its picture is sent."),
            Some("") => say(
                "This page has no text layer, so no words of it are sent; the answer says what's \
                 missing.",
            ),
            Some(text) => {
                say("The whole page, as the agent gets it:");
                say(text);
            }
        }
        rows
    }
}

pub trait Sheets {
    fn over_pane(&self, area: Rect) -> bool;
    fn edges(&self, grid: &mut Grid);
}

pub struct Surface<'a> {
    pub measure: &'a dyn Measure,
    pub theme: &'a Theme,
    pub markdown: &'a dyn markdown::Markdown,
    pub pointer: Option<(f32, f32)>,
    pub sheets: Option<&'a dyn Sheets>,
}

pub enum Hit {
    Button(&'static str),
    Choice,
    Page(usize),
    Link(String),
    Field(usize),
}

impl Card {
    pub fn hit(&self, surface: &Surface<'_>, at: (f32, f32), answer: &str) -> Option<Hit> {
        let (x, y) = (at.0 as u16, at.1 as u16);
        if let Some((page, ..)) = self
            .evidence
            .iter()
            .find(|(_, rect, _)| rect.contains(x, y))
        {
            return Some(Hit::Page(*page));
        }
        let pressed = self.buttons.iter().enumerate().find_map(|(n, row)| {
            let y = self.button_row() + n as u16;
            row.iter().find_map(|(label, cells, x)| {
                let width = cells.chars().count() as u16;
                on_large_button((*x, y), width, at).then_some(*label)
            })
        });

        if let Some(label) = pressed {
            return Some(Hit::Button(label));
        }
        if let Some(place) = surface.field_place(self, at, false) {
            return Some(Hit::Field(place));
        }
        let row = self
            .rows
            .get(usize::from(y.checked_sub(self.area.y + 1)?))?;
        if matches!(row, Row::Choice(_)) {
            return Some(Hit::Choice);
        }
        let Row::Page(laid) = row else { return None };
        let words = answer.trim();
        let links = answer_links(words);
        let at = laid.source_at(at.0 - f32::from(self.area.x + INSET));
        let address = at.and_then(|at| {
            let link = links
                .iter()
                .find(|(s, e)| *s <= at && at < *e)
                .or_else(|| {
                    let spans = threads::web_spans(words);
                    let (s, e) = markdown::link_span(words, at, &spans)?;
                    let found = markdown::char_spans(words, &[(s, e)]);
                    links.iter().find(|span| Some(*span) == found.first())
                })?;
            Some(
                words
                    .chars()
                    .skip(link.0)
                    .take(link.1 - link.0)
                    .collect::<String>(),
            )
        });

        address.map(Hit::Link)
    }
}
impl Surface<'_> {
    pub fn card_buttons_right(&self, area: Rect, labels: &[&str]) -> Vec<(String, u16)> {
        let placed = self.card_buttons(0, labels);
        let end = placed
            .last()
            .map_or(0, |(cells, x)| x + cells.chars().count() as u16);
        let start = area.right().saturating_sub(2 + end).max(area.x + 2);
        placed
            .into_iter()
            .map(|(cells, x)| (cells, x + start))
            .collect()
    }

    /// A card's buttons as (cells, x), from `x` along, each padded alike, which only a
    /// measured width gives proportional text. Showing what'll be sent stands clear of the
    /// quick questions by a wider gap, as the wrapping that fits them on a row counts.
    fn card_buttons(&self, mut x: u16, labels: &[&str]) -> Vec<(String, u16)> {
        labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let cells = measures::button_cells(label, self.measure);
                let at = x;
                let gap = match labels.get(i + 1) {
                    None => 0,
                    Some(next) if *next == PREVIEW => BUTTON_GAP * 3,
                    Some(_) => BUTTON_GAP,
                };
                x += cells.chars().count() as u16 + gap;
                (cells, at)
            })
            .collect()
    }
    /// How far into its first column a card's panel starts where there are pictures,
    /// `PANE_CARD_LEAD`, so its words, two columns into its cells, are 24 px in from its edge:
    /// over the side pane, where it stands a column in from each of the pane's sides, its panel
    /// is then 16 px from the pane's lines, and over the file its words stood 32 px in where
    /// over the pane they stood 24 (the release review of next). Nothing on cells.
    pub fn card_lead(&self, _area: Rect) -> f32 {
        if self.measure.in_cells() {
            0.0
        } else {
            PANE_CARD_LEAD
        }
    }

    /// How far a card in a corner of `sheet` is painted under its rows, in rows, so its panel's
    /// foot stands as far over the line at its sheet's foot as its side stands in from the
    /// sheet's side line. Nothing on cells or on the terminal's line.
    pub fn card_drop(&self, sheet: Rect, area: Rect, last: measures::DialogLast) -> f32 {
        let Some((wide, tall)) = self.measure.cell_pixels() else {
            return 0.0;
        };
        if !self.corner_cards_stand() || tall == 0 {
            return 0.0;
        }
        let (wide, tall) = (wide as f32, tall as f32);
        let line = measures::line_pixels(self.measure);
        let (_, foot) = self.card_ends(last, self.card_lead(area));
        let side = f32::from(sheet.right().saturating_sub(area.right())) * wide - line;
        let rows = f32::from(sheet.bottom().saturating_sub(area.bottom()));
        let under = (rows + foot) * tall - line;
        // In whole pixels, so its panel's edges stay as sharp as `card_ends` makes them.
        ((under - side).round() / tall).clamp(-0.5, 0.5)
    }

    /// Whether a card in a sheet's corner stands over the sheet's foot (`card_drop`): where
    /// there are pictures and a row has room.
    pub fn corner_cards_stand(&self) -> bool {
        !self.measure.in_cells()
            && self.measure.cell_pixels().is_some()
            && measures::roomy(self.measure)
    }

    /// How far right of their cells a card's buttons are painted, in columns, so the last ends
    /// `card_room` from the card's right edge, 24 px of its ground inside its line, as its words'
    /// ink starts from its left: their cells end two columns in, which left 34 px (the release
    /// review of next), and from `CARD_INSET` alone they kept 22 px of ground where the words
    /// kept 24. Nothing on cells, where the words and the buttons are both two columns in.
    pub fn card_button_nudge(&self) -> f32 {
        measures::columns(Self::card_room(), self.measure)
            .map_or(0.0, |inset| (2.0 - inset).max(0.0))
    }

    /// The pixels from a card's edge to what stands inside it, on every side: `CARD_INSET` of
    /// its ground, and its line and the blended pixel inside it.
    pub fn card_room() -> f32 {
        measures::CARD_INSET + CARD_LINE_INK
    }
    /// A card whose panel starts `lead` columns into its first column where there are
    /// pictures (`PANE_CARD_LEAD`), the pane's sheet before it, on the rows between its first
    /// and last. What it holds last before its buttons, words or a control, sets how far its
    /// words are raised (`card_lift`) and with them where its panel starts. Its panel is
    /// painted `drop` rows under where its rows put it, and what it holds is moved with it by
    /// what draws that.
    pub fn draw_card_led(
        &self,
        grid: &mut Grid,
        area: Rect,
        (lead, last, drop): (f32, measures::DialogLast, f32),
    ) {
        let theme = self.theme;
        let plain = self.measure.in_cells();
        let lead = if plain { 0.0 } else { lead };
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let under = grid.painted_so_far();
        let right = area.right().min(grid.width());
        let (top, foot) = self.card_ends(last, lead);
        let bounds = Bounds::cells(
            f32::from(area.x) + lead,
            f32::from(area.y) + top + drop,
            f32::from(area.w) - lead,
            f32::from(area.h) - top - foot,
        );
        let stands = f32::from(area.y) + top + drop;
        let ends = f32::from(area.bottom()) - foot + drop;
        for y in area.y..area.bottom().min(grid.height()) {
            let edge = y == area.y || y + 1 == area.bottom();
            if plain || !edge {
                // What of the row its panel leaves over or under itself, dropped: the card's
                // own ground showed there, a strip 5 px tall over its top line. It's what
                // stood there before, a stretch of one colour at a time.
                let at = f32::from(y);
                let bare = [(at, stands.min(at + 1.0)), (ends.max(at), at + 1.0)];
                let mut grounds = Vec::new();
                if !plain && bare.iter().any(|(from, to)| to > from) {
                    for x in area.x..right {
                        let ground = grid.cell(x, y).style.bg;
                        match grounds.last_mut() {
                            Some((_, wide, last)) if *last == ground => *wide += 1,
                            _ => grounds.push((x, 1u16, ground)),
                        }
                    }
                }
                grid.fill(Rect::new(area.x, y, area.w, 1), base);
                for (x, wide, ground) in grounds {
                    for (from, to) in bare.iter().filter(|(from, to)| to > from) {
                        let strip = Bounds::cells(f32::from(x), *from, f32::from(wide), to - from);
                        grid.panel(strip, 0, Some(ground), None);
                    }
                }
                if lead > 0.0 {
                    // The sheet it's on, the pane's or the file's, whatever stood in that
                    // column: a terminal's cursor there showed half of itself beside the card.
                    let over_pane = self.sheets.is_some_and(|s| s.over_pane(area));
                    let sheet = if over_pane {
                        theme.sidebar.bg
                    } else {
                        theme.text.bg
                    };
                    grid.fill(Rect::new(area.x, y, 1, 1), Style { bg: sheet, ..base });
                    let left = Bounds::cells(f32::from(area.x), f32::from(y), lead, 1.0);
                    grid.panel(left, 0, Some(sheet), None);
                }
                continue;
            }
            // Behind its rounded ends, the colour of whatever each cell stands on: a card in
            // the corner can lie over the file, the side pane and the line between them. It's
            // painted too, a stretch of one colour at a time, over any words painted there:
            // a page's or a pane's would otherwise show their tops over the card.
            let mut x = area.x;
            while x < right {
                let under = grid.cell(x, y).style.bg;
                let mut end = x + 1;
                while end < right && grid.cell(end, y).style.bg == under {
                    end += 1;
                }
                grid.fill(Rect::new(x, y, end - x, 1), Style { bg: under, ..base });
                let ground = Bounds::cells(f32::from(x), f32::from(y), f32::from(end - x), 1.0);
                grid.panel(ground, 0, Some(under), None);
                x = end;
            }
        }
        // That ground lies over the sheets' edges, and the frame's column between them, on
        // the two rows the card covers only part of. They're drawn again there, under it:
        // a card across both sheets left a notch in them over and under itself.
        if !plain {
            for y in [area.y, area.bottom().saturating_sub(1)] {
                let from = grid.painted_so_far();
                if let Some(s) = self.sheets {
                    s.edges(grid)
                }
                grid.keep_to_rows(from, y, y + 1);
            }
            // Its panel covers only part of those two rows and of its first column, and a
            // picture under it shows whole past its line: an equation under the Ask card's
            // foot lost 29 px of its first line (the release review of 0.12.0, q4).
            grid.pictures_again_in(under, area);
        }
        grid.popup(bounds, CARD_RADIUS, theme.popup, theme.popup_border);
    }

    /// How far into its first row a card's panel starts and how far short of its last row's
    /// end it stops: on a row with room, where its title's capitals and its buttons' foot
    /// have the air its sides have (`measures::card_parts`), its words being raised to stand
    /// `DIALOG_GAP` over its buttons; on the terminal's line `CARD_TOP` and `CARD_BOTTOM`.
    /// Moved to the nearest whole pixel where the cell's size is known, so the lines along its
    /// top and bottom are as sharp as its sides'.
    pub fn card_ends(&self, last: measures::DialogLast, lead: f32) -> (f32, f32) {
        let parts = measures::card_parts(last, self.card_side(lead), self.measure);
        let (top, bottom) = match parts {
            Some((_, top, bottom)) => (top, bottom),
            None if measures::roomy(self.measure) => CARD_EDGE,
            None => (CARD_TOP, CARD_BOTTOM),
        };
        match self.measure.cell_pixels() {
            Some((_, tall)) if tall > 0 => {
                let tall = tall as f32;
                ((top * tall).round() / tall, (bottom * tall).round() / tall)
            }
            _ => (top, bottom),
        }
    }

    /// The pixels a card keeps over its title's capitals and under its buttons, as measured
    /// in from its line: `CARD_INSET`, and the line and the blended pixel inside it, which take
    /// 2 px of what the panel's edge is placed by. From the words' 25.5 px at its side, the
    /// stopped and logout cards measured 22 and 23, and from two columns the install card over
    /// the file 29 (the release review of next).
    pub fn card_side(&self, _lead: f32) -> f32 {
        Self::card_room()
    }

    /// How far a card's words are raised in their rows, so `last` stands `DIALOG_GAP` over its
    /// buttons where a row has room (`measures::card_parts`); nothing on the terminal's line,
    /// where an empty row parts them. The words and a command's box move together with it.
    pub fn card_lift(&self, last: measures::DialogLast, lead: f32) -> f32 {
        let parts = measures::card_parts(last, self.card_side(lead), self.measure);
        parts.map_or(0.0, |(lift, ..)| lift)
    }

    /// The rows a card leaves empty between its words and its buttons: one on the terminal's
    /// line, where a button all but fills its row, and none on a row with room, where it
    /// stands in air of its own. A whole empty row there was 50 px of nothing in a card.
    fn card_gap(&self) -> u16 {
        dialog::gap(self.measure)
    }

    /// A card's row of buttons, the first the one to press, on a card dropped `drop` rows under
    /// its rows (`card_drop`), which a pointer's place is taken against.
    fn draw_card_buttons(
        &self,
        grid: &mut Grid,
        (y, drop): (u16, f32),
        placed: &[(String, u16)],
        (labels, filled): (&[&str], Option<usize>),
    ) {
        self.draw_card_buttons_waiting(grid, (y, drop), placed, (labels, filled), &[]);
    }

    /// A card's row of buttons, those `waiting` with the dimmed words of a button that can't
    /// act yet and never filled (#185).
    pub fn draw_card_buttons_waiting(
        &self,
        grid: &mut Grid,
        (y, drop): (u16, f32),
        placed: &[(String, u16)],
        (labels, filled): (&[&str], Option<usize>),
        waiting: &[usize],
    ) {
        let theme = self.theme;
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        // Painted right of their cells, so the last ends as far from the card's right edge as
        // its words start from its left.
        let nudge = self.card_button_nudge();
        let from = grid.painted_so_far();
        for (i, (cells, x)) in placed.iter().enumerate() {
            // The answer, filled wherever it stands in its row: a card's purpose isn't always
            // its rightmost button.
            let wait = waiting.contains(&i);
            let first = filled == Some(i) && !wait;
            let width = cells.chars().count() as u16;
            let (px, py) = self.pointer.unwrap_or_default();
            let at = (px - nudge, py - drop);
            let hovered = !wait && self.pointer.is_some() && on_large_button((*x, y), width, at);
            // A quiet button stands a step further off what's behind it when pointed at, as
            // every one that isn't the main one does.
            let quiet = theme.quiet_button(theme.popup);
            let fill = match (first, hovered) {
                (true, _) => theme.button,
                (false, true) => theme.quiet_button(quiet),
                (false, false) => quiet,
            };
            let style = Style {
                fg: if first {
                    theme.button_text
                } else if wait {
                    theme.popup_dim
                } else {
                    theme.text.fg
                },
                bg: fill,
                ..base
            };
            grid.large_button(*x, y, cells, labels[i], fill, style);
        }
        grid.nudge_since(from, nudge);
    }

    pub fn field_place(&self, card: &Card, at: (f32, f32), clamp: bool) -> Option<usize> {
        let (x_cell, y_cell) = (at.0 as u16, at.1 as u16);
        let area = card.area;
        // The field's lines, each with its row, its words and where they start.
        let lines: Vec<(u16, &str, usize)> = card
            .rows
            .iter()
            .enumerate()
            .filter_map(|(n, r)| match r {
                Row::Field(words, hint, _, _, start) => {
                    let words = if *hint { "" } else { words.as_str() };
                    Some((area.y + 1 + n as u16, words, *start))
                }
                _ => None,
            })
            .collect();
        let (top, bottom) = (lines.first()?.0, lines.last()?.0);
        let x = area.x + INSET;
        let right = area.right().saturating_sub(INSET);
        let on = (top..=bottom).contains(&y_cell) && x_cell + 1 >= x && x_cell < right;
        if !clamp && !on {
            return None;
        }
        let row = y_cell.clamp(top, bottom);
        let (_, text, line_start) = *lines.iter().find(|(y, _, _)| *y == row)?;
        let lead = self.card_lead(area);
        let inset = measures::columns(Self::card_room(), self.measure);
        let start = match inset {
            Some(inset) => {
                let left = f32::from(area.x) + lead + inset;
                let pad = measures::columns(COMMAND_PADDING, self.measure);
                left + pad.unwrap_or(0.0)
            }
            None => f32::from(x),
        };
        let mut edge = if self.measure.in_cells() {
            start.floor()
        } else {
            start
        };
        let advances = self.measure.advances(text, Font::default());
        let mut letters = 0;
        for advance in advances.iter() {
            if at.0 < edge + advance / 2.0 {
                break;
            }
            edge += advance;
            letters += 1;
        }
        // Past a wrapped line's last letter is the next line's start, which is the same place.
        Some(
            line_start
                + text
                    .char_indices()
                    .nth(letters)
                    .map_or(text.len(), |(at, _)| at),
        )
    }

    pub fn layout(
        &self,
        side: &Model<'_>,
        (area, first, last, starts): (Rect, u16, u16, f32),
    ) -> Option<Card> {
        let room = area.w.saturating_sub(2 + INSET * 2);
        let words = WIDE.min(room);
        if words < NARROWEST {
            return None;
        }
        let wide = words + INSET * 2;
        let width = f32::from(words);
        let mut rows = self.side_rows(side, width);
        let buttons = self.side_labels(side);
        // The buttons on as few rows as they fit on, each row ending at the card's right.
        let mut lines: Vec<Vec<&'static str>> = vec![Vec::new()];
        let mut used = 0;
        for label in buttons {
            let cells = measures::button_cells(label, self.measure).chars().count() as u16;
            // Showing what'll be sent and sending it stand clear of the quick questions by
            // a wider gap, not a row of their own: a row grew the card into the words below
            // a long question.
            let gap = if label == PREVIEW && used > 0 {
                BUTTON_GAP * 3
            } else if used == 0 {
                0
            } else {
                BUTTON_GAP
            };
            let more = if used == 0 { cells } else { cells + gap };
            if used > 0 && used + more > words {
                lines.push(Vec::new());
                used = 0;
            }
            used += if used == 0 { cells } else { cells + gap };
            if let Some(line) = lines.last_mut() {
                line.push(label);
            }
        }
        // Edges, rows, a gap where a row has no room, and the buttons.
        let fixed = 2 + self.card_gap() + lines.len() as u16;
        let wanted = u16::try_from(rows.len())
            .unwrap_or(u16::MAX)
            .saturating_add(fixed);
        let under = area.bottom().saturating_sub(last + 1);
        let over = first.saturating_sub(area.y);
        let (top, tall) = if wanted <= under {
            (last + 1, wanted)
        } else if wanted <= over {
            (first - wanted, wanted)
        } else if under >= over {
            (last + 1, under)
        } else {
            (area.y, over)
        };
        if tall < fixed + 1 {
            return None;
        }
        // Too tall for the room: the answer's rows scroll, the head and the field stay.
        let fits = usize::from(tall - fixed);
        let mut more_above = false;
        let mut more_below = false;
        if rows.len() > fits {
            let head = rows
                .iter()
                .take_while(|r| matches!(r, Row::Head(..)))
                .count();
            let tail = rows
                .iter()
                .rev()
                .take_while(|r| matches!(r, Row::Field(..)))
                .count();
            let body = rows.len() - head - tail;
            let shown = fits.saturating_sub(head + tail).max(1);
            let skip = side.top.min(body.saturating_sub(shown));
            more_above = skip > 0;
            more_below = skip + shown < body;
            let mut kept: Vec<Row> = rows[..head].to_vec();
            kept.extend(
                rows[head + skip..head + skip + shown.min(body)]
                    .iter()
                    .cloned(),
            );
            kept.extend(rows[rows.len() - tail..].iter().cloned());
            rows = kept;
        }
        let tall = rows.len() as u16 + fixed;
        let left = if side.pdf.is_some() {
            // Over the reader, the card keeps a column of ground from either side of the pane.
            area.x + area.w.saturating_sub(wide + 1) / 2
        } else {
            (starts - f32::from(INSET)).round().max(0.0) as u16
        };
        let left = left
            .min(area.right().saturating_sub(wide + 1))
            .max(area.x + 1);
        let card_area = Rect::new(left, top, wide, tall);
        let first_buttons = card_area.bottom().saturating_sub(1 + lines.len() as u16);
        let placed = lines
            .iter()
            .enumerate()
            .map(|(n, labels)| {
                let row = Rect::new(card_area.x, first_buttons + n as u16, card_area.w, 1);
                let cells = self.card_buttons_right(row, labels);
                labels
                    .iter()
                    .zip(cells)
                    .map(|(label, (cells, x))| (*label, cells, x))
                    .collect()
            })
            .collect();
        let filled = match side.phase {
            Phase::Asking => Some(ASK),
            _ if side.field.is_some() => Some(ASK),
            Phase::Missing(_) => Some(SET_UP),
            // Keeping a document's answer is what the card is for.
            Phase::Answered if side.pdf.is_some() => Some(KEEP),
            _ => None,
        };
        // Where the sent and cited pages are drawn, and what a press on each opens.
        let evidence = rows
            .iter()
            .enumerate()
            .find_map(|(n, row)| match row {
                Row::Evidence { sent, cited } => Some((
                    n as u16,
                    sent.iter()
                        .map(|page| (*page, Why::Sent))
                        .chain(cited.iter().map(|page| (*page, Why::Cited)))
                        .collect::<Vec<_>>(),
                )),
                Row::Here(pages) => Some((
                    n as u16,
                    pages.iter().map(|page| (*page, Why::Here)).collect(),
                )),
                _ => None,
            })
            .map(|(n, pages)| {
                let y = card_area.y + 1 + n;
                let mut x = card_area.x + INSET;
                let mut placed = Vec::new();
                for (page, why) in pages {
                    let label = evidence_label(page, why);
                    // Its letters' room at the least, so no reference loses its number.
                    let wide = (self.measure.width(&label, Font::default()).ceil() as u16)
                        .max(label.chars().count() as u16)
                        .max(1);
                    if x + wide > card_area.right().saturating_sub(INSET) {
                        break;
                    }
                    placed.push((page, Rect::new(x, y, wide, 1), why));
                    x += wide + 1;
                }
                placed
            })
            .unwrap_or_default();
        Some(Card {
            area: card_area,
            rows,
            more_above,
            more_below,
            buttons: placed,
            evidence,
            filled,
        })
    }

    /// The card's buttons, in order, the one to press last.
    fn side_labels(&self, side: &Model<'_>) -> Vec<&'static str> {
        if side.preview.is_some() {
            return vec![BACK, ASK];
        }
        let quick = QUICK.iter().map(|(label, _)| *label);
        match side.phase {
            Phase::Asking => quick.chain([PREVIEW, ASK]).collect(),
            _ if side.field.is_some() => vec![CANCEL, ASK],
            Phase::Waiting if side.state => vec![STOP, DISMISS],
            Phase::Waiting => vec![DISMISS],
            Phase::Answered => {
                // Cellix answered here only when no agent was run: a scan answered from its
                // picture still has the agent that saw it.
                let local = side.cli.is_none() && side.pdf.is_some_and(|p| p.2);
                let mut labels = vec![COPY];
                // A local answer has no conversation to follow up in.
                if !local {
                    labels.push(FOLLOW_UP);
                }
                labels.push(MAKE_COMMENT);
                // A question about a document can be kept in its own Notes, outside it.
                if side.pdf.is_some() {
                    labels.push(KEEP);
                }
                labels.push(DISMISS);
                labels
            }
            Phase::Failed(_) if side.sign_in => vec![DISMISS, SET_UP, TRY_AGAIN],
            Phase::Failed(_) => vec![DISMISS, TRY_AGAIN],
            Phase::Missing(_) => vec![DISMISS, SET_UP],
        }
    }

    /// A field's rows: its words wrapped to its box, as a comment's are in theirs, at most
    /// `FIELD_ROWS` of them, the ones round the caret when there are more. Its words went on
    /// one row, past the box's right edge, where they couldn't be seen.
    fn field_rows(&self, field: &TextBox, hint: &str, width: f32) -> Vec<Row> {
        if field.is_empty() {
            return vec![Row::Field(hint.to_string(), true, Some(0), None, 0)];
        }
        let text = field.text();
        // Inside the box: its padding each side where there are pictures, and room at the
        // right for the caret and Vim's mode.
        let pad = measures::columns(COMMAND_PADDING, self.measure).unwrap_or(0.0);
        let mode = field
            .mode_word()
            .map_or(0.0, |word| self.measure.width(word, Font::default()) + 1.0);
        let inside = (width - pad * 2.0 - mode - 1.0).max(4.0);
        let spans = crate::threads::wrap_spans(text, inside, self.measure);
        let (caret, selected) = (field.caret(), field.selection());
        // At one line's end and the next one's start, it's at the start of the next.
        let on = spans
            .iter()
            .rposition(|(start, end)| *start <= caret && caret <= *end)
            .unwrap_or(0);
        let first = on
            .saturating_sub(FIELD_ROWS - 1)
            .min(spans.len().saturating_sub(FIELD_ROWS));
        spans
            .iter()
            .enumerate()
            .skip(first)
            .take(FIELD_ROWS)
            .map(|(index, &(start, end))| {
                let at = (index == on).then(|| caret - start);
                let in_line = selected
                    .map(|(a, b)| (a.clamp(start, end) - start, b.clamp(start, end) - start))
                    .filter(|(a, b)| a < b);
                Row::Field(text[start..end].to_string(), false, at, in_line, start)
            })
            .collect()
    }

    /// What the card says, row by row, its words set to `width` columns.
    fn side_rows(&self, side: &Model<'_>, width: f32) -> Vec<Row> {
        let measure = self.measure;
        let local = side.cli.is_none() && side.pdf.is_some_and(|p| p.2);
        let who = if local && matches!(side.phase, Phase::Answered) {
            // Cellix answered here; no agent saw the question.
            "Cellix".to_string()
        } else {
            side.cli.map_or("", Cli::name).to_string()
        };
        let shown_quote = {
            let words: Vec<&str> = side.quote.split_whitespace().collect();
            let mut shown = words.iter().take(6).copied().collect::<Vec<_>>().join(" ");
            if words.len() > 6 {
                shown.push('…');
            }
            shown
        };
        if let Some(preview) = side.preview {
            return preview(width);
        }
        let mut rows = Vec::new();
        // A PDF's question names the file and page it is about, which may not be the tab in
        // front: the document's Notes can stand there while the page is read.
        if let Some((file, page, _)) = side.pdf {
            rows.push(Row::Doing(format!("on {file}, page {page}")));
        }
        match side.phase {
            Phase::Asking => {
                rows.push(Row::Head(format!("Ask {who}"), String::new()));
                let field = side.field.cloned().unwrap_or_default();
                let hint = format!("Ask about ‘{shown_quote}’…");
                rows.extend(self.field_rows(&field, &hint, width));
                if let Some(choice) = side.choice {
                    rows.push(Row::Choice(choice));
                }
            }
            Phase::Missing(named) => {
                rows.push(Row::Head("Ask needs an agent".to_string(), String::new()));
                let why = match named {
                    Some(cli) => format!(
                        "The Default agent is {}, which isn't installed here. Install it, or \
                         pick another in Settings › Integrations.",
                        cli.name()
                    ),
                    None => "Ask runs Claude Code, Codex or Gemini CLI once in the background, \
                             and none of them is installed here."
                        .to_string(),
                };
                for line in threads::wrap(&why, width, measure) {
                    rows.push(Row::Words(line));
                }
            }
            phase => {
                let both = format!("{} {who}", side.asked);
                if measure.in_cells() && measure.width(&both, Font::default()) > width {
                    // The question and the agent can each fit but collide on one line.
                    rows.push(Row::Head(side.asked.to_string(), String::new()));
                    rows.push(Row::Head(String::new(), who));
                } else {
                    rows.push(Row::Head(side.asked.to_string(), who));
                }
                let body = match phase {
                    Phase::Failed(why) => why.clone(),
                    _ => side.answer.to_string(),
                };
                if body.trim().is_empty() {
                    let doing = if side.doing.is_empty() {
                        "Thinking…".to_string()
                    } else {
                        format!("{}…", side.doing)
                    };
                    rows.push(Row::Doing(doing));
                } else if matches!(phase, Phase::Failed(_)) {
                    let lines = threads::wrap(body.trim(), width, measure);
                    let most = lines.len().min(ANSWER_ROWS.max(1));
                    let skip = side.top.min(lines.len().saturating_sub(most));
                    for line in lines.into_iter().skip(skip).take(most) {
                        rows.push(Row::Words(line));
                    }
                } else {
                    // The answer as a page shows Markdown, at the card's width.
                    let laid = self
                        .markdown
                        .lay_out(side.answer.trim(), width, 100, measure);
                    let most = laid.len().min(ANSWER_ROWS.max(1));
                    let skip = side.top.min(laid.len().saturating_sub(most));
                    for row in laid.into_iter().skip(skip).take(most) {
                        rows.push(Row::Page(row));
                    }
                    // A table's or code's box ending the answer keeps a row of air over the
                    // buttons, as its words would: its foot stood 12 px over them. On cells
                    // there's no box, and the card's own gap is the air.
                    if let Some(Row::Page(last)) = rows.last()
                        && last.boxed()
                        && !measure.in_cells()
                    {
                        rows.push(Row::Doing(String::new()));
                    }
                }
                // What the question was sent, and what the answer cites among it. A page the
                // answer names that wasn't sent is said to be just that, not shown as
                // evidence; a supplied page is context even when nothing is cited.
                if matches!(phase, Phase::Answered)
                    && let Some((_, page, _)) = side.pdf
                    && local
                {
                    // Nothing was sent to anyone: the page here is a place, not evidence.
                    rows.push(Row::Here(vec![page]));
                } else if matches!(phase, Phase::Answered)
                    && let Some((_, page, _)) = side.pdf
                {
                    let sent = vec![page];
                    let named = cited_pages(side.answer);
                    let cited: Vec<usize> = named
                        .iter()
                        .copied()
                        .filter(|named| sent.contains(named))
                        .collect();
                    let unsupported: Vec<usize> = named
                        .iter()
                        .copied()
                        .filter(|named| !sent.contains(named))
                        .collect();
                    rows.push(Row::Evidence { sent, cited });
                    if !unsupported.is_empty() {
                        rows.push(Row::Unsupported(unsupported));
                    }
                }
                if let Some(field) = side.field {
                    rows.extend(self.field_rows(field, "Ask a follow-up…", width));
                }
            }
        }
        rows
    }

    /// The card, over the page and under any menu.
    pub fn draw(&self, grid: &mut Grid, card: &Card, side: &Model<'_>) {
        let theme = self.theme;
        let area = card.area;
        // Words last, whatever's over its buttons: its panel and words stand the same as the
        // field gives way to the answer, where a field's card stood 7 px higher.
        let last = measures::DialogLast::Words;
        // Into its first column as a corner card's is (`card_lead`), so its words, two columns
        // into its cells, are 24 px in from its line, as its field and its buttons are.
        let lead = self.card_lead(area);
        self.draw_card_led(grid, area, (lead, last, 0.0));
        // What stands inside it, its field and a chip, `card_room` from its line, where there
        // are pictures: a column into its cells, its field stood 20 px from it (q1-ask-field).
        let inset = measures::columns(Self::card_room(), self.measure);
        let inside = inset.map(|inset| {
            let left = f32::from(area.x) + lead + inset;
            (left, f32::from(area.right()) - inset - left)
        });
        let words_from = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style { bold: true, ..base };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let x = area.x + INSET;
        let right = area.right().saturating_sub(INSET);
        let mut caret = None;
        // What the answer's words stand on, as a page's: a table's box and lines, code's ground.
        let paged: Vec<(&dyn markdown::PageRow, f32)> = (card.rows.iter().enumerate())
            .filter_map(|(n, row)| match row {
                Row::Page(laid) => Some((&**laid, f32::from(area.y + 1 + n as u16))),
                _ => None,
            })
            .collect();
        let look = (self.measure, theme);
        let place = (f32::from(x), f32::from(right), theme.popup);
        self.markdown.draw_blocks(grid, &paged, place, look);
        let words = side.answer.trim();
        let links = answer_links(words);
        let linked =
            |at: Option<usize>| at.is_some_and(|at| links.iter().any(|(s, e)| *s <= at && at < *e));
        if self.measure.in_cells() {
            let at = area.right().saturating_sub(2);
            if card.more_above {
                grid.put_str(at, area.y, "^", strong, area.right());
            }
            if card.more_below {
                grid.put_str(at, area.bottom() - 1, "v", strong, area.right());
            }
        }
        for (n, row) in card.rows.iter().enumerate() {
            let y = area.y + 1 + n as u16;
            match row {
                Row::Page(laid) => {
                    let place = markdown::Look {
                        x: f32::from(x),
                        y,
                        right: f32::from(right),
                        ground: theme.popup,
                        words: theme.text.fg,
                        selected: None,
                        linked: &linked,
                    };
                    self.markdown.draw_row(grid, &**laid, &place, look);
                }
                Row::Head(text, who) => {
                    let running = matches!(side.phase, Phase::Waiting);
                    let who_wide = if who.is_empty() {
                        0
                    } else {
                        let font = Font::default();
                        let wide = self.measure.width(who, font).ceil() as u16;
                        wide + if running { 3 } else { 1 }
                    };
                    let end = right.saturating_sub(who_wide);
                    grid.label(x, y, text, strong, end);
                    if !who.is_empty() {
                        // Where its field and its buttons end, where there are pictures: two
                        // columns in, it ended 37 px inside the card's line where they end 25
                        // in (the release review of 0.12.0, q4-ask-follow-up).
                        let ends = inside.map_or(f32::from(right), |(left, wide)| left + wide);
                        grid.label_right_at(ends, right, y, who, dim, 100);
                        if running {
                            let font = Font::default();
                            let at = ends - self.measure.width(who, font) - 2.0;
                            grid.spinner(at, y, measures::WAIT_SPIN, theme.accent, base);
                        }
                    }
                }
                Row::Field(text, hint, at, selected, _) => {
                    // The field's lines stand under one box, drawn with its first.
                    let first = n == 0 || !matches!(card.rows[n - 1], Row::Field(..));
                    let lines = card.rows[n..]
                        .iter()
                        .take_while(|r| matches!(r, Row::Field(..)))
                        .count() as u16;
                    let last_line =
                        n + 1 == card.rows.len() || !matches!(card.rows[n + 1], Row::Field(..));
                    let wide_box = area.w.saturating_sub(INSET * 2 - 2);
                    let boxed = Rect::new(x - 1, y, wide_box, 1);
                    let well = Style {
                        fg: theme.text.fg,
                        bg: theme.popup_input(),
                        ..base
                    };
                    grid.fill(boxed, well);
                    // What's typed `COMMAND_PADDING` into it, as in a card's box for a command.
                    let start = match inside {
                        Some((left, wide)) => {
                            if first {
                                let air = cellix_render::FIELD_AIR;
                                let all = Rect::new(x - 1, y, wide_box, lines);
                                let ground = Bounds::inset(all, 0.0, 0.0);
                                grid.panel(ground, 0, Some(theme.popup), None);
                                // A wrapped line uses the full row. Match that
                                // height so the last descender clears the edge.
                                let edge = if lines > 1 { 0.0 } else { air };
                                let tall = f32::from(lines) - edge * 2.0;
                                let bounds = Bounds::cells(left, f32::from(y) + edge, wide, tall);
                                let (fill, line) = (theme.popup_input(), theme.focus);
                                grid.panel(bounds, 22, Some(fill), Some(line));
                            }
                            let pad = measures::columns(COMMAND_PADDING, self.measure);
                            left + pad.unwrap_or(0.0)
                        }
                        None => {
                            if first {
                                let all = Rect::new(x - 1, y, wide_box, lines);
                                grid.field(all, theme.popup, theme.popup_input(), theme.focus);
                            }
                            f32::from(x)
                        }
                    };
                    let style = if *hint {
                        Style {
                            fg: theme.popup_dim,
                            ..well
                        }
                    } else {
                        well
                    };
                    let cell = start.floor() as u16;
                    // What's selected, as the file shows its selection.
                    let mark = |grid: &mut Grid, drawn| {
                        if let Some(range) = *selected {
                            let pair = (self.measure, theme);
                            let place = (start, cell, y);
                            let ground = theme.popup_input();
                            crate::palette::box_selection(
                                grid,
                                place,
                                text,
                                range,
                                (100, right, crate::palette::BOX_SELECTION_INSET),
                                ground,
                                pair,
                                drawn,
                            );
                        }
                    };
                    mark(grid, false);
                    grid.label_at(start, cell, y, text, style, right, 100);
                    mark(grid, true);
                    // Vim's mode at the field's right, on its last line, as the status bar
                    // says the file's.
                    if let Some(word) = side
                        .field
                        .and_then(TextBox::mode_word)
                        .filter(|_| last_line)
                    {
                        let quiet = Style {
                            fg: theme.popup_dim,
                            ..well
                        };
                        let ends = inside.map_or(f32::from(right), |(left, wide)| left + wide);
                        grid.label_right_at(ends - 1.0, right, y, word, quiet, 80);
                    }
                    if let Some(at) = at {
                        let before = if *hint {
                            ""
                        } else {
                            &text[..(*at).min(text.len())]
                        };
                        let wide = self.measure.width(before, Font::default());
                        // Just before the hint, which starts where what's typed will, and just
                        // after the letter it follows, as the palette's field has it.
                        let past = if before.is_empty() { -0.15 } else { 0.05 };
                        caret = Some((start + wide + past, y));
                    }
                }
                Row::Choice(on) => {
                    // A chip, as a kind's is: outlined and quiet, in the accent's colours
                    // once chosen.
                    let font = Font::default();
                    let wide = self.measure.width(WITH_AGENT, font);
                    // On the field's edge, where there are pictures.
                    let start = inside.map_or(f32::from(x) - 0.2, |(left, _)| left);
                    let bounds = Bounds::cells(start, f32::from(y) + 0.12, wide + 1.4, 0.76);
                    if *on {
                        grid.panel(bounds, 34, Some(theme.tint), Some(theme.accent));
                    } else {
                        grid.panel(bounds, 34, None, Some(theme.popup_border));
                    }
                    let style = if *on { base } else { dim };
                    let at = start + 0.7;
                    grid.label_at(at, at.floor() as u16, y, WITH_AGENT, style, right, 100);
                }
                Row::Words(text) => {
                    let style = if matches!(side.phase, Phase::Failed(_) | Phase::Missing(_)) {
                        dim
                    } else {
                        base
                    };
                    grid.label(x, y, text, style, right);
                }
                Row::Doing(text) => {
                    grid.label(x, y, text, dim, right);
                }
                Row::Evidence { .. } | Row::Here(_) => {}
                Row::Unsupported(pages) => {
                    let cites = pages
                        .iter()
                        .map(|page| format!("p. {page}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let said = format!("Cites {cites} — not in the page sent");
                    let quiet = Style {
                        fg: theme.warning(),
                        ..base
                    };
                    grid.label(x, y, &said, quiet, right);
                }
            }
        }
        // What was sent, quietly, and what the answer cites of it, in the accent: each a
        // press away from its page.
        for (page, rect, why) in &card.evidence {
            let style = Style {
                fg: if *why == Why::Sent {
                    theme.popup_dim
                } else {
                    theme.accent
                },
                underline: true,
                ..base
            };
            let label = evidence_label(*page, *why);
            grid.label(rect.x, rect.y, &label, style, rect.right());
            if let Some(Paint::Text { underline, .. }) = grid.paint.last_mut() {
                *underline = true;
            }
        }
        let lift = self.card_lift(last, 0.0);
        grid.lift_since(words_from, lift);
        if let Some((cx, cy)) = caret {
            grid.set_caret(cx, cy, 0.62);
            // The caret takes the colour of the cell it's in, which before a hint is the hint's:
            // it's the words' colour, as in every box (the ui-expert's review of q1-ask-field).
            if !self.measure.in_cells() {
                let cell = Rect::new(cx.max(0.0) as u16, cy, 1, 1);
                grid.set_style(cell, |style| Style {
                    fg: theme.text.fg,
                    ..style
                });
            }
            // Raised with the words it's among.
            if let Some(caret) = &mut grid.caret {
                caret.y -= cellix_render::units(lift);
            }
        }
        for (n, row) in card.buttons.iter().enumerate() {
            let y = card.button_row() + n as u16;
            let labels: Vec<&str> = row.iter().map(|(label, ..)| *label).collect();
            let placed: Vec<(String, u16)> = row
                .iter()
                .map(|(_, cells, x)| (cells.clone(), *x))
                .collect();
            let filled = card
                .filled
                .and_then(|label| labels.iter().position(|l| *l == label));
            self.draw_card_buttons(grid, (y, 0.0), &placed, (&labels, filled));
        }
    }
}
