//! A permission belongs to this window. A draw might never reach the screen.
//! Only presented, unobscured rows count, and the lit button must itself stand.
use std::collections::BTreeSet;
use std::time::Instant;

use crate::look::Look;
use crate::state::window::QUESTION_WAIT as WAIT;
use crate::whole::{DrawnLine, SpanKind, shown_wrapped};
use cellix_render::{Font, Grid, Measure, Rect, Style};
use cellix_wire::state::Action;
use cellix_wire::state::program::{AcpPress, Choice, Permission};
use cellix_wire::{Input, Key, MouseKind};

const MONO: Font = Font {
    mono: true,
    bold: false,
    italic: false,
    size: 100,
};

#[derive(Debug, Default)]
pub(in crate::state::window) struct Card {
    request: Option<(u64, Box<Permission>)>,
    layout: Option<(u16, Vec<DrawnLine>)>,
    read: BTreeSet<usize>,
    top: usize,
    open: bool,
    diffs: bool,
    refused: bool,
    dragging: bool,
    drawn: Option<Frame>,
    /// Where its buttons stood as the window last stopped showing it.
    stood: Vec<Rect>,
    check: Option<(usize, Vec<cellix_render::Cell>)>,
    visible: Option<Seen>,
    // Until presentation, presses still name the buttons the person saw.
    replaced: Vec<Rect>,
    moved: Vec<Rect>,
    /// The room it was last given.
    space: Rect,
}

fn fits(measure: &dyn Measure, text: &str, room: u16, bold: bool) -> bool {
    let font = Font {
        bold,
        ..Font::default()
    };
    measure.width(text, font) <= f32::from(room)
        && unicode_width::UnicodeWidthStr::width(text) <= usize::from(room)
}

/// A heading too long for its row: what stands on the first, and where the second starts.
fn split_heading(ask: &Permission, space: Rect, measure: &dyn Measure) -> Option<(String, usize)> {
    let fits = |text: &str| fits(measure, text, space.w - 4, true);
    (!fits(&ask.heading) && space.h > 4)
        .then(|| ask.heading.rfind(" asks to "))
        .flatten()
        .map(|at| {
            let lead = format!("{}…", &ask.heading[..at + " asks".len()]);
            if !fits(&ask.heading[at + 1..]) && fits(&lead) {
                (lead, at + " asks ".len())
            } else {
                (ask.heading[..at].to_string(), at + 1)
            }
        })
}

/// A short claim stands above the command. A longer one, or one with hidden characters, goes
/// through the same escaped rows as the command.
fn claim_above(claim: &str, split: bool, space: Rect, measure: &dyn Measure) -> bool {
    space.h >= 5 + u16::from(split)
        && fits(measure, claim, space.w - 4, false)
        && !claim.chars().any(|c| crate::whole::escape(c).is_some())
}

fn claim_words(ask: &Permission) -> Option<String> {
    ask.claim.as_ref().map(|s| format!("It says: {s}"))
}

#[derive(Debug, Clone, PartialEq)]
struct Frame {
    area: Rect,
    well: Rect,
    rows: std::ops::Range<usize>,
    total: usize,
    needed: usize,
    buttons: Vec<(Rect, Choice)>,
    toggle: Option<Rect>,
    change: Option<Rect>,
    whole: bool,
    lit: bool,
}

#[derive(Debug)]
struct Seen {
    frame: Frame,
    rows_since: Instant,
    deny_since: Instant,
    allow_since: Instant,
}

use super::cells;

impl Card {
    pub(super) fn well(&self) -> Option<Rect> {
        self.drawn.as_ref().map(|f| f.well)
    }

    /// Whether a row of what it asks would show in a pane `by` columns wider and no taller.
    pub(super) fn shows_if_wider(&self, ask: &Permission, by: u16, measure: &dyn Measure) -> bool {
        let space = Rect {
            w: self.space.w.saturating_add(by),
            ..self.space
        };
        if space.h < 4 || space.w < 14 {
            return false;
        }
        let split = split_heading(ask, space, measure).is_some();
        let above = claim_words(ask).is_some_and(|s| claim_above(&s, split, space, measure));
        let taken = 4 + u16::from(split) + u16::from(above) + u16::from(ask.warning.is_some());
        space.h > taken
    }

