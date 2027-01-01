//! A press belongs to the file, pane and range the person saw. A draw might
//! already have a different selection by the time the press arrives.
use cellix_input::Command;
use cellix_render::{Grid, Rect};
use cellix_wire::state::ObjectId;

use super::{Out, Place, Window};
use crate::look::Look;
use crate::selection::{self, Bar, Chips, Ink, Labels, Layout, Rows};
use crate::state::replica::Replica;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    pane: usize,
    file: ObjectId,
    revision: u64,
    bytes: (u64, u64),
    /// On a PDF: the page and the place on it.
    place: Option<(usize, [u32; 4])>,
}

#[derive(Clone, Debug)]
pub(super) struct Offer {
    target: Target,
    bar: Bar,
}

/// The pair by output selected in the side pane's program.
#[derive(Clone, Debug)]
pub(super) struct OutputOffer {
    program: ObjectId,
    output: cellix_wire::ask::Output,
    /// Its rows and first column on the screen, for Ask's card to stand by.
    rows: (u16, u16),
    column: u16,
    bar: Bar,
}

#[derive(Default, Debug)]
pub(super) struct Part {
    pub changes: super::changes::Part,
    output: Option<OutputOffer>,
    visible_output: Option<OutputOffer>,
    pub drawn: Option<Offer>,
    visible: Option<Offer>,
    pub dragging: bool,
    pub comment_label: Option<String>,
    pub ask_label: Option<String>,
    pub lit: Option<(u32, ObjectId, (Place, Place))>,
}

impl Part {
    pub fn present(&mut self) {
        self.visible.clone_from(&self.drawn);
        self.visible_output.clone_from(&self.output);
        self.changes.present();
    }

    /// Before the window is drawn again.
    pub fn begin(&mut self) {
        self.drawn = None;
        self.output = None;
        self.changes.begin();
    }

    pub fn points(&self, x: u16, y: f32) -> bool {
        let bars = [
            self.drawn.as_ref().map(|o| &o.bar),
            self.output.as_ref().map(|o| &o.bar),
        ];
        bars.into_iter().flatten().any(|b| b.hit(x, y).is_some())
            || self.changes.points(x, y.max(0.0) as u16)
    }
}

/// A zoomed program's rows as the screen's `height` rows are covered by them, a letter where any
/// of its letters is drawn.
fn on_screen(rows: &[String], zoom: u16, height: u16) -> Vec<String> {
    let scale = f32::from(zoom) / 100.0;
    let mut screen = vec![Vec::new(); usize::from(height)];
    let cover = |n: usize| {
        let (from, to) = (n as f32 * scale, (n + 1) as f32 * scale);
        from.floor() as usize..to.ceil() as usize
    };
    for (y, row) in rows.iter().enumerate() {
        for (x, _) in row.chars().enumerate().filter(|(_, c)| !c.is_whitespace()) {
            let columns = cover(x);
            for line in cover(y) {
                let Some(line) = screen.get_mut(line) else {
                    continue;
                };
                if line.len() < columns.end {
                    line.resize(columns.end, ' ');
                }
                line[columns.clone()].fill('x');
            }
        }
    }
    screen.into_iter().map(String::from_iter).collect()
}

impl Window {
    /// What's selected in the program in front of the side pane, and where its pair stands. It
    /// goes with the pane's focus, so it isn't over the pane while the file is worked on.
    fn output_target(&self, replica: &Replica, look: Look<'_>) -> Option<OutputOffer> {
        if self.ask.is_some()
            || self.comments.writing.is_some()
            || !self.side.focused
            || self.finds_in_output()
            || replica.minor < cellix_wire::ask::SINCE
        {
            return None;
        }
        let area = self.layout().side?.body;
        let part = (self.programs.iter()).find(|p| Some(p.id) == self.side.active)?;
        let cells = self.program_cells(replica, part.id, area);
        let area = self.under_find(replica, part.id, area);
        // The pair stands by the pane's last column, which a program is kept out of.
        let side = self.layout().side?;
        let area = if self.side.group_rects(side).is_empty() {
            Rect {
                w: side.screen().w,
                ..area
            }
        } else {
            area
        };
        let (output, [from, to]) = part.selected_output(replica, cells)?;
        let zoom = self.program_zoom(replica, part.id);
        let rows = part.shown_rows(replica, cells);
        // On the screen's rows and columns, which the buttons stand on.
        let on = |(x, y): (u16, u16)| {
            let at = |n: u16| (u32::from(n) * u32::from(zoom) / 100) as u16;
            (
                at(x).min(area.w.saturating_sub(1)),
                at(y).min(area.h.saturating_sub(1)),
            )
        };
        let rows = if zoom == crate::zoom::NORMAL {
            rows
        } else {
            on_screen(&rows, zoom, area.h)
        };
        let (from, to) = (on(from), on(to));
        Some(OutputOffer {
            program: part.id,
            bar: Layout(look.measure).output_bar((area, &rows), (from, to), true),
            output,
            rows: (area.y + from.1, area.y + to.1),
            column: area.x + from.0,
        })
    }

