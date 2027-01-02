//! The maps beside the code of a window's files: their bars, made again as the files change and
//! sent a row at a time, so that a letter typed sends the few that row has.
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use cellix_wire::map::{MOST_EDITED, MOST_ROWS, Map};
use cellix_wire::state::{Change, Edited, EditedLines, ObjectId};

use super::{IN_FLIGHT, Link, hash_of, token};
use crate::app::App;

/// The least time between two of one file's, while it's typed in.
const PAUSE: Duration = Duration::from_millis(200);
/// The longest one waits for the colours of what was just typed. Made without them it's grey and
/// every row differs: a letter sent the whole map, and sent it again once they came.
const COLOURS: Duration = Duration::from_secs(3);

type Stamp = (u64, Option<u64>, Option<(usize, usize)>);

#[derive(Debug, Default)]
struct Sent {
    rows: u16,
    stamp: Option<Stamp>,
    lines: u32,
    /// What each row was when it was last sent.
    bars: Vec<u64>,
    edited: Option<u64>,
    at: Option<Instant>,
    /// Since when it has waited for colours.
    waits: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct Maps {
    of: BTreeMap<ObjectId, Sent>,
    /// When one that changed too soon after it was last sent is due.
    due: Option<Instant>,
}

impl Maps {
    pub fn ask(&mut self, id: ObjectId, rows: u16) {
        if rows == 0 {
            self.of.remove(&id);
            return;
        }
        let new = Sent {
            rows: rows.min(MOST_ROWS),
            ..Default::default()
        };
        self.of.insert(id, new);
    }

    /// Whether one that was put off is due.
    pub fn poll(&mut self) -> bool {
        let due = self.due.is_some_and(|due| due <= Instant::now());
        if due {
            self.due = None;
        }
        due
    }

    /// What changed in each since it was last sent.
    fn take(&mut self, app: &App, now: Instant) -> Vec<Map> {
        self.of.retain(|id, _| app.state_mapped(*id).is_some());
        let mut out = Vec::new();
        for (&id, sent) in &mut self.of {
            let Some(editor) = app.state_mapped(id) else {
                continue;
            };
            let stamp = editor.map_stamp();
            if sent.stamp == Some(stamp) {
                continue;
            }
            if let Some(due) = sent.at.map(|at| at + PAUSE).filter(|due| *due > now) {
                self.due = Some(self.due.map_or(due, |other| other.min(due)));
                continue;
            }
            let (text, coloured, _) = stamp;
            if !sent.bars.is_empty() && coloured.is_some_and(|of| of != text) {
                let due = *sent.waits.get_or_insert(now) + COLOURS;
                if due > now {
                    self.due = Some(self.due.map_or(due, |other| other.min(due)));
                    continue;
                }
            }
            sent.waits = None;
            (sent.stamp, sent.at) = (Some(stamp), Some(now));
            let bars = editor.map_bars(sent.rows, token);
            let first = sent.bars.is_empty();
            let nothing = hash_of(&Vec::<cellix_wire::map::Bar>::new());
            sent.bars.resize(bars.len(), nothing);
            let mut changed = Vec::new();
            for (row, (bars, was)) in bars.into_iter().zip(&mut sent.bars).enumerate() {
                let is = hash_of(&bars);
                if std::mem::replace(was, is) != is {
                    changed.push((row as u16, bars));
                }
            }
            let edited = edited(editor.every_line_change());
            let is = hash_of(&edited);
            let edited = (sent.edited.replace(is) != Some(is)).then_some(edited);
            let lines = editor.buffer.rope().len_lines() as u32;
            let longer = std::mem::replace(&mut sent.lines, lines) != lines;
            if first || longer || edited.is_some() || !changed.is_empty() {
                out.push(Map {
                    id,
                    rows: sent.rows,
                    lines,
                    changed,
                    edited,
                });
            }
        }
        out
    }
}

/// Lines next to each other that differ in one way, as one.
fn edited(lines: Vec<(usize, cellix_review::LineChange)>) -> Vec<EditedLines> {
    let mut out: Vec<EditedLines> = Vec::new();
    for (line, change) in lines {
        let (line, how) = (line as u32, super::edited_as(change));
        let full = out.len() == MOST_EDITED;
        match out.last_mut() {
            Some(last)
                if last.how == how
                    && how != Edited::DeletedAbove
                    && last.first + last.lines == line =>
            {
                last.lines += 1;
            }
            _ if full => break,
            _ => out.push(EditedLines {
                first: line,
                lines: 1,
                how,
            }),
        }
    }
    out
}

impl Link {
    /// Sends what changed in the maps this window shows.
    pub fn take_maps(&mut self, app: &App) {
        if self.resync {
            // What was lost with a batch is told again, once the window has its new start.
            for sent in self.maps.of.values_mut() {
                let rows = sent.rows;
                *sent = Sent {
                    rows,
                    ..Default::default()
                };
            }
            self.maps.due = (!self.maps.of.is_empty()).then(Instant::now);
            return;
        }
        // Behind, it's sent the latest once it has caught up, rather than each on the way.
        if self.seq - self.acked >= IN_FLIGHT {
            return;
        }
        for map in self.maps.take(app, Instant::now()) {
            self.programs.pending.push(Change::Map(Box::new(map)));
        }
    }
}
