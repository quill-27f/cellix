//! Bridge between the terminal's existing layer and a state server. The
//! window keeps the chart, folds, pointer, question and notification list.
//! An opening and each pending answer belong to one connection.
use super::*;
use crate::rows_shown::{Recording, RowsShown};
use cellix_wire::machine::{Came, Notice, Press};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Picture {
    opening: u64,
    revision: u64,
    size: (u16, u16),
    by_cpu: bool,
    top: u16,
    layout: u64,
}

struct Down {
    picture: Picture,
    hit: LayerHit,
    at: (u16, u16),
}

#[derive(Default)]
pub(super) struct LayerState {
    connection: Option<(usize, u64, u64)>,
    revision: u64,
    layout: u64,
    shown: RefCell<RowsShown<Picture>>,
    down: Option<Down>,
    request: Option<(Picture, Press)>,
    /// The tab a Go to Tab waits to open, as its row named it when it was pressed.
    going: Option<(PathBuf, PathBuf)>,
    /// The button being used was let go of after a newer reading than the one it was pressed
    /// on, and still stands there: that reading can be used before it's been presented.
    held: bool,
    question: Option<u64>,
    pending: Option<(PathBuf, u64, u64, Instant, Stopped)>,
}

impl LayerState {
    pub(super) fn cancel_down(&mut self) {
        self.down = None;
    }
    pub(super) fn attached(&self) -> bool {
        self.connection.is_some()
    }
}

pub(super) enum Anchor {
    Tail,
    Row(Vec<crate::above::machine_page::Key>, u16),
}

impl Workspaces {
    // Only a scrolled state page follows a logical row. A pointer on the
    // list or a selection already holds the rows in their original order.
    pub(super) fn machine_anchor(&self, laid: &crate::above::Laid) -> Option<Anchor> {
        let layer = self.layer.as_ref()?;
        let top = layer.top();
        if !self.machine_state.attached() || top == 0 {
            return None;
        }
        if top
            >= laid
                .rows
                .saturating_sub(self.layer_area().h.saturating_sub(3))
        {
            return Some(Anchor::Tail);
        }
        let i = laid
            .machine_tops
            .partition_point(|&r| r <= top)
            .checked_sub(1)?;
        let rows = layer.machine_page.lines();
        // Prefer the next row at equal distance. A whole folded branch
        // can disappear, leaving its parent much nearer than its successor.
        let keys = (0..rows.len())
            .flat_map(|d| {
                [
                    rows.get(i + d),
                    i.checked_sub(d + 1).and_then(|j| rows.get(j)),
                ]
            })
            .flatten()
            .map(|r| r.key.clone())
            .collect();
        Some(Anchor::Row(keys, top - laid.machine_tops[i]))
    }

    pub(super) fn restore_machine_anchor(&mut self, anchor: Option<Anchor>) {
        let Some(anchor) = anchor else {
            self.clamp_machine();
            return;
        };
        let laid = self.lay_out_layer(None);
        let shown = self.layer_area().h.saturating_sub(2);
        let Some(layer) = &mut self.layer else { return };
        let to = match anchor {
            Anchor::Tail => laid.rows,
            Anchor::Row(keys, offset) => {
                let tops: std::collections::HashMap<_, _> = layer
                    .machine_page
                    .lines()
                    .iter()
                    .zip(laid.machine_tops)
                    .map(|(row, top)| (row.key.clone(), top))
                    .collect();
                keys.iter()
                    .enumerate()
                    .find_map(|(i, k)| {
                        tops.get(k)
                            .map(|row| row.saturating_add(if i == 0 { offset } else { 0 }))
                    })
                    .unwrap_or(0)
            }
        };
        layer.scroll(to as isize - layer.top() as isize, (laid.rows, shown));
    }

    fn picture(&self) -> Option<Picture> {
        let layer = self.layer.as_ref().filter(|l| l.tab == Tab::Machine)?;
        let state = &self.machine_state;
        let (index, link, opening) = state.connection?;
        if index != self.active || link != self.space().link() || opening != self.openings {
            return None;
        }
        Some(Picture {
            opening,
            revision: state.revision,
            size: self.app_size(),
            top: layer.top(),
            by_cpu: layer.machine_page.by_cpu,
            layout: state.layout,
        })
    }

    pub(super) fn record_machine(&self, record: &Recording) {
        if let Some(picture) = self.picture() {
            self.machine_state
                .shown
                .borrow_mut()
                .note(record, vec![(0, picture)]);
        }
    }

