//! The watched part of an ACP session. Keep wrapping and scrolling local to the window.
use crate::{acp::Composer, look::Look, threads::wrap_spans};
use cellix_render::{Grid, Rect, Style};
use cellix_wire::state::program::{AcpPress, Controls, Conversation, Entry, Progress};

mod permission;
mod review;
fn cells(area: Rect, grid: &Grid) -> impl Iterator<Item = &cellix_render::Cell> {
    (area.y..area.bottom()).flat_map(move |y| (area.x..area.right()).map(move |x| grid.cell(x, y)))
}

fn overpainted(r: Rect, grid: &Grid, mark: usize, before: &[cellix_render::Cell]) -> bool {
    let u = |n: u16| cellix_render::units(f32::from(n));
    let inside = (u(r.x) + 1, u(r.y) + 1, u(r.right()) - 1, u(r.bottom()) - 1);
    !cells(r, grid).eq(before) || grid.paint_since(mark).iter().any(|p| p.inks_in(inside))
}

use crate::acp::Mark;

#[derive(Clone, Copy)]
enum Prefix {
    Plain,
    User,
    Indent,
    Mark(Mark),
}

fn mark(state: Progress, tool: bool) -> Prefix {
    Prefix::Mark(match state {
        Progress::Waiting => Mark::Waiting,
        Progress::Active if tool => Mark::Turning,
        Progress::Active => Mark::Current,
        Progress::Asking => Mark::Asking,
        Progress::Completed => Mark::Done,
        Progress::Failed => Mark::Failed,
    })
}

#[derive(Debug, Default)]
pub(in crate::state::window) struct Talk {
    pub(in crate::state::window) review: std::cell::RefCell<review::Review>,
    pub(in crate::state::window) card: std::cell::RefCell<permission::Card>,
    pub(in crate::state::window) markdown: Option<&'static dyn crate::markdown::Markdown>,
    pub(super) max: std::cell::Cell<u32>,
    hits: std::cell::RefCell<Vec<Hit>>,
    pub(super) stop: std::cell::Cell<Option<Rect>>,
}

enum Line {
    Review(u64, u64),
    Text(String, Style, Prefix),
    Page(std::rc::Rc<dyn crate::markdown::PageRow>),
}

impl Talk {
    pub(super) fn permission_well(&self) -> Option<Rect> {
        self.card.borrow().well()
    }

    pub(super) fn shows_if_wider(
        &self,
        ask: &cellix_wire::state::program::Permission,
        by: u16,
        measure: &dyn cellix_render::Measure,
    ) -> bool {
        self.card.borrow().shows_if_wider(ask, by, measure)
    }

