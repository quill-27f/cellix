//! The first state window (#115 step 3): a row of the workspace's open documents, the
//! active one's lines with their numbers, and a status row, drawn from a `Replica` into the
//! window's own grid. The window owns which tab is in front, the scroll, the caret and the
//! selection; what it does to the workspace goes out as `Act`s, and what it lacks as
//! `Watch`es.
//!
//! A typed edit shows at once: it waits in `pending`, drawn over the replica, until the
//! server's batch that carries it comes back (`Splice::by`). An edit from someone else that
//! arrives first moves the pending ones past it; one they overlap stops the prediction,
//! and what the server decided is drawn when it comes.

use std::collections::HashMap;

use cellix_render::{Bounds, Grid, Rect, RegionKind, Rgb, Style, region};
use cellix_wire::state::{Act, Action, Lines, ObjectId, Outcome, Reply};
use cellix_wire::{ClientMsg, Input, Key, Mods, MouseKind};

use super::replica::{Applied, Doc, Replica};

const TEXT: Style = style(Rgb(212, 212, 212), Rgb(30, 30, 30));
const GUTTER: Style = style(Rgb(110, 118, 129), Rgb(30, 30, 30));
const TAB: Style = style(Rgb(150, 150, 150), Rgb(45, 45, 45));
const TAB_ACTIVE: Style = style(Rgb(255, 255, 255), Rgb(30, 30, 30));
const STATUS: Style = style(Rgb(204, 204, 204), Rgb(24, 24, 24));
const SELECTED: Style = style(Rgb(212, 212, 212), Rgb(38, 79, 120));
const MISSING: Style = style(Rgb(90, 90, 90), Rgb(30, 30, 30));

const fn style(fg: Rgb, bg: Rgb) -> Style {
    Style {
        fg,
        bg,
        bold: false,
        italic: false,
        underline: false,
        painted: false,
    }
}

/// What a press at a place acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Tab(ObjectId),
    Close(ObjectId),
    /// A place in the text, by line and column in chars.
    Text {
        line: u32,
        column: usize,
    },
}

/// What the window hands its client.
#[derive(Clone, Debug, PartialEq)]
// A message is most of what goes out and is sent once, so it isn't boxed.
#[allow(clippy::large_enum_variant)]
pub enum Out {
    Send(ClientMsg),
    /// Text for the person's clipboard.
    Clipboard(String),
}

/// A place in a document, by line and column in chars.
type Place = (u32, usize);

#[derive(Clone, Copy, Debug, Default)]
struct DocView {
    top: u32,
    caret: Place,
    anchor: Option<Place>,
}

/// An edit sent and not yet in the replica, in the coordinates of the replica's text with
/// the edits before it applied.
#[derive(Clone, Debug)]
struct Pending {
    serial: u64,
    id: ObjectId,
    at: u64,
    remove: u64,
    insert: String,
}

impl Pending {
    fn delta(&self) -> i64 {
        self.insert.len() as i64 - self.remove as i64
    }
}

/// One window's view of the workspace.
#[derive(Debug, Default)]
pub struct Window {
    pub size: (u16, u16),
    epoch: u64,
    active: Option<ObjectId>,
    /// The tabs in this window's order, which it keeps when the shell changes.
    order: Vec<ObjectId>,
    views: HashMap<ObjectId, DocView>,
    /// What was last asked for of each document.
    watched: HashMap<ObjectId, Lines>,
    serial: u64,
    pending: Vec<Pending>,
    /// Where each press lands, from the last draw.
    hits: Vec<(Rect, Hit)>,
    hinted: bool,
    /// A word for the person on the status row, as a rejected action's reason.
    pub said: Option<String>,
}

impl Window {
    pub fn new(size: (u16, u16), epoch: u64) -> Self {
        Self {
            size,
            epoch,
            ..Self::default()
        }
    }

    pub fn active(&self) -> Option<ObjectId> {
        self.active
    }

    /// Unconfirmed edits.
    pub fn pending(&self) -> usize {
        self.pending.len()
    }

    /// Rows of text the window shows.
    fn text_rows(&self) -> u16 {
        self.size.1.saturating_sub(2)
    }