    fn presented_machine(&self) -> Option<Picture> {
        let current = self.picture()?;
        let mut shown = self.machine_state.shown.borrow_mut();
        let (last, _) = shown.at(&self.layer_draws.borrow(), 0)?;
        (*last == current).then_some(current)
    }

    pub(super) fn machine_down(&mut self, mouse: &MouseEvent, hit: &LayerHit) -> bool {
        if !self.machine_state.attached()
            || !matches!(
                hit,
                LayerHit::Machine(_)
                    | LayerHit::MachineBy(_)
                    | LayerHit::AskStop(_)
                    | LayerHit::GoTo(..)
                    | LayerHit::StopJob
                    | LayerHit::KeepRunning
                    | LayerHit::EveryName
            )
        {
            return false;
        }
        if *hit == LayerHit::StopJob && !self.stop_stood() {
            return true;
        }
        self.machine_state.down = self.presented_machine().map(|picture| Down {
            picture,
            hit: hit.clone(),
            at: (mouse.x, mouse.y),
        });
        true
    }

    pub(super) fn machine_release(&mut self, mouse: &MouseEvent) -> bool {
        if mouse.kind != MouseKind::Up {
            if mouse.kind != MouseKind::Move {
                self.machine_state.down = None;
            }
            return false;
        }
        let Some(down) = self.machine_state.down.take() else {
            return false;
        };
        // A reading that came while the button was held leaves these two alone: each names what
        // it's for, and the server compares that alone.
        let named = matches!(down.hit, LayerHit::GoTo(..) | LayerHit::AskStop(_));
        let as_it_stood = self.picture().is_some_and(|now| {
            let revision = down.picture.revision;
            Picture { revision, ..now } == down.picture
        });
        if (self.presented_machine() == Some(down.picture) || named && as_it_stood)
            && down.at == (mouse.x, mouse.y)
            && self
                .lay_out_layer(None)
                .spots
                .iter()
                .rev()
                .find(|(rect, _)| rect.contains(mouse.x, mouse.y))
                .is_some_and(|(_, hit)| *hit == down.hit)
        {
            self.machine_state.held = named;
            self.use_layer_hit(down.hit);
            self.machine_state.held = false;
        }
        true
    }

    /// Keep what a press was for through the round trip. A new opening makes it useless; a new
    /// reading doesn't, where the server finds the same row in it.
    pub(super) fn request_machine_hit(&mut self, hit: &LayerHit) -> bool {
        if !self.machine_state.attached() {
            return false;
        }
        let revision = self.machine_state.revision;
        let press = match hit {
            LayerHit::Machine(_) | LayerHit::MachineBy(_) => {
                self.machine_state.layout += 1;
                return false;
            }
            LayerHit::AskStop(id) => Press::Ask { revision, id: *id },
            LayerHit::GoTo(folder, socket) => {
                let Some(busy) = self.layer.as_ref().and_then(|l| l.machine_page.busy()) else {
                    return true;
                };
                let Some(index) = busy
                    .workspaces
                    .iter()
                    .flat_map(|w| w.sessions.iter().map(move |h| (&w.folder, &h.socket)))
                    .position(|pair| pair == (folder, socket))
                else {
                    return true;
                };
                self.machine_state.going = Some((folder.clone(), socket.clone()));
                Press::Go {
                    revision,
                    session: index as u32,
                }
            }
            _ => return false,
        };
        let picture = match self.machine_state.held {
            true => self.picture(),
            false => self.presented_machine(),
        };
        if let Some(picture) = picture {
            self.machine_state.request = Some((picture, press.clone()));
            self.space_mut().machine_press(press);
        }
        true
    }

    pub(super) fn answer_machine_stop(&mut self, mut of: Stopped) {
        let Some(question) = self.machine_state.question.take() else {
            return;
        };
        if self.picture().is_none() || self.space_mut().machine_client().is_none() {
            return;
        }
        self.stops_begun += 1;
        of.nth = self.stops_begun;
        if self.machine_state.pending.is_some() {
            self.space_mut().machine_press(Press::Answer {
                question,
                stop: false,
            });
            self.tell_came(vec![(of, crate::machine::Nothing::Busy.into())]);
            return;
        }
        self.machine_state.pending = Some((
            self.space().root().to_owned(),
            self.space().link(),
            question,
            Instant::now(),
            of,
        ));
        self.space_mut().machine_press(Press::Answer {
            question,
            stop: true,
        });
    }

