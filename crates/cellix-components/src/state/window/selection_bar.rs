//! A press belongs to the file, pane and range the person saw. A draw might
//! already have a different selection by the time the press arrives.
use cellix_input::Command;
use cellix_render::Grid;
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

#[derive(Default, Debug)]
pub(super) struct Part {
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
    }

    pub fn points(&self, x: u16, y: f32) -> bool {
        self.drawn
            .as_ref()
            .is_some_and(|o| o.bar.hit(x, y).is_some())
    }
}

impl Window {
    fn selection_target(&self, replica: &Replica) -> Option<Target> {
        let file = self.file()?;
        let pane = &self.panes[self.focus];
        let selection = pane.selection()?;
        if self.ask.is_some()
            || self.selection_bar.dragging
            || !pane.additional.is_empty()
            || self.comments.writing.is_some()
            || self.side.focused
            || self.side.maximized
            || self.project.focused()
            || self.source.view.focused
            || self.finding.is_some()
            || self.suggesting.is_some()
            || self.page.confirm.is_some()
            || self.opening.is_some()
            || self.preview_tab(file)
            || !replica
                .shell
                .tabs
                .iter()
                .any(|tab| tab.id == file && !tab.path.is_empty())
            || self.pending() > 0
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
        let found = self.selection_target(replica);
        let Some(target) = found.or_else(|| self.pick_target(replica)) else {
            return;
        };
        let comment = self.selection_bar.comment_label.get_or_insert_with(|| {
            let keys = crate::keys::shortcuts(&self.palette.keybindings);
            selection::label(&keys, "Comment", Command::AddComment)
        });
        let labels = Labels {
            comment: comment.clone(),
            ask: (replica.minor >= cellix_wire::ask::SINCE && target.place.is_none()).then(|| {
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