    pub(super) fn draw(
        &self,
        grid: &mut Grid,
        look: Look,
        area: Rect,
        focused: bool,
        (tab, chat): (Option<&cellix_wire::state::ProgramTab>, &Conversation),
        back: u32,
    ) {
        let name = tab.map_or("agent", |t| t.name.as_str());
        self.hits.borrow_mut().clear();
        self.stop.set(None);
        self.max.set(0);
        if area.w < 7 || area.h < 3 {
            return;
        }
        let Look { theme, measure } = look;
        let base = theme.sidebar;
        let quiet = Style {
            fg: theme.gutter.fg,
            ..base
        };
        let bold = Style { bold: true, ..base };
        let error = Style {
            fg: theme.error,
            ..base
        };
        let width = area.w - 4;
        let x = area.x + 2;
        let end = x + width;
        let short = chat.permission.is_some() && area.h <= 18;
        let rows = wrap_spans(&chat.draft, f32::from(width - 2), measure);
        let height = rows
            .len()
            .clamp(1, if short { 1 } else { 6 })
            .min(usize::from(area.h - 2)) as u16;
        let field = Rect::new(x, area.bottom() - height - 1, width, height);
        Composer {
            name,
            ended: chat.ended,
            text: &chat.draft,
            anchor: chat.anchor as usize,
            caret: chat.caret as usize,
        }
        .draw(grid, field, focused, look);
        // In short panes use the status and attachment rows to read the
        // request. Leave the input visible for a draft in progress.
        if short && let (Some(ask), Some(controls)) = (&chat.permission, &chat.controls) {
            let space = Rect::new(area.x + 1, area.y, area.w - 2, area.h - 3);
            self.card
                .borrow_mut()
                .draw(grid, look, space, controls.generation, ask);
            return;
        }
        let extra = chat.controls.as_ref().map_or(0, |controls| {
            self.controls(grid, look, field, area, chat, controls)
        });
        let status = field.y.saturating_sub(2 + extra).max(area.y);
        let mut end = end;
        if chat.ended
            && let Some(controls) = &chat.controls
        {
            let label = "Start Again";
            let cells = crate::measures::button_cells(label, measure);
            let w = cells.chars().count() as u16;
            if w <= width {
                let at = end - w;
                grid.large_button(
                    at,
                    status,
                    &cells,
                    label,
                    theme.button,
                    Style {
                        bg: theme.button,
                        fg: theme.button_text,
                        ..base
                    },
                );
                self.hits.borrow_mut().push(Hit {
                    place: Rect::new(at, status, w, 1),
                    generation: controls.generation,
                    action: Control::Press(AcpPress::Restart),
                });
                end = at.saturating_sub(1).max(x);
            }
        } else if chat.can_stop {
            let cells = crate::measures::button_cells("Stop", measure);
            let w = cells.chars().count() as u16;
            if width > w + 1 {
                let at = end - w;
                let bg = theme.quiet_button(base.bg);
                grid.large_button(at, status, &cells, "Stop", bg, Style { bg, ..base });
                self.stop.set(Some(Rect::new(at, status, w, 1)));
                end = at.saturating_sub(1);
            }
        }
        let at = (x + 2).min(end);
        if at >= x + 2 {
            use cellix_wire::state::Mark as State;
            let position = f32::from(x) + 0.5;
            let size = crate::measures::WAIT_SPIN;
            match tab.and_then(|t| t.mark) {
                Some(State::Failed) => grid.dot(position, status, size, theme.error, base),
                Some(State::NeedsYou | State::Question) => {
                    grid.dot(position, status, size, theme.attention, base)
                }
                Some(State::Working) => grid.spinner(position, status, size, theme.accent, base),
                _ if chat.ended => grid.dot(position, status, size, theme.error, base),
                _ => {}
            }
        }
        let mut words = String::new();
        for hint in &chat.status {
            let candidate = if words.is_empty() {
                if hint == crate::acp::SAVING[0] {
                    crate::acp::saving(f32::from(end - at), measure).into()
                } else {
                    hint.clone()
                }
            } else {
                format!("{words} · {hint}")
            };
            if !words.is_empty()
                && measure
                    .width(&candidate, cellix_render::Font::default())
                    .max(candidate.chars().count() as f32)
                    > f32::from(end - at)
            {
                break;
            }
            words = candidate;
        }
        if chat.partial_draft {
            words.insert_str(0, "Part of draft  ·  ");
        }
        let (state, hints) = words.split_once(" · ").unwrap_or((&words, ""));
        grid.label(at, status, state, base, end);
        if !hints.is_empty() {
            let px = f32::from(at) + measure.width(state, cellix_render::Font::default());
            grid.label_at(
                px,
                at + state.chars().count() as u16,
                status,
                &format!(" · {hints}"),
                quiet,
                end,
                100,
            );
        }
        let end = x + width;
        let top = area.y + 1;
        let above = if let (Some(ask), Some(controls)) = (&chat.permission, &chat.controls) {
            let space = Rect::new(
                area.x + 1,
                area.y + 1,
                area.w - 2,
                status.saturating_sub(area.y + 2),
            );
            self.card
                .borrow_mut()
                .draw(grid, look, space, controls.generation, ask)
        } else {
            // The previous card can still be on screen until presentation.
            status
        };
        let available = usize::from(above.saturating_sub(top + 1));
        if available == 0 {
            return;
        }
        let mut lines = Vec::new();
        let markdown = self.markdown.unwrap_or(&crate::markdown::Plain);
        let add = |lines: &mut Vec<Line>, text: &str, style: Style, prefix: Prefix| {
            let inset = if matches!(prefix, Prefix::Plain) {
                0
            } else {
                2
            };
            for (i, (a, b)) in wrap_spans(text, f32::from(width - inset), measure)
                .into_iter()
                .enumerate()
            {
                let lead = if i > 0 && matches!(prefix, Prefix::Mark(_)) {
                    Prefix::Indent
                } else {
                    prefix
                };
                lines.push(Line::Text(text[a..b].to_string(), style, lead));
            }
        };
        if chat.earlier {
            add(
                &mut lines,
                "Showing recent messages only",
                quiet,
                Prefix::Plain,
            );
        }
        if chat.entries.is_empty() {
            add(&mut lines, name, bold, Prefix::Plain);
            add(
                &mut lines,
                &format!(
                    "Works in {}. It asks before it changes files, and Review shows what it changed.",
                    chat.folder
                ),
                quiet,
                Prefix::Plain,
            );
        }
        let mut previous_tool = false;
        for (i, item) in chat.entries.iter().enumerate() {
            let tool = matches!(item, Entry::Tool { .. });
            if i != 0 && !(tool && previous_tool) {
                add(&mut lines, "", base, Prefix::Plain);
            }
            previous_tool = tool;
            match item {
                Entry::User(text) => add(&mut lines, text, base, Prefix::User),
                Entry::Reply(text) => {
                    let text = text.trim_start();
                    let page = markdown.lay_out(text, f32::from(width), 100, measure);
                    if page.is_empty() {
                        add(&mut lines, text, base, Prefix::Plain);
                    } else {
                        lines.extend(page.into_iter().map(Line::Page));
                    }
                }
                Entry::Note(text) => add(&mut lines, text, quiet, Prefix::Plain),
                Entry::Thought(text) => add(
                    &mut lines,
                    text,
                    Style {
                        italic: true,
                        ..quiet
                    },
                    Prefix::Plain,
                ),
                Entry::Error(text) => add(&mut lines, text, error, Prefix::Plain),
                Entry::Tool {
                    title,
                    state,
                    output,
                } => {
                    add(
                        &mut lines,
                        title,
                        if *state == Progress::Failed {
                            error
                        } else {
                            bold
                        },
                        mark(*state, true),
                    );
                    if !output.is_empty() {
                        add(&mut lines, output, quiet, Prefix::Indent);
                    }
                }
                Entry::Plan(steps) => {
                    add(&mut lines, "PLAN", quiet, Prefix::Plain);
                    for (state, text) in steps {
                        add(
                            &mut lines,
                            text,
                            if *state == Progress::Completed {
                                quiet
                            } else {
                                base
                            },
                            mark(*state, false),
                        );
                    }
                }
            }
            for edit in chat.edits.iter().filter(|e| e.entry as usize == i) {
                if let Some(done) = &edit.decision {
                    add(
                        &mut lines,
                        &format!("{done} · {}", edit.path),
                        quiet,
                        Prefix::Plain,
                    );
                    continue;
                }
                add(&mut lines, &edit.path, bold, Prefix::Plain);
                for (sign, line) in &edit.preview {
                    let fg = match sign {
                        '+' => theme.git_added,
                        '-' => theme.error,
                        _ => quiet.fg,
                    };
                    add(
                        &mut lines,
                        &format!("{sign} {line}"),
                        Style { fg, ..base },
                        Prefix::Plain,
                    );
                }
                if let Some(controls) = &chat.controls
                    && chat.permission.is_none()
                {
                    lines.push(Line::Review(controls.generation, edit.id));
                }
            }
        }
        let max = lines.len().saturating_sub(available);
        self.max.set(max as u32);
        let shown = lines
            .iter()
            .skip(max.saturating_sub(back as usize))
            .take(available)
            .enumerate();
        let pages: Vec<_> = shown
            .clone()
            .filter_map(|(i, line)| match line {
                Line::Page(row) => Some((row.as_ref(), f32::from(top) + i as f32)),
                _ => None,
            })
            .collect();
        markdown.draw_blocks(
            grid,
            &pages,
            (f32::from(x), f32::from(end), base.bg),
            (measure, theme),
        );
        let mut user_rows = 0;
        for (i, line) in shown {
            let y = top + i as u16;
            match line {
                Line::Review(generation, id) => self.review.borrow_mut().draw(
                    grid,
                    look,
                    Rect::new(x, y, width, 1),
                    *generation,
                    *id,
                ),
                Line::Text(line, style, prefix) => match prefix {
                    Prefix::User => {
                        let mut raised_theme = *theme;
                        raised_theme.popup = theme.popup_ground(measure.in_cells());
                        if user_rows == 0 {
                            user_rows = lines
                                .iter()
                                .skip(max.saturating_sub(back as usize) + i)
                                .take(available - i)
                                .take_while(|line| matches!(line, Line::Text(_, _, Prefix::User)))
                                .count();
                            crate::acp::panel(
                                grid,
                                Rect::new(x, y, width, user_rows as u16),
                                false,
                                &raised_theme,
                            );
                        }
                        user_rows -= 1;
                        let raised = Style {
                            bg: raised_theme.popup,
                            ..base
                        };
                        grid.fill(Rect::new(x, y, width, 1), raised);
                        grid.put_str(
                            x,
                            y,
                            "▎",
                            Style {
                                fg: theme.accent,
                                painted: true,
                                ..raised
                            },
                            end,
                        );
                        grid.label(x + 2, y, line, raised, end);
                    }
                    Prefix::Plain => {
                        grid.label(x, y, line, *style, end);
                    }
                    Prefix::Indent | Prefix::Mark(_) => {
                        if let Prefix::Mark(mark) = prefix {
                            mark.draw(grid, (x, y), theme);
                        }
                        grid.label_at(f32::from(x + 2) + 0.24, x + 2, y, line, *style, end, 100);
                    }
                },
                Line::Page(row) => markdown.draw_row(
                    grid,
                    row.as_ref(),
                    &crate::markdown::Look {
                        x: f32::from(x),
                        y,
                        right: f32::from(end),
                        ground: base.bg,
                        words: base.fg,
                        selected: None,
                        linked: &|_| false,
                    },
                    (measure, theme),
                ),
            }
        }
    }
}