    /// The lines kept about the view: a screen either side of it.
    fn wanted(&self, doc: &Doc, top: u32) -> Lines {
        let rows = u32::from(self.text_rows().max(1));
        let start = top.saturating_sub(rows);
        Lines::new(start, (top + 2 * rows).min(doc.head.lines))
    }

    /// Takes in the shell and what a batch changed, and says what to ask for.
    pub fn applied(&mut self, replica: &mut Replica, applied: &Applied) -> Vec<Out> {
        for splice in &applied.splices {
            if splice.by != 0 {
                // One of ours, now in the replica.
                if let Some(at) = self.pending.iter().position(|p| p.serial == splice.by) {
                    self.pending.remove(at);
                }
                continue;
            }
            if !self.rebase(splice.id, splice.at, splice.remove, splice.insert) {
                self.pending.retain(|p| p.id != splice.id);
            }
        }
        self.pending.retain(|p| p.serial > replica.through);
        if applied.shell {
            self.take_shell(replica);
        }
        for id in &applied.dropped {
            self.watched.remove(id);
        }
        self.clamp(replica);
        self.watch(replica)
    }

    /// Moves the pending edits of `id` past someone else's splice. False where they overlap.
    fn rebase(&mut self, id: ObjectId, at: u64, remove: u64, insert: u64) -> bool {
        let (mut at, remove, insert) = (at as i64, remove as i64, insert as i64);
        for p in self.pending.iter_mut().filter(|p| p.id == id) {
            let (p_at, p_end) = (p.at as i64, (p.at + p.remove) as i64);
            if at + remove <= p_at {
                // Theirs is before: ours moves. Two put in at one place: theirs first.
                p.at = (p_at + insert - remove) as u64;
            } else if at >= p_end {
                // Theirs is after: it moves past ours for the next pending edit.
                at += p.delta();
            } else {
                return false;
            }
        }
        true
    }

    fn take_shell(&mut self, replica: &Replica) {
        let tabs: Vec<ObjectId> = replica.shell.tabs.iter().map(|t| t.id).collect();
        self.order.retain(|id| tabs.contains(id));
        for id in &tabs {
            if !self.order.contains(id) {
                self.order.push(*id);
            }
        }
        self.views.retain(|id, _| tabs.contains(id));
        if !self.hinted {
            self.hinted = true;
            self.active = replica.shell.active.or(tabs.first().copied());
        }
        if self.active.is_none_or(|id| !tabs.contains(&id)) {
            self.active = replica.shell.active.or(self.order.last().copied());
        }
    }

    /// Asks for what the view lacks of the active document, and lets go of the others.
    pub fn watch(&mut self, replica: &mut Replica) -> Vec<Out> {
        let mut out = Vec::new();
        let stale: Vec<ObjectId> = (self.watched.keys())
            .filter(|id| Some(**id) != self.active)
            .copied()
            .collect();
        for id in stale {
            self.watched.remove(&id);
            out.push(Out::Send(ClientMsg::Watch(replica.unwatch(id))));
        }
        let Some(id) = self.active else {
            return out;
        };
        let top = self.views.get(&id).map_or(0, |v| v.top);
        let wanted = match replica.doc(id) {
            Some(doc) if doc.known => self.wanted(doc, top),
            _ => Lines::new(0, u32::from(self.text_rows()) * 2),
        };
        // Asked again only once the view comes within half a screen of what was last asked
        // for, so a run of wheel notches makes one request for a screen of lines, not one
        // per notch, and none while that request is on its way.
        let rows = u32::from(self.text_rows().max(1));
        let lines = replica.doc(id).map_or(0, |d| d.head.lines);
        let comfortable = Lines::new(
            top.saturating_sub(rows / 2),
            (top + rows + rows / 2).min(lines),
        );
        let asked = self
            .watched
            .get(&id)
            .is_some_and(|w| w.start <= comfortable.start && comfortable.end <= w.end && lines > 0);
        if asked {
            return out;
        }
        self.watched.insert(id, wanted);
        out.push(Out::Send(ClientMsg::Watch(replica.watch(id, vec![wanted]))));
        out
    }