    fn commit(&mut self, now: Instant) {
        if let Some(seen) = &self.visible
            && seen.frame.whole
            && now.saturating_duration_since(seen.rows_since) >= WAIT
        {
            self.read.extend(seen.frame.rows.clone());
        }
    }

    /// Whether it stands on the screen now.
    pub(in crate::state::window) fn up(&self) -> bool {
        self.visible.is_some()
    }

    pub(in crate::state::window) fn begin(&mut self, now: Instant) {
        self.commit(now);
        self.drawn = None;
        self.check = None;
    }

    /// Check both tiers after the window has drawn its menus, tips and borders.
    pub(in crate::state::window) fn finish(&mut self, grid: &Grid, covered: bool) {
        let Some((mark, before)) = self.check.take() else {
            return;
        };
        let Some(frame) = &self.drawn else { return };
        let r = frame.area;
        if covered || super::overpainted(r, grid, mark, &before) {
            self.drawn = None;
        }
    }

    pub(in crate::state::window) fn unseen(&mut self) {
        self.visible = None;
        self.dragging = false;
        self.replaced.clear();
        self.moved.clear();
        if let Some(frame) = self.drawn.take() {
            self.stood = frame.buttons.iter().map(|(r, _)| *r).collect();
        }
        self.check = None;
    }

    pub(in crate::state::window) fn presented(&mut self, now: Instant) {
        self.commit(now);
        let Some(frame) = self.drawn.clone().filter(|_| self.check.is_none()) else {
            if self.drawn.is_none() {
                *self = Self::default();
            } else {
                self.unseen();
            }
            return;
        };
        self.replaced.clear();
        self.moved.clear();
        let prev = self.visible.as_ref();
        let same = prev.filter(|p| p.frame.buttons == frame.buttons);
        let grants = same.filter(|p| p.frame.lit == frame.lit && p.frame.whole == frame.whole);
        let rows = prev.filter(|p| {
            p.frame.whole == frame.whole && p.frame.rows == frame.rows && p.frame.well == frame.well
        });
        self.visible = Some(Seen {
            rows_since: rows.map_or(now, |p| p.rows_since),
            deny_since: same.map_or(now, |p| p.deny_since),
            allow_since: grants.map_or(now, |p| p.allow_since),
            frame,
        });
    }

    pub(in crate::state::window) fn wake(&self) -> Option<Instant> {
        let seen = self.visible.as_ref()?;
        (seen.frame.whole
            && seen
                .frame
                .rows
                .clone()
                .any(|n| n < seen.frame.needed && !self.read.contains(&n)))
        .then_some(seen.rows_since + WAIT)
    }