#[derive(Clone, Debug)]
enum Control {
    Add,
    Press(AcpPress),
}

#[derive(Debug)]
struct Hit {
    place: Rect,
    generation: u64,
    action: Control,
}

impl Talk {
    pub(in crate::state::window) fn press(
        &self,
        x: u16,
        y: u16,
        document: Option<&cellix_wire::state::Tab>,
    ) -> Option<Result<cellix_wire::state::Action, &'static str>> {
        let hits = self.hits.borrow();
        let hit = hits.iter().find(|h| h.place.contains(x, y))?;
        let press = match &hit.action {
            Control::Add => {
                let Some(tab) = document.filter(|t| !t.path.is_empty()) else {
                    return Some(Err("Open a workspace file to add it to this message"));
                };
                AcpPress::Attach {
                    document: tab.id,
                    path: tab.path.clone(),
                }
            }
            Control::Press(press) => press.clone(),
        };
        Some(Ok(cellix_wire::state::Action::Acp {
            generation: hit.generation,
            press,
        }))
    }

    fn controls(
        &self,
        grid: &mut Grid,
        look: Look,
        field: Rect,
        area: Rect,
        chat: &Conversation,
        controls: &Controls,
    ) -> u16 {
        let Look { theme, measure } = look;
        if field.y.saturating_sub(area.y) < 5 || field.w < 10 || chat.ended {
            return 0;
        }
        let y = field.y - 2;
        // Put the offer on the attachment row. Stop and the typing field
        // stay where they were when the checkpoint began.
        if let Some(hold) = chat.send_without {
            let label = crate::acp::SEND_WITHOUT;
            let cells = crate::measures::button_cells(label, measure);
            let width = cells.chars().count() as u16;
            if width <= field.w {
                let x = field.right() - width;
                let bg = theme.quiet_button(theme.sidebar.bg);
                grid.button(
                    x,
                    y,
                    &cells,
                    label,
                    bg,
                    Style {
                        bg,
                        fg: theme.text.fg,
                        ..theme.sidebar
                    },
                );
                self.review.borrow_mut().offer(
                    grid,
                    Rect::new(x, y, width, 1),
                    controls.generation,
                    hold,
                );
                return 2;
            }
        }
        let mut x = field.x;
        let mut button = |label: &str, action: Control| {
            let cells = crate::measures::button_cells(label, measure);
            let width = cells.chars().count() as u16;
            if width > field.right().saturating_sub(x) {
                return false;
            }
            let bg = theme.quiet_button(theme.sidebar.bg);
            grid.button(
                x,
                y,
                &cells,
                label,
                bg,
                Style {
                    bg,
                    fg: theme.text.fg,
                    ..theme.sidebar
                },
            );
            self.hits.borrow_mut().push(Hit {
                place: Rect::new(x, y, width, 1),
                generation: controls.generation,
                action,
            });
            x += width + 1;
            true
        };
        if !controls.sign_in.is_empty() {
            for (index, label) in controls.sign_in.iter().enumerate() {
                if !label.is_empty() {
                    button(
                        label,
                        Control::Press(AcpPress::SignIn {
                            index: index as u32,
                            label: label.clone(),
                        }),
                    );
                }
            }
        } else {
            let budget = field
                .w
                .saturating_sub(if controls.attached.len() == 1 { 11 } else { 0 })
                / controls.attached.len().max(1) as u16;
            for path in &controls.attached {
                let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
                let name =
                    crate::measures::elide(name, f32::from(budget.saturating_sub(6)), measure);
                button(
                    &format!("{name} ×"),
                    Control::Press(AcpPress::Remove(path.clone())),
                );
            }
            if controls.attached.len() < 2 {
                button("+ File", Control::Add);
            }
        }
        2
    }
}