    /// An answer the delta didn't carry: a rejected edit or a conflict stops prediction.
    pub fn reply(&mut self, reply: &Reply) {
        match reply.outcome {
            Outcome::Done | Outcome::NoChange => {}
            _ => {
                if let Some(p) = self.pending.iter().find(|p| p.serial == reply.serial) {
                    let id = p.id;
                    self.pending.retain(|p| p.id != id);
                }
                self.said = reply.correction.clone();
            }
        }
    }

    /// The active document as the person sees it: the replica's, with the pending edits on it.
    fn shown(&self, replica: &Replica, id: ObjectId) -> Option<Doc> {
        let mut doc = replica.doc(id)?.clone();
        for p in self.pending.iter().filter(|p| p.id == id) {
            if doc.splice_text(p.at, p.remove, &p.insert).is_err() {
                break;
            }
        }
        Some(doc)
    }

    fn clamp(&mut self, replica: &Replica) {
        let Some(id) = self.active else {
            return;
        };
        let Some(doc) = self.shown(replica, id) else {
            return;
        };
        let rows = u32::from(self.text_rows().max(1));
        let view = self.views.entry(id).or_default();
        let last = doc.head.lines.saturating_sub(1);
        view.top = view
            .top
            .min(doc.head.lines.saturating_sub(rows.min(doc.head.lines)));
        view.caret.0 = view.caret.0.min(last);
        if let Some(text) = doc.line(view.caret.0) {
            view.caret.1 = view.caret.1.min(text.chars().count());
        }
    }

    /// Draws the window into `grid`, at the window's size, and keeps where presses land.
    pub fn draw(&mut self, replica: &Replica, grid: &mut Grid) {
        let (w, h) = self.size;
        *grid = Grid::new(w, h, TEXT);
        self.hits.clear();
        self.draw_tabs(replica, grid);
        let text_rows = self.text_rows();
        if let Some(id) = self.active
            && let Some(doc) = self.shown(replica, id)
        {
            let view = self.views.get(&id).copied().unwrap_or_default();
            let digits = doc.head.lines.max(1).to_string().len().max(3) as u16;
            let gutter = digits + 2;
            let selection = view.anchor.filter(|a| *a != view.caret).map(|a| {
                if a < view.caret {
                    (a, view.caret)
                } else {
                    (view.caret, a)
                }
            });
            let from = grid.paint.len();
            for row in 0..text_rows {
                let line = view.top + u32::from(row);
                let y = row + 1;
                if line >= doc.head.lines {
                    break;
                }
                let number = format!("{:>width$}  ", line + 1, width = digits as usize);
                grid.put_str(0, y, &number, GUTTER, gutter);
                match doc.line(line) {
                    Some(text) => {
                        let mut x = gutter;
                        for (column, c) in text.chars().enumerate() {
                            let chosen = selection
                                .is_some_and(|(a, b)| (line, column) >= a && (line, column) < b);
                            let s = if chosen { SELECTED } else { TEXT };
                            x = grid.put_str(x, y, c.encode_utf8(&mut [0; 4]), s, w);
                            if x >= w {
                                break;
                            }
                        }
                    }
                    None => {
                        grid.put_str(gutter, y, "…", MISSING, w);
                    }
                }
                self.hits.push((
                    Rect::new(gutter, y, w.saturating_sub(gutter), 1),
                    Hit::Text { line, column: 0 },
                ));
            }
            grid.tag_since(
                from,
                RegionKind::ScrollArea {
                    content_rows: doc.head.lines,
                    top: view.top,
                },
                Bounds::cells(0.0, 1.0, f32::from(w), f32::from(text_rows)),
                id,
            );
            if view.caret.0 >= view.top && view.caret.0 < view.top + u32::from(text_rows) {
                let y = (view.caret.0 - view.top) as u16 + 1;
                let x = doc.line(view.caret.0).map_or(0, |text| {
                    use unicode_width::UnicodeWidthStr;
                    let before: String = text.chars().take(view.caret.1).collect();
                    before.width() as u16
                });
                grid.cursor = Some(((gutter + x).min(w.saturating_sub(1)), y));
            }
            self.draw_status(replica, &doc, &view, grid);
        } else {
            let status = self.said.clone().unwrap_or_default();
            grid.put_str(0, h.saturating_sub(1), &status, STATUS, w);
        }
    }

