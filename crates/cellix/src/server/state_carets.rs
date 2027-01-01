//! Multiple selections stay with one connection, including when a second
//! window has the same file open. The next operation must name the previous
//! one and the buffer must still be exactly the version it left.
use super::App;
use cellix_core::{Buffer, Motion, Rope, Selection, Selections, line_end};
use cellix_wire::{
    Key,
    state::{Act, CaretStep, Carets, CaretsFrom, Match, ObjectId},
};

const STALE: &str = "File changed. Select the matches again";
const LIMIT: usize = 10_000;
const TOO_MANY: &str = "Too many selections. Narrow the match";

#[derive(Debug)]
struct Held {
    id: ObjectId,
    revision: u64,
    serial: u64,
    tracked: bool,
    selections: Selections,
}

#[derive(Default, Debug)]
pub(super) struct Multiple {
    held: Option<Held>,
    pub tracking: bool,
    pub message: Option<String>,
    pub reply: Option<Carets>,
    pub copied: Option<(ObjectId, String)>,
}

fn position(rope: &Rope, byte: u64) -> Result<usize, String> {
    let n = usize::try_from(byte).map_err(|_| STALE)?;
    if n > rope.len_bytes() {
        return Err(STALE.into());
    }
    let at = rope.byte_to_char(n);
    if rope.char_to_byte(at) != n || line_end::splits(rope, at) {
        return Err(STALE.into());
    }
    Ok(at)
}

fn select_all(buffer: &Buffer, selections: &mut Selections) -> Result<(), String> {
    if selections.primary().is_empty() {
        buffer.select_next_match(selections);
    }
    let primary = selections.primary();
    if primary.is_empty() {
        return Ok(());
    }
    let rope = buffer.rope();
    let needle = rope.slice(primary.start()..primary.end()).to_string();
    let text = rope.to_string();
    let mut hits = Vec::new();
    for (byte, _) in text.match_indices(&needle) {
        if hits.len() == LIMIT {
            return Err(TOO_MANY.into());
        }
        let start = rope.byte_to_char(byte);
        let end = rope.byte_to_char(byte + needle.len());
        hits.push(Selection {
            anchor: start,
            head: end,
            goal: None,
        });
    }
    selections.replace_all(hits);
    Ok(())
}

/// replace_all takes the last item as primary before sorting. The
/// newest cursor may be above the others or in the middle of them.
fn keep_primary(selections: &mut Selections, mut items: Vec<Selection>) {
    let primary = selections
        .iter()
        .position(|s| *s == selections.primary())
        .unwrap();
    let last = items.len() - 1;
    items.swap(primary, last);
    selections.replace_all(items);
}

fn move_by(key: Key, ctrl: bool) -> Result<Motion, String> {
    Ok(match (key, ctrl) {
        (Key::Left, false) => Motion::Left,
        (Key::Right, false) => Motion::Right,
        (Key::Up, _) => Motion::Up,
        (Key::Down, _) => Motion::Down,
        (Key::Left, true) => Motion::WordLeft,
        (Key::Right, true) => Motion::WordRight,
        (Key::Home, false) => Motion::LineStart,
        (Key::End, false) => Motion::LineEnd,
        (Key::Home, true) => Motion::Top,
        (Key::End, true) => Motion::Bottom,
        _ => return Err("Unknown caret movement".into()),
    })
}