    pub(in crate::state::window) fn input(
        &mut self,
        input: &Input,
        now: Instant,
    ) -> Option<Result<Option<Action>, String>> {
        let click = match input {
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => Some((*x as u16, *y as u16)),
            _ => None,
        };
        if let Some((x, y)) = click
            && self.moved.iter().any(|r| r.contains(x, y))
        {
            return Some(Err("It moved as you pressed: press again".into()));
        }
        if let Some((x, y)) = click
            && self.replaced.iter().any(|r| r.contains(x, y))
        {
            return Some(Err(crate::acp::CARD_CHANGED.into()));
        }
        // Repeated page keys may arrive before the previous scroll is
        // presented. Move from the last layout, but credit no unseen rows.
        if let Input::Key {
            key: key @ (Key::PageUp | Key::PageDown),
            ..
        } = input
            && let Some(frame) = &self.drawn
            && !frame.rows.is_empty()
            && frame.rows.len() < frame.total
        {
            let page = frame.rows.len();
            self.open = true;
            self.top = if *key == Key::PageDown {
                frame.rows.end.min(frame.total - page)
            } else {
                frame.rows.start.saturating_sub(page)
            };
            return Some(Ok(None));
        }
        // Drawn while the window was behind another, and so not seen: the press that brings the
        // window back answers nothing, and says so.
        if self.visible.is_none()
            && let Some((x, y)) = click
            && match &self.drawn {
                Some(frame) => frame.buttons.iter().any(|(r, _)| r.contains(x, y)),
                None => self.stood.iter().any(|r| r.contains(x, y)),
            }
        {
            return Some(Err(crate::acp::CARD_JUST_CAME.into()));
        }
        let seen = self.visible.as_ref()?;
        let f = &seen.frame;
        // Reading the last row lights Allow in the next draw. Deny
        // has stood unchanged throughout and still takes its own press.
        if self.drawn.as_ref() != Some(f) || self.check.is_some() {
            let (x, y) = click?;
            let (_, choice) = f.buttons.iter().find(|(r, _)| r.contains(x, y))?;
            let Some(next) = self.drawn.as_ref().filter(|_| self.check.is_none()) else {
                return Some(Err(crate::acp::CARD_CHANGED.into()));
            };
            if next.buttons != f.buttons {
                return Some(Err("It moved as you pressed: press again".into()));
            }
            if choice.grants() && next.lit && !f.lit {
                return Some(Err(crate::acp::CARD_READY.into()));
            }
            let mut same = f.clone();
            same.lit = next.lit;
            if choice.grants() || *next != same {
                return Some(Err(crate::acp::CARD_CHANGED.into()));
            }
        }
        let (generation, ask) = self.request.as_ref()?;
        let page = f.rows.len().max(1);
        if let Input::Mouse { kind, x, y, .. } = input {
            if matches!(kind, MouseKind::Left | MouseKind::Up) {
                self.dragging = false;
            }
            if f.total > page
                && f.well.h > 0
                && *x as u16 == f.well.right() - 1
                && ((*kind == MouseKind::Left && f.well.contains(*x as u16, *y as u16))
                    || (*kind == MouseKind::Drag && self.dragging))
            {
                self.dragging = true;
                let along = *y - f32::from(f.well.y);
                let part = if page > 1 {
                    (along - 0.5) / (page - 1) as f32
                } else {
                    (along - 0.25) / 0.5
                };
                self.top = (part.clamp(0.0, 1.0) * (f.total - page) as f32).round() as usize;
                return Some(Ok(None));
            }
        }
        let scroll = match input {
            Input::Mouse {
                kind, x, y, steps, ..
            } if f.area.contains(*x as u16, *y as u16) => {
                let (x, y) = (*x as u16, *y as u16);
                match kind {
                    MouseKind::ScrollDown | MouseKind::ScrollUp => Some((
                        *kind == MouseKind::ScrollDown,
                        3 * usize::from((*steps).max(1)),
                    )),
                    MouseKind::Left => {
                        if f.toggle.is_some_and(|r| r.contains(x, y)) {
                            self.open = !self.open;
                            self.top = 0;
                        } else if f.change.is_some_and(|r| r.contains(x, y)) {
                            self.diffs = !self.diffs;
                            self.open = self.diffs;
                            self.top = if self.diffs {
                                f.needed.saturating_sub(1)
                            } else {
                                0
                            };
                        } else if let Some((_, choice)) =
                            f.buttons.iter().find(|(r, _)| r.contains(x, y))
                        {
                            let grants = choice.grants();
                            let since = if grants {
                                seen.allow_since
                            } else {
                                seen.deny_since
                            };
                            let elapsed = now.saturating_duration_since(since);
                            if elapsed < WAIT {
                                return Some(Err(crate::acp::CARD_JUST_CAME.into()));
                            }
                            if grants && (!f.whole || !f.lit) {
                                let mut missing = (0..f.needed).filter(|n| !self.read.contains(n));
                                if let Some(first) = missing.next() {
                                    self.refused = true;
                                    self.top = first;
                                    self.open = true;
                                    return Some(Err(format!(
                                        "Read the {} rows left before allowing",
                                        missing.count() + 1
                                    )));
                                }
                                return Some(Err(crate::acp::CARD_READY.into()));
                            }
                            let action = Action::Acp {
                                generation: *generation,
                                press: AcpPress::Answer {
                                    request: ask.request.clone(),
                                    choice: *choice,
                                    read: if grants { ask.required } else { 0 },
                                    ms: elapsed.as_millis().min(u128::from(u32::MAX)) as u32,
                                },
                            };
                            self.unseen();
                            return Some(Ok(Some(action)));
                        }
                        return Some(Ok(None));
                    }
                    _ => None,
                }
            }
            _ => None,
        };
        let (down, by) = scroll.filter(|_| f.total > page)?;
        self.open = true;
        self.top = if down {
            (f.rows.start + by.min(page)).min(f.total - page)
        } else {
            f.rows.start.saturating_sub(by.min(page))
        };
        Some(Ok(None))
    }