    fn draw_tabs(&mut self, replica: &Replica, grid: &mut Grid) {
        let w = self.size.0;
        let mut x = 0;
        for id in &self.order {
            let Some(tab) = replica.shell.tabs.iter().find(|t| t.id == *id) else {
                continue;
            };
            let s = if Some(*id) == self.active {
                TAB_ACTIVE
            } else {
                TAB
            };
            let from = grid.paint.len();
            let start = x;
            x = grid.put_str(x, 0, " ", s, w);
            x = grid.put_str(x, 0, &tab.label, s, w);
            x = grid.put_str(x, 0, " ", s, w);
            let label_end = x;
            x = grid.put_str(x, 0, if tab.dirty { "●" } else { "×" }, s, w);
            let close = Rect::new(label_end, 0, x - label_end, 1);
            x = grid.put_str(x, 0, " ", s, w);
            self.hits
                .push((Rect::new(start, 0, label_end - start, 1), Hit::Tab(*id)));
            self.hits.push((close, Hit::Close(*id)));
            let mut state = 0;
            if Some(*id) == self.active {
                state |= region::SELECTED;
            }
            if tab.dirty {
                state |= region::DIRTY;
            }
            grid.tag(
                from,
                RegionKind::Tab { closable: true },
                Bounds::cells(f32::from(start), 0.0, f32::from(x - start), 1.0),
                *id,
                state,
                Some(&tab.label),
            );
            if x >= w {
                break;
            }
        }
        for gap in x..w {
            grid.put_str(gap, 0, " ", TAB, w);
        }
    }