    fn machine_report(&mut self) -> bool {
        let Some((root, link, question, since, of)) = self.machine_state.pending.take() else {
            return false;
        };
        let client = self
            .find(&root)
            .map(|i| &mut self.list[i].space)
            .filter(|s| s.link() == link)
            .and_then(Space::machine_client);
        let came = match client {
            None => Came::Unsure,
            Some(client) => match client.machine.stopped.take() {
                Some(Notice::Stopped {
                    question: asked,
                    came,
                }) if asked == question => came,
                // A missing report is an uncertain outcome. Never retry a stop.
                _ if since.elapsed() >= std::time::Duration::from_secs(30) => Came::Unsure,
                _ => {
                    self.machine_state.pending = Some((root, link, question, since, of));
                    return false;
                }
            },
        };
        self.tell_came(vec![(of, came)]);
        true
    }

    pub(super) fn poll_machine_state(&mut self, open: Option<u64>) -> (bool, bool) {
        if open.is_none() && !self.machine_state.attached() && self.machine_state.pending.is_none()
        {
            return (false, false);
        }
        let mut changed = self.machine_report();
        let mut server = false;
        let mut incoming = None;
        let mut response = None;
        let mut connection = None;
        for (i, w) in self.list.iter_mut().enumerate() {
            let link = w.space.link();
            let Some(client) = w.space.machine_client() else {
                continue;
            };
            let feed = &mut client.machine;
            let watching = if i == self.active {
                server = true;
                connection = open.map(|n| (i, link, n));
                open.unwrap_or_default()
            } else {
                0
            };
            if feed.generation != watching {
                w.space.watch_machine(watching);
            } else if watching != 0 {
                incoming = feed.sample.take();
                response = feed.notice.take();
                if feed.revision == 0 && self.machine_state.revision != 0 {
                    self.machine_state.connection = None;
                }
            }
        }
        if self.machine_state.connection != connection {
            self.machine_state.connection = connection;
            self.machine_state.revision = 0;
            self.machine_state.down = None;
            self.machine_state.request = None;
            self.machine_state.going = None;
            self.machine_state.question = None;
            self.machine_state.layout += 1;
            self.stop_shown.unseen();
            if let Some(layer) = self.layer.as_mut().filter(|l| l.tab == Tab::Machine) {
                let by_cpu = layer.machine_page.by_cpu;
                layer.machine_page = Default::default();
                layer.machine_page.by_cpu = by_cpu;
                layer.tops[Tab::Machine.index()] = 0;
                changed = true;
            }
        }
        if let Some(sample) = incoming {
            self.machine_state.revision = sample.revision;
            match sample.reading {
                Ok(busy) => {
                    #[cfg(debug_assertions)]
                    self.stand_in_reading();
                    self.machine_read(busy);
                }
                Err(why) => {
                    if let Some(layer) = &mut self.layer {
                        layer.machine_page.fail(&why);
                    }
                    self.stop_shown.unseen();
                    self.clamp_machine();
                }
            }
            changed = true;
        }
        if let Some(response) = response
            && let Some((picture, press)) = self.machine_state.request.take()
            && (self.picture()).is_some_and(|now| now.opening == picture.opening)
        {
            match (press, response) {
                (
                    Press::Ask { id: wanted, .. },
                    Notice::Asked {
                        revision,
                        id,
                        question,
                        ..
                    },
                ) if revision == picture.revision && id == wanted => {
                    self.asks += 1;
                    self.stop_shown.unseen();
                    self.machine_state.question = Some(question);
                    if let Some(layer) = &mut self.layer {
                        layer.machine_page.ask_stop(id, self.asks);
                    }
                    changed = true;
                }
                (
                    Press::Go {
                        session: wanted, ..
                    },
                    Notice::Go {
                        revision, session, ..
                    },
                ) if revision == picture.revision && session == wanted => {
                    if let Some((folder, socket)) = self.machine_state.going.take() {
                        self.go_to_machine_tab(folder, socket);
                        changed = true;
                    }
                }
                _ => {}
            }
        }
        if !self.asked_on_machine()
            && let Some(question) = self.machine_state.question.take()
        {
            self.space_mut().machine_press(Press::Answer {
                question,
                stop: false,
            });
        }
        (server, changed)
    }
}