    fn press_output_bar(&mut self, replica: &Replica, x: u16, y: f32) -> Option<Vec<Out>> {
        let shown = self.selection_bar.visible_output.as_ref()?;
        let command = shown.bar.hit(x, y)?;
        let shown = shown.clone();
        let part = (self.programs.iter_mut())
            .find(|p| Some(p.id) == self.side.active && p.id == shown.program)?;
        // The buttons go, so the press shows it was taken.
        part.clear_selection();
        let tab = replica
            .shell
            .programs
            .iter()
            .find(|t| t.id == shown.program);
        let tab = tab.map(|t| t.label.clone()).unwrap_or_default();
        Some(if command == Command::AskAgent {
            let on = (shown.rows, shown.column);
            self.ask_on_output(replica, (shown.program, tab), shown.output, on)
        } else {
            self.comment_on_output((shown.program, tab), shown.output)
        })
    }

    fn selection_target(&self, replica: &Replica) -> Option<Target> {
        let file = self.file()?;
        let pane = &self.panes[self.focus];
        let selection = pane.selection()?;
        if !self.bars_stand(replica, file)
            || self.side.focused
            || self.project.focused()
            || self.source.view.focused
            || replica
                .shell
                .tabs
                .iter()
                .all(|tab| tab.id != file || tab.path.is_empty())
            || replica.minor < cellix_wire::comments::ADD_SINCE
            || self
                .lit_comment()
                .is_some_and(|id| self.selection_bar.lit == Some((id, file, selection)))
        {
            return None;
        }
        let doc = replica.doc(file)?;
        let bytes = pane.range(doc)?;
        let (from, to) = bytes;
        if to - from > 1024 * 1024 || doc.text(from, to)?.trim().is_empty() {
            return None;
        }
        Some(Target {
            pane: self.focus,
            file,
            revision: doc.head.revision,
            bytes,
            place: None,
        })
    }

    /// Whether buttons may stand by something in the file: nothing is over it, and no typing or
    /// drag is under way.
    pub(super) fn bars_stand(&self, replica: &Replica, file: ObjectId) -> bool {
        self.ask.is_none()
            && !self.selection_bar.dragging
            && self.panes[self.focus].additional.is_empty()
            && self.comments.writing.is_none()
            && !self.side.maximized
            && self.finding.is_none()
            && self.suggesting.is_none()
            && self.page.confirm.is_none()
            && self.opening.is_none()
            && !self.preview_tab(file)
            && replica.shell.tabs.iter().any(|tab| tab.id == file)
            && self.pending() == 0
    }

    /// What's picked on a PDF's page, which has no lines or bytes.
    fn pick_target(&self, replica: &Replica) -> Option<Target> {
        let (file, revision, picked) = self.pdf_picked()?;
        if self.ask.is_some()
            || self.comments.writing.is_some()
            || self.side.maximized
            || replica.minor < cellix_wire::preview::SINCE
            || replica
                .shell
                .tabs
                .iter()
                .all(|tab| tab.id != file || tab.path.is_empty())
        {
            return None;
        }
        Some(Target {
            pane: self.focus,
            file,
            revision,
            bytes: (0, 0),
            place: Some((picked.page, picked.bounds.map(f32::to_bits))),
        })
    }

