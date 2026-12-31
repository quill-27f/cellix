//! Selection belongs to the laid out rows of this pane. A reply, a resize
//! or a sort can put different words under the same mouse coordinates.
use super::*;
use cellix_input::Command;
use threads::Spot;

#[derive(Clone, Copy, Debug)]
pub(super) struct Selection {
    anchor: Spot,
    head: Spot,
    mark: u64,
    pub(super) dragging: bool,
}

impl Selection {
    pub(super) fn empty(self) -> bool {
        self.anchor == self.head
    }

    pub(super) fn range(
        self,
        pane: Rect,
        list: threads::Shown<'_>,
        measure: &dyn Measure,
    ) -> Option<(Spot, Spot)> {
        (self.mark == threads::words_mark(pane, list, measure))
            .then(|| (self.anchor.min(self.head), self.anchor.max(self.head)))
    }
}

impl Window {
    pub(super) fn point_on_card(
        &mut self,
        shown: &Shown,
        file: Option<&str>,
        area: SideArea,
        measure: &dyn Measure,
        (x, y): (f32, u16),
        extend: bool,
    ) -> bool {
        let pane = panel(area);
        let clicks = if extend {
            self.pressed = None;
            1
        } else {
            self.count_press((x as u16, y))
        };
        let x = if measure.in_cells() { x.floor() } else { x };
        let (words, open) =
            self.comments
                .with_list(shown, file, self.short_cards(), (area, measure), |list| {
                    let mark = threads::words_mark(pane, list, measure);
                    let held = self.comments.words.filter(|w| extend && w.mark == mark);
                    let selected = threads::spot_at(
                        pane,
                        list,
                        self.comments.top,
                        (x, y),
                        held.map(|w| w.anchor),
                        measure,
                    )
                    .map(|spot| {
                        let (anchor, head) = match clicks {
                            2 => threads::word_around(pane, list, spot, measure),
                            3 => threads::line_around(pane, list, spot, measure),
                            _ => (held.map_or(spot, |w| w.anchor), spot),
                        };
                        Selection {
                            anchor,
                            head,
                            mark,
                            dragging: true,
                        }
                    });
                    (selected, clicks == 1 && held.is_none())
                });
        self.comments.words = words;
        open
    }

    pub(super) fn drag_card(
        &mut self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        (x, y): (f32, u16),
    ) {
        let Some(mut selection) = self.comments.words.take() else {
            return;
        };
        let Some(shown) = &replica.comments else {
            return;
        };
        let pane = panel(area);
        let x = if measure.in_cells() { x.floor() } else { x };
        let top = self.comments.top;
        self.comments.words = self.comments.with_list(
            shown,
            path(self, replica).as_deref(),
            self.short_cards(),
            (area, measure),
            |list| {
                selection.range(pane, list, measure)?;
                if let Some(head) =
                    threads::spot_at(pane, list, top, (x, y), Some(selection.anchor), measure)
                {
                    selection.head = head;
                }
                Some(selection)
            },
        );
    }

    pub(in crate::state::window) fn card_copy(
        &mut self,
        replica: &Replica,
        command: Command,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        use cellix_input::Command::{Copy, Cut};
        let selection = self.comments.words.filter(|s| !s.empty())?;
        if !matches!(command, Copy | Cut)
            || !self.side.shows(Panel::Comments)
            || self.menu.is_some()
            || self.palette.is_open()
        {
            return None;
        }
        let area = self.layout().side?;
        let pane = panel(area);
        let text = replica.comments.as_ref().and_then(|shown| {
            self.comments.with_list(
                shown,
                path(self, replica).as_deref(),
                self.short_cards(),
                (area, measure),
                |list| {
                    let range = selection.range(pane, list, measure)?;
                    Some(threads::selected_words(pane, list, range, measure))
                },
            )
        });
        Some(match text.filter(|t| !t.is_empty()) {
            Some(words) => {
                self.said = Some("Copied".into());
                vec![Out::Clipboard(words)]
            }
            None => {
                self.comments.words = None;
                self.said = Some("The comments changed. Select the words again".into());
                Vec::new()
            }
        })
    }

    pub(super) fn card_context(
        &mut self,
        replica: &Replica,
        area: SideArea,
        measure: &dyn Measure,
        (x, y): (f32, f32),
    ) {
        let Some(shown) = &replica.comments else {
            return;
        };
        let pane = panel(area);
        let file = path(self, replica);
        if self.comments.presented.as_ref()
            != Some(&self.comments.picture(shown, file.clone(), pane))
        {
            return;
        }
        let top = self.comments.top;
        let items = self.comments.with_list(
            shown,
            file.as_deref(),
            self.short_cards(),
            (area, measure),
            |list| {
                let mut items = Vec::new();
                let copy = |text: String, said| LinkPick::CardCopy(shown.revision, text, said);
                if let Some((a, b)) = self
                    .comments
                    .words
                    .and_then(|s| s.range(pane, list, measure))
                    .filter(|(a, b)| a != b)
                {
                    let words = threads::selected_words(pane, list, (a, b), measure);
                    if !words.is_empty() {
                        items.push(Item::new("Copy", copy(words, "Copied")));
                    }
                }
                let Some(card) = threads::card_at(pane, list, top, y as u16, measure)
                    .and_then(|id| shown.card(id))
                else {
                    return items;
                };
                let t = &card.thread;
                items.push(Item::new(
                    "Copy Comment",
                    LinkPick::Comment(t.id, card.revision, Press::CopyWords(t.id, None)),
                ));
                let quote = if t.selection.is_empty() {
                    &t.quote
                } else {
                    &t.selection
                };
                if !quote.trim().is_empty() {
                    items.push(Item::new(
                        "Copy Quote",
                        copy(quote.clone(), "Copied the words it's about"),
                    ));
                }
                if replica.minor >= cellix_wire::comments::TODO_SINCE {
                    items.push(Item::new(
                        "Make a To-do",
                        LinkPick::Comment(t.id, card.revision, Press::MakeTodo(t.id)),
                    ));
                }
                let address = match threads::hit(pane, list, top, (x, y as u16, y), measure) {
                    Some(Press::Link(_, index)) => threads::links(t, list.4).into_iter().nth(index),
                    Some(Press::Picture(_, index)) => {
                        threads::pictures_of(t, list.4).into_iter().nth(index)
                    }
                    _ => None,
                };
                if let Some(address) = address {
                    if address.starts_with("https://") || address.starts_with("http://") {
                        items.push(Item::new(
                            "Open Link",
                            LinkPick::CardLink(shown.revision, t.id, address.clone()),
                        ));
                        items.push(Item::new("Copy Link", copy(address, "Copied the link")));
                    } else if threads::picture_spans(&address) == [(0, address.len())] {
                        items.push(Item::new(
                            "Open Picture",
                            LinkPick::CardLink(shown.revision, t.id, address.clone()),
                        ));
                        items.push(Item::new("Copy Path", copy(address, "Copied the path")));
                    }
                }
                items
            },
        );
        if !items.is_empty() {
            // Near the start of a line, cover its margin too. Leaving the
            // first letter of every row visible looks like part of the menu.
            let left = if (x as u16) < pane.x + 7 {
                pane.x + 2
            } else {
                x as u16
            };
            let below = if measure.in_cells() { 1 } else { 2 };
            self.card_menu((left, y as u16 + below), items, measure);
        }
    }
}