    fn draw_status(&self, replica: &Replica, doc: &Doc, view: &DocView, grid: &mut Grid) {
        let (w, h) = self.size;
        let y = h.saturating_sub(1);
        for x in 0..w {
            grid.put_str(x, y, " ", STATUS, w);
        }
        let label = (self.active)
            .and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id))
            .map_or("", |t| t.path.as_str());
        let mut text = format!(
            " {label}  Ln {}, Col {}",
            view.caret.0 + 1,
            view.caret.1 + 1
        );
        if doc.head.lines > 0 && !self.pending.is_empty() {
            text.push_str("  ·");
        }
        if let Some(said) = &self.said {
            text.push_str("  ");
            text.push_str(said);
        }
        grid.put_str(0, y, &text, STATUS, w);
    }

    /// What a press at a cell acts on, as the last draw laid it out.
    pub fn hit(&self, x: u16, y: u16) -> Option<Hit> {
        let (_, hit) = self.hits.iter().find(|(r, _)| r.contains(x, y))?;
        Some(match *hit {
            Hit::Text { line, .. } => Hit::Text {
                line,
                column: usize::from(x.saturating_sub(self.text_left(line))),
            },
            other => other,
        })
    }

    fn text_left(&self, line: u32) -> u16 {
        self.hits
            .iter()
            .find(|(_, h)| matches!(h, Hit::Text { line: l, .. } if *l == line))
            .map_or(0, |(r, _)| r.x)
    }

    /// Takes the person's input.
    pub fn input(&mut self, replica: &mut Replica, input: &Input) -> Vec<Out> {
        self.said = None;
        let mut out = match input {
            Input::Text(text) => self.type_text(replica, text),
            Input::Key { key, mods, .. } => self.key(replica, *key, *mods),
            Input::Mouse {
                kind,
                x,
                y,
                steps,
                mods,
            } => self.mouse(replica, *kind, (*x, *y), *steps, *mods),
        };
        self.clamp(replica);
        out.extend(self.watch(replica));
        out
    }

    fn key(&mut self, replica: &mut Replica, key: Key, mods: Mods) -> Vec<Out> {
        let command = mods.ctrl || mods.cmd;
        if command {
            return match key {
                Key::Char('s') => self.act(replica, Action::Save),
                Key::Char('w') => self.act(replica, Action::Close),
                Key::Char('c') => self.copy(replica).into_iter().collect(),
                Key::Char('a') => {
                    self.select_all(replica);
                    Vec::new()
                }
                Key::PageDown | Key::Tab => {
                    self.step_tab(1);
                    Vec::new()
                }
                Key::PageUp | Key::BackTab => {
                    self.step_tab(-1);
                    Vec::new()
                }
                _ => Vec::new(),
            };
        }
        match key {
            Key::Char(c) => self.type_text(replica, &c.to_string()),
            Key::Enter => self.type_text(replica, "\n"),
            Key::Tab => self.type_text(replica, "    "),
            Key::Backspace => self.delete(replica, false),
            Key::Delete => self.delete(replica, true),
            Key::Left | Key::Right | Key::Up | Key::Down | Key::Home | Key::End => {
                self.step(replica, key, mods.shift);
                Vec::new()
            }
            Key::PageDown | Key::PageUp => {
                let rows = i64::from(self.text_rows().max(1));
                self.scroll(replica, if key == Key::PageDown { rows } else { -rows });
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn mouse(
        &mut self,
        replica: &mut Replica,
        kind: MouseKind,
        (x, y): (f32, f32),
        steps: u8,
        mods: Mods,
    ) -> Vec<Out> {
        let at = (x.max(0.0) as u16, y.max(0.0) as u16);
        match kind {
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let lines = 3 * i64::from(steps.max(1));
                let lines = if kind == MouseKind::ScrollUp {
                    -lines
                } else {
                    lines
                };
                self.scroll(replica, lines);
                Vec::new()
            }
            MouseKind::Left => match self.hit(at.0, at.1) {
                Some(Hit::Tab(id)) => {
                    self.active = Some(id);
                    Vec::new()
                }
                Some(Hit::Close(id)) => {
                    let active = self.active;
                    self.active = Some(id);
                    let out = self.act(replica, Action::Close);
                    self.active = active;
                    out
                }
                Some(Hit::Text { line, column }) => {
                    if let Some(id) = self.active {
                        let view = self.views.entry(id).or_default();
                        let anchor = view.anchor.unwrap_or(view.caret);
                        view.caret = (line, column);
                        view.anchor = mods.shift.then_some(anchor);
                    }
                    Vec::new()
                }
                None => Vec::new(),
            },
            MouseKind::Drag => {
                if let Some(Hit::Text { line, column }) = self.hit(at.0, at.1)
                    && let Some(view) = self.active.and_then(|id| self.views.get_mut(&id))
                {
                    view.anchor.get_or_insert(view.caret);
                    view.caret = (line, column);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn scroll(&mut self, replica: &Replica, lines: i64) {
        let Some(id) = self.active else {
            return;
        };
        let total = replica.doc(id).map_or(1, |d| d.head.lines);
        let rows = u32::from(self.text_rows().max(1));
        let most = total.saturating_sub(rows.min(total));
        let view = self.views.entry(id).or_default();
        view.top = (i64::from(view.top) + lines).clamp(0, i64::from(most)) as u32;
    }

    fn step_tab(&mut self, by: i64) {
        let Some(at) = self
            .active
            .and_then(|a| self.order.iter().position(|id| *id == a))
        else {
            return;
        };
        let n = self.order.len() as i64;
        self.active = Some(self.order[(at as i64 + by).rem_euclid(n) as usize]);
    }

    fn step(&mut self, replica: &Replica, key: Key, extend: bool) {
        let Some(id) = self.active else {
            return;
        };
        let Some(doc) = self.shown(replica, id) else {
            return;
        };
        let rows = u32::from(self.text_rows().max(1));
        let view = self.views.entry(id).or_default();
        let (mut line, mut column) = view.caret;
        let len = |line| doc.line(line).map_or(0, |t| t.chars().count());
        let last = doc.head.lines.saturating_sub(1);
        match key {
            Key::Left if column > 0 => column -= 1,
            Key::Left if line > 0 => {
                line -= 1;
                column = len(line);
            }
            Key::Right if column < len(line) => column += 1,
            Key::Right if line < last => {
                line += 1;
                column = 0;
            }
            Key::Up => line = line.saturating_sub(1),
            Key::Down => line = (line + 1).min(last),
            Key::Home => column = 0,
            Key::End => column = len(line),
            _ => {}
        }
        column = column.min(len(line));
        let anchor = view.anchor.unwrap_or(view.caret);
        view.anchor = extend.then_some(anchor);
        view.caret = (line, column);
        if line < view.top {
            view.top = line;
        } else if line >= view.top + rows {
            view.top = line + 1 - rows;
        }
    }

    fn select_all(&mut self, replica: &Replica) {
        let Some(id) = self.active else {
            return;
        };
        let Some(doc) = self.shown(replica, id) else {
            return;
        };
        let last = doc.head.lines.saturating_sub(1);
        let end = doc.line(last).map_or(0, |t| t.chars().count());
        let view = self.views.entry(id).or_default();
        view.anchor = Some((0, 0));
        view.caret = (last, end);
    }

    /// The selection's bytes in the shown document, or the caret's.
    fn range(&self, doc: &Doc, view: &DocView) -> Option<(u64, u64)> {
        let caret = doc.byte_at(view.caret.0, view.caret.1)?;
        let anchor = match view.anchor {
            Some((line, column)) => doc.byte_at(line, column)?,
            None => caret,
        };
        Some((caret.min(anchor), caret.max(anchor)))
    }

    fn copy(&self, replica: &Replica) -> Option<Out> {
        let id = self.active?;
        let doc = self.shown(replica, id)?;
        let view = self.views.get(&id)?;
        let (from, to) = self.range(&doc, view)?;
        (from < to).then(|| Out::Clipboard(doc.text(from, to).unwrap_or_default().to_string()))
    }

    fn type_text(&mut self, replica: &Replica, text: &str) -> Vec<Out> {
        self.edit(replica, |_, from, to| Some((from, to, text.to_string())))
    }

    fn delete(&mut self, replica: &Replica, forward: bool) -> Vec<Out> {
        self.edit(replica, |doc, from, to| {
            if from < to {
                return Some((from, to, String::new()));
            }
            if forward {
                let (line, column) = doc.position_of(from)?;
                let len = doc.line(line)?.chars().count();
                let next = if column < len {
                    doc.byte_at(line, column + 1)?
                } else {
                    doc.line_start(line + 1)?
                };
                (next > from).then(|| (from, next, String::new()))
            } else {
                let (line, column) = doc.position_of(from)?;
                let before = if column > 0 {
                    doc.byte_at(line, column - 1)?
                } else if line > 0 {
                    let above = doc.line(line - 1)?.chars().count();
                    doc.byte_at(line - 1, above)?
                } else {
                    return None;
                };
                Some((before, from, String::new()))
            }
        })
    }

    /// Makes an edit of the shown text at the selection, shows it at once and sends it.
    fn edit(
        &mut self,
        replica: &Replica,
        make: impl FnOnce(&Doc, u64, u64) -> Option<(u64, u64, String)>,
    ) -> Vec<Out> {
        let Some(id) = self.active else {
            return Vec::new();
        };
        let Some(doc) = self.shown(replica, id) else {
            return Vec::new();
        };
        let view = self.views.get(&id).copied().unwrap_or_default();
        let Some((from, to)) = self.range(&doc, &view) else {
            return Vec::new();
        };
        let Some((at, end, insert)) = make(&doc, from, to) else {
            return Vec::new();
        };
        let revision = replica.doc(id).map_or(0, |d| d.head.revision);
        self.serial += 1;
        let pending = Pending {
            serial: self.serial,
            id,
            at,
            remove: end - at,
            insert: insert.clone(),
        };
        self.pending.push(pending);
        // The caret goes after what was put in.
        if let Some(shown) = self.shown(replica, id)
            && let Some(caret) = shown.position_of(at + insert.len() as u64)
        {
            let rows = u32::from(self.text_rows().max(1));
            let view = self.views.entry(id).or_default();
            view.caret = caret;
            view.anchor = None;
            if caret.0 >= view.top + rows {
                view.top = caret.0 + 1 - rows;
            }
        }
        vec![Out::Send(ClientMsg::Act(Act {
            epoch: self.epoch,
            serial: self.serial,
            target: id,
            revision,
            action: Action::Edit {
                at,
                remove: end - at,
                insert,
            },
        }))]
    }

    fn act(&mut self, replica: &Replica, action: Action) -> Vec<Out> {
        let Some(id) = self.active else {
            return Vec::new();
        };
        self.serial += 1;
        let revision = replica.doc(id).map_or(0, |d| d.head.revision);
        vec![Out::Send(ClientMsg::Act(Act {
            epoch: self.epoch,
            serial: self.serial,
            target: id,
            revision,
            action,
        }))]
    }
}

#[cfg(test)]
mod tests;