impl Multiple {
    pub fn apply(
        &mut self,
        app: &mut App,
        act: &Act,
        from: CaretsFrom,
        step: CaretStep,
    ) -> Result<(), String> {
        let id = act.target;
        let tracked = app.state_tracks(id);
        let suggestion = matches!(
            step,
            CaretStep::Track(_) | CaretStep::StepChange { .. } | CaretStep::SettleChange { .. }
        );
        if !self.tracking && (suggestion || tracked) {
            return Err("Update Cellix to work with tracked changes".into());
        }
        let buffer = app.state_buffer(id).ok_or(STALE)?;
        let rope = buffer.rope();
        let mut selections = match from {
            CaretsFrom::Selection { anchor, head } => {
                if act.revision != buffer.revision()
                    || !(suggestion
                        || matches!(
                            step,
                            CaretStep::Next | CaretStep::All | CaretStep::Above | CaretStep::Below
                        )
                        || (tracked
                            && matches!(
                                step,
                                CaretStep::Insert(_)
                                    | CaretStep::Delete { .. }
                                    | CaretStep::Clipboard { .. }
                            )))
                {
                    return Err(STALE.into());
                }
                Selections::single(Selection {
                    anchor: position(rope, anchor)?,
                    head: position(rope, head)?,
                    goal: None,
                })
            }
            CaretsFrom::After(serial) => {
                self.held
                    .take()
                    .filter(|h| {
                        h.id == id
                            && h.serial == serial
                            && h.revision == buffer.revision()
                            && h.tracked == tracked
                    })
                    .ok_or(STALE)?
                    .selections
            }
        };
        // The window may hold just a few of the selected lines. Copy
        // all of them here, before removing anything for a cut.
        let mut copied = None;
        let step = if let CaretStep::Clipboard { cut } = step {
            let mut pieces = Vec::new();
            let mut room = 8 * 1024 * 1024usize;
            for s in selections.iter().filter(|s| !s.is_empty()) {
                let piece = rope.slice(s.start()..s.end());
                room = room
                    .checked_sub(piece.len_bytes() + 1)
                    .ok_or("Selection too large to copy")?;
                pieces.push(piece.to_string());
            }
            if !pieces.is_empty() {
                copied = Some((id, pieces.join("\n")));
            }
            if cut && copied.is_some() {
                CaretStep::Insert(String::new())
            } else {
                step
            }
        } else {
            step
        };
        if let CaretStep::Insert(text) = &step
            && text.len().saturating_mul(selections.len()) > 8 * 1024 * 1024
        {
            return Err("Too much text for that many selections".into());
        }
        match step {
            CaretStep::Track(_) | CaretStep::StepChange { .. } | CaretStep::SettleChange { .. } => {
                self.message = app.state_track_step(id, &mut selections, &step)?;
            }
            CaretStep::Delete { .. } | CaretStep::Insert(_) if tracked => {
                app.state_track_step(id, &mut selections, &step)?;
            }
            CaretStep::Clipboard { .. } => {}
            CaretStep::Next => buffer.select_next_match(&mut selections),
            CaretStep::All => select_all(buffer, &mut selections)?,
            CaretStep::Above | CaretStep::Below => {
                let at = selections.primary().head;
                let line = rope.char_to_line(at);
                let col = at - rope.line_to_char(line);
                let next = if step == CaretStep::Above {
                    line.checked_sub(1)
                } else {
                    Some(line + 1).filter(|n| *n < rope.len_lines())
                };
                if let Some(next) = next {
                    let end = rope.line(next).to_string();
                    let width = end.trim_end_matches(['\r', '\n']).chars().count();
                    selections.add(Selection::cursor(rope.line_to_char(next) + col.min(width)));
                }
            }
            CaretStep::Move { key, ctrl, extend } => {
                selections.apply_motion(rope, move_by(key, ctrl)?, extend)
            }
            CaretStep::Newline if tracked => return Err(STALE.into()),
            CaretStep::Newline => {
                selections.stand_whole(rope);
                let breaks = app.state_line_breaks(id, &selections).ok_or(STALE)?;
                let mut edits = Vec::new();
                let mut placed = Vec::new();
                // What's put in and taken out before each caret moves it.
                let (mut added, mut removed) = (0, 0);
                for (s, (text, caret)) in selections.iter().zip(breaks) {
                    placed.push(Selection::cursor(s.start() + added - removed + caret));
                    added += text.chars().count();
                    removed += s.end() - s.start();
                    edits.push((s.start(), s.end(), text));
                }
                app.state_caret_edit(id, &edits)?;
                keep_primary(&mut selections, placed);
            }
            CaretStep::Delete { .. } | CaretStep::Insert(_) => {
                selections.stand_whole(rope);
                let text = match step {
                    CaretStep::Insert(text) => {
                        line_end::ending(&line_end::plain(&text), line_end::of(rope))
                    }
                    CaretStep::Delete { forward } => {
                        let ranges = selections
                            .iter()
                            .map(|s| {
                                let mut range = *s;
                                if range.is_empty() {
                                    range.head = if forward {
                                        line_end::after(rope, s.head)
                                    } else {
                                        line_end::before(rope, s.head)
                                    };
                                }
                                range
                            })
                            .collect();
                        keep_primary(&mut selections, ranges);
                        String::new()
                    }
                    _ => unreachable!(),
                };
                let inserted = text.chars().count();
                let mut edits = Vec::new();
                let mut placed = Vec::new();
                let mut removed = 0;
                for (i, s) in selections.iter().enumerate() {
                    if !s.is_empty() || inserted != 0 {
                        edits.push((s.start(), s.end(), text.clone()));
                    }
                    placed.push(Selection::cursor(s.start() - removed + (i + 1) * inserted));
                    removed += s.end() - s.start();
                }
                app.state_caret_edit(id, &edits)?;
                keep_primary(&mut selections, placed);
            }
        }
        self.finish(app, act, selections, copied)
    }

    pub fn after_rewrite(&mut self, app: &App, act: &Act, after: usize) -> Result<(), String> {
        self.finish(app, act, Selections::single(Selection::cursor(after)), None)
    }

    fn finish(
        &mut self,
        app: &App,
        act: &Act,
        selections: Selections,
        copied: Option<(ObjectId, String)>,
    ) -> Result<(), String> {
        let id = act.target;
        if selections.len() > LIMIT {
            return Err(TOO_MANY.into());
        }
        let buffer = app.state_buffer(id).ok_or(STALE)?;
        let revision = buffer.revision();
        let rope = buffer.rope();
        let place = |at| {
            let line = rope.char_to_line(at);
            (line as u32, (at - rope.line_to_char(line)) as u32)
        };
        let primary = selections
            .iter()
            .position(|s| *s == selections.primary())
            .unwrap_or(0) as u32;
        let spans = selections
            .iter()
            .map(|s| Match {
                from: place(s.anchor),
                to: place(s.head),
            })
            .collect();
        let serial = act.serial;
        if copied.is_some() {
            self.copied = copied;
        }
        self.reply = Some(Carets {
            id,
            revision,
            serial,
            primary,
            spans,
        });
        self.held = Some(Held {
            tracked: app.state_tracks(id),
            id,
            revision,
            serial,
            selections,
        });
        Ok(())
    }
}