    pub(super) fn draw_selection_bar(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        look: Look<'_>,
    ) {
        if let Some(offer) = self.output_target(replica, look) {
            let hover = self.hover;
            offer.bar.draw(grid, Chips { look, hover });
            self.selection_bar.output = Some(offer);
        }
        let found = self.selection_target(replica);
        let Some(target) = found.or_else(|| self.pick_target(replica)) else {
            self.draw_change_chips(replica, grid, look);
            return;
        };
        let comment = self.selection_bar.comment_label.get_or_insert_with(|| {
            let keys = crate::keys::shortcuts(&self.palette.keybindings);
            selection::label(&keys, "Comment", Command::AddComment)
        });
        let labels = Labels {
            comment: comment.clone(),
            ask: (replica.minor >= cellix_wire::ask::SINCE).then(|| {
                self.selection_bar
                    .ask_label
                    .get_or_insert_with(|| {
                        let keys = crate::keys::shortcuts(&self.palette.keybindings);
                        selection::label(&keys, "Ask", Command::AskAgent)
                    })
                    .clone()
            }),
        };
        let bar = if target.place.is_some() {
            self.pdf_pick_bar(&Layout(look.measure), labels)
        } else if self.on_page(self.focus) {
            self.selection_on_page(target.revision, labels)
        } else {
            self.panes[self.focus].code_selection_bar(look, labels)
        };
        if let Some(bar) =
            bar.filter(|b| b.comment.right() <= self.panes[self.focus].area().right())
        {
            bar.draw(
                grid,
                Chips {
                    look,
                    hover: self.hover,
                },
            );
            self.selection_bar.drawn = Some(Offer { target, bar });
        }
    }

    pub(super) fn press_selection_bar(
        &mut self,
        replica: &Replica,
        x: u16,
        y: f32,
    ) -> Option<Vec<Out>> {
        if let Some(out) = self.press_output_bar(replica, x, y) {
            return Some(out);
        }
        if let Some(out) = self.press_change_chips(replica, x, y.max(0.0) as u16) {
            return Some(out);
        }
        let shown = self.selection_bar.visible.as_ref()?;
        let command = shown.bar.hit(x, y)?;
        let now = self.selection_target(replica);
        if Some(shown.target) != now.or_else(|| self.pick_target(replica)) {
            self.said = Some("The selection changed. Select the words again".into());
            return Some(Vec::new());
        }
        Some(if command == Command::AskAgent {
            self.open_ask(replica)
        } else {
            self.add_comment(replica)
        })
    }
}

/// Horizontal extents of the painted words and of their selection. The two
/// differ in height, even where they share the same columns.
#[derive(Debug, Default)]
pub(super) struct CodeRow {
    letters: Option<(u16, u16)>,
    pub(super) selected: Option<(u16, u16)>,
}

impl CodeRow {
    pub fn record(&mut self, from: u16, to: u16, glyph: &str, chosen: bool) {
        if from == to {
            return;
        }
        if !glyph.trim().is_empty() {
            self.letters.get_or_insert((from, to)).1 = to;
        }
        if chosen {
            self.selected.get_or_insert((from, to)).1 = to;
        }
    }
}

impl super::Pane {
    /// Use the actual rows, after wrapping, tabs, wide glyphs and horizontal scroll.
    /// The frame editor gives the same two extents for each line of source.
    fn code_selection_bar(&self, look: Look<'_>, labels: Labels) -> Option<Bar> {
        let area = self.area();
        let start = self.code_column();
        let (up, down) = selection::reach(look.measure, self.code_size(look.measure));
        let mut first = None;
        let mut last = None;
        for (line, y) in self.ink.iter().zip(area.y..area.bottom()) {
            if let Some((from, to)) = line.selected {
                first.get_or_insert((self.on_screen(from), y));
                last = Some((self.on_screen(to - 1), y));
            }
        }
        Layout(look.measure).place(
            labels,
            Rows {
                area,
                text: area,
                column: area.right().saturating_sub(1),
                start,
                first,
                last,
                inks: &|y| {
                    let Some(&CodeRow { letters, selected }) = y
                        .checked_sub(area.y)
                        .and_then(|i| self.ink.get(usize::from(i)))
                    else {
                        return Vec::new();
                    };
                    [(letters, (0.5 - up, 0.5 + down)), (selected, (0.0, 1.0))]
                        .into_iter()
                        .filter_map(|(across, down)| {
                            let (a, b) = across?;
                            Some(Ink {
                                across: (self.on_screen(a), self.on_screen(b)),
                                down,
                            })
                        })
                        .collect()
                },
                label: &|_| false,
            },
        )
    }
}