    pub(super) fn draw(
        &mut self,
        grid: &mut Grid,
        look: Look,
        space: Rect,
        generation: u64,
        ask: &Permission,
    ) -> u16 {
        let Look { theme, measure } = look;
        if !self
            .request
            .as_ref()
            .is_some_and(|(g, p)| *g == generation && **p == *ask)
        {
            let replaced = self
                .visible
                .as_ref()
                .map(|old| old.frame.buttons.iter().map(|(r, _)| *r).collect())
                .unwrap_or_else(|| std::mem::take(&mut self.replaced));
            *self = Self {
                replaced,
                request: Some((generation, Box::new(ask.clone()))),
                ..Self::default()
            };
        }
        self.space = space;
        let ground = theme.popup_ground(measure.in_cells());
        let base = Style {
            bg: ground,
            fg: theme.text.fg,
            ..theme.bar
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let warn = Style {
            fg: theme.warning(),
            ..base
        };
        if space.h < 4 || space.w < 14 {
            if space.h > 0 {
                // The card folded up to a row, on a ground that shows in a light theme too.
                let row = Rect::new(space.x, space.y, space.w, 1);
                let mut raised = *theme;
                raised.popup = theme.popup_ground(true);
                crate::acp::request_panel(grid, row, space, &raised);
                let warn = Style {
                    bg: raised.popup,
                    ..warn
                };
                grid.fill(row, warn);
                let words = crate::acp::folded_words(crate::acp::asks_command(&ask.heading));
                grid.label(row.x + 2, row.y, words, warn, row.right().saturating_sub(1));
            }
            return space.y;
        }

        let fits = |text: &str, room: u16, bold: bool| fits(measure, text, room, bold);
        let split = split_heading(ask, space, measure);
        let claim = claim_words(ask);
        let above = (claim.as_deref()).filter(|s| claim_above(s, split.is_some(), space, measure));
        let inline = claim.as_ref().filter(|_| above.is_none());
        let lines: Vec<_> = inline
            .into_iter()
            .chain(&ask.lines)
            .map(String::as_str)
            .collect();
        let width = space.w - 9;
        let drawn = shown_wrapped(&lines, f32::from(width), None, measure, MONO);
        let rows = &drawn.lines;
        let starts: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(i, l)| (!l.continues).then_some(i))
            .collect();
        let offset = usize::from(inline.is_some());
        let required = offset + ask.required as usize;
        let needed = starts.get(required).copied().unwrap_or(rows.len());
        let has_diff = needed < rows.len();
        let total = if self.diffs { rows.len() } else { needed };
        if !self
            .layout
            .as_ref()
            .is_some_and(|(w, r)| *w == width && r == rows)
        {
            self.layout = Some((width, rows.clone()));
            self.read.clear();
            if let Some(old) = self.visible.take() {
                self.moved = old.frame.buttons.iter().map(|(r, _)| *r).collect();
            }
            self.top = 0;
        }
        let warning = if !drawn.whole && !rows.is_empty() {
            Some("Part of it can't be shown as it is")
        } else {
            ask.warning.as_deref()
        };
        let fixed = 4 + u16::from(split.is_some()) + u16::from(above.is_some());
        let mut room = usize::from(space.h - fixed);
        let show_warning = warning.is_some() && room > 0;
        room -= usize::from(show_warning);
        let detail = room >= 2 && (room != total || total > 6);
        room -= usize::from(detail);
        let more = total > 6 && room >= 6;
        room -= usize::from(more);
        let count = room.min(total).min(if self.open {
            8
        } else if more {
            5
        } else {
            6
        });
        let top = self.top.min(total - count);
        let range = top..top + count;
        let height =
            fixed + count as u16 + u16::from(more) + u16::from(detail) + u16::from(show_warning);
        let area = Rect::new(space.x, space.bottom() - height, space.w, height);
        let x = area.x + 2;
        let right = area.right() - 2;
        let mut y = area.y + 1;
        let mut raised = *theme;
        raised.popup = ground;
        crate::acp::request_panel(grid, area, space, &raised);
        grid.fill(area, base);
        let heading = Style { bold: true, ..base };
        let mut whole = true;
        let mut title = ask.heading.as_str();
        if let Some((ref name, at)) = split {
            grid.label(x, y, name, heading, right);
            whole &= fits(name, right - x, true) && stands(grid, x, y, right, name);
            title = &title[at..];
            y += 1;
        }
        grid.label(x, y, title, heading, right);
        whole &= fits(title, right - x, true)
            && stands(grid, x, y, right, title)
            && drawn.whole
            && count > 0
            && needed > 0
            && starts.len() == lines.len()
            && required <= lines.len()
            && ask.required > 0;
        y += 1;
        if let Some(claim) = above {
            grid.label(x, y, claim, dim, right);
            whole &= stands(grid, x, y, right, claim);
            y += 1;
        }
        let well = Rect::new(x, y, right - x, count as u16);
        let text = x + 3;
        let code = Style {
            bg: theme.well,
            painted: !measure.in_cells(),
            ..base
        };
        grid.fill(well, code);
        if !measure.in_cells() && count > 0 {
            grid.panel(
                cellix_render::Bounds::cells(
                    f32::from(x),
                    f32::from(y),
                    f32::from(well.w),
                    f32::from(well.h),
                ),
                6,
                Some(theme.well),
                None,
            );
        }
        let mut change = None;
        for i in range.clone() {
            let line = &rows[i];
            let logical = starts
                .partition_point(|start| *start <= i)
                .saturating_sub(1);
            let link = has_diff && logical + 1 == required;
            if link {
                change = Some(Rect::new(x, y, well.w, 1));
            }
            let mark = if line.continues {
                Some("↪")
            } else {
                ask.marks
                    .iter()
                    .find(|(n, _)| *n as usize + offset == logical)
                    .map(|(_, m)| m.as_str())
            };
            if let Some(mark) = mark {
                grid.label(
                    x + 1,
                    y,
                    mark,
                    Style {
                        fg: theme.warning(),
                        painted: false,
                        ..code
                    },
                    text,
                );
                whole &= stands(grid, x + 1, y, text, mark);
            }
            let mut at = text;
            let mut before = String::new();
            let mut key = if !line.continues
                && logical >= offset
                && ask.keyed.contains(&((logical - offset) as u32))
            {
                lines[logical].find(": ").map_or(0, |end| end + 1)
            } else {
                0
            };
            for span in &line.spans {
                let fg = if span.kind != SpanKind::Text {
                    theme.warning()
                } else if link {
                    theme.accent
                } else if logical < offset {
                    theme.popup_dim
                } else {
                    code.fg
                };
                let cut = key.min(span.text.len());
                key -= cut;
                let (name, value) =
                    if span.kind == SpanKind::Text && span.text.is_char_boundary(cut) {
                        span.text.split_at(cut)
                    } else {
                        ("", span.text.as_str())
                    };
                for (words, fg) in [(name, theme.popup_dim), (value, fg)] {
                    if words.is_empty() {
                        continue;
                    }
                    at = grid.put_str(at, y, words, Style { fg, ..code }, right - 2);
                    if !measure.in_cells() {
                        let px = f32::from(text) + measure.width(&before, MONO);
                        grid.text_run(
                            (px, f32::from(y)),
                            f32::from(right - 2),
                            words,
                            (fg, false),
                            MONO,
                        );
                    }
                    before.push_str(words);
                }
            }
            whole &= !line.cut && stands(grid, text, y, right - 2, &before);
            y += 1;
        }
        if count > 0 && count < total {
            crate::acp::scroll_bar(grid, well, top, total, !measure.in_cells(), theme);
        }
        let mut toggle = None;
        if more {
            let word = if self.open { "Show less" } else { "Show all" };
            let w = (word.chars().count() as u16)
                .max(measure.width(word, Font::default()).ceil() as u16);
            if right - x >= w {
                let at = right - w;
                let label = if self.open {
                    let rows = format!("Rows {}–{} of {total}", top + 1, top + count);
                    let hint = format!("{rows} · Scroll for more");
                    if top + count < total && fits(&hint, at - x, false) {
                        hint
                    } else {
                        rows
                    }
                } else {
                    format!("… {} more rows", total - count)
                };
                grid.label(x, y, &label, dim, at);
                grid.label(
                    at,
                    y,
                    word,
                    Style {
                        fg: theme.accent,
                        ..base
                    },
                    right,
                );
                toggle = Some(Rect::new(at, y, w, 1));
            }
            y += 1;
        }
        // A cell fill cannot erase a text run on the pixel tier. Choose
        // between the hint and the unread count before painting this row.
        let mut hint = detail.then_some(y);
        y += u16::from(detail);
        if let Some(warning) = warning {
            if show_warning {
                grid.label(x, y, warning, warn, right);
                whole &= fits(warning, right - x, false) && stands(grid, x, y, right, warning);
                y += 1;
            } else {
                whole = false;
            }
        }
        let mut missing = (0..needed).filter(|n| !self.read.contains(n));
        let first = missing.next();
        let lit = whole && first.is_none();
        let mut buttons = Vec::new();
        let mut end = right;
        let mut labels = Vec::new();
        // Preserve the one-time choice in narrow panes. Never substitute
        // Always Allow for an Allow which could have fit on its own.
        let mut choices = ask.choices.clone();
        choices.sort_by_key(|c| *c == Choice::AlwaysAllow);
        for choice in choices.into_iter().filter(|c| !c.grants() || whole) {
            let cells = crate::measures::button_cells(choice.label(), measure);
            let w = cells.chars().count() as u16;
            // Keep a count beside the one-time choice when there is
            // no hint row. Reserve it even after reading, so Allow stays put.
            let keep_count = choice == Choice::AlwaysAllow
                && !labels.is_empty()
                && labels.iter().any(|(c, _, _)| *c == Choice::Allow)
                && !detail
                && count < needed;
            if w > end.saturating_sub(x) || keep_count {
                continue;
            }
            labels.push((choice, cells, w));
            end = end.saturating_sub(w + 1);
        }
        labels.sort_by_key(|(c, _, _)| *c == Choice::Allow);
        end = right;
        for (choice, label, w) in labels.into_iter().rev() {
            let active = lit && choice.grants() && end == right;
            let bg = if active {
                theme.button
            } else {
                theme.quiet_button(ground)
            };
            let fg = if active {
                theme.button_text
            } else if !lit && choice.grants() {
                theme.popup_dim
            } else {
                base.fg
            };
            let at = end - w;
            grid.button(at, y, &label, choice.label(), bg, Style { fg, bg, ..base });
            buttons.push((Rect::new(at, y, w, 1), choice));
            end = at.saturating_sub(1);
        }
        if let Some(first) = first.filter(|_| whole && ask.choices.iter().any(|c| c.grants())) {
            let left = 1 + missing.count();
            let noun = if left == 1 { "row" } else { "rows" };
            let mut message = format!("Read {left} more {noun} to allow");
            if self.refused {
                message.push_str(&format!(", from row {}", first + 1));
            }
            let style = if self.refused { warn } else { dim };
            if fits(&message, end.saturating_sub(x), false) {
                grid.label(x, y, &message, style, end);
            } else if let Some(row) = hint.take() {
                grid.label(x, row, &message, style, right);
            } else {
                let short = [
                    format!("Read {left} more to allow"),
                    format!("Read {left} to allow"),
                    format!("Read {left}"),
                ];
                if let Some(text) = short
                    .iter()
                    .find(|text| fits(text, end.saturating_sub(x), false))
                {
                    grid.label(x, y, text, style, end);
                }
            }
        }
        if let Some(row) = hint {
            let text = if fits(&ask.detail, right - x, false) {
                ask.detail.as_str()
            } else if has_diff {
                "Press the change to see it."
            } else {
                ""
            };
            grid.label(x, row, text, dim, right);
        }
        self.drawn = Some(Frame {
            area,
            well,
            rows: range,
            total,
            needed,
            buttons,
            toggle,
            change,
            whole,
            lit,
        });
        self.check = Some((grid.mark_paint(), cells(area, grid).cloned().collect()));
        area.y
    }
}

fn stands(grid: &Grid, x: u16, y: u16, right: u16, text: &str) -> bool {
    let mut shown = String::new();
    for column in x..right {
        shown.push_str(&grid.cell(column, y).symbol);
    }
    shown.starts_with(text.trim_end())
}
