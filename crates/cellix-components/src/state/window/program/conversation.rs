//! The watched part of an ACP session. Keep wrapping and scrolling local to the window.
use crate::{acp::Composer, look::Look, threads::wrap_spans};
use cellix_render::{Grid, Rect, Style};
use cellix_wire::state::program::{Conversation, Entry, Progress};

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
    pub(in crate::state::window) markdown: Option<&'static dyn crate::markdown::Markdown>,
    pub(super) max: std::cell::Cell<u32>,
    pub(super) stop: std::cell::Cell<Option<Rect>>,
}

enum Line {
    Text(String, Style, Prefix),
    Page(std::rc::Rc<dyn crate::markdown::PageRow>),
}

impl Talk {
    pub(super) fn draw(
        &self,
        grid: &mut Grid,
        look: Look,
        area: Rect,
        focused: bool,
        (name, chat): (&str, &Conversation),
        back: u32,
    ) {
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
        let rows = wrap_spans(&chat.draft, f32::from(width - 2), measure);
        let height = rows.len().clamp(1, 6).min(usize::from(area.h - 2)) as u16;
        let field = Rect::new(x, area.bottom() - height - 1, width, height);
        Composer {
            name,
            ended: chat.ended,
            text: &chat.draft,
            anchor: chat.anchor as usize,
            caret: chat.caret as usize,
        }
        .draw(grid, field, focused, look);
        let status = field.y.saturating_sub(2).max(area.y);
        let mut end = end;
        if chat.can_stop {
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
        let mut words = String::new();
        for hint in &chat.status {
            let candidate = if words.is_empty() {
                hint.clone()
            } else {
                format!("{words} · {hint}")
            };
            if !words.is_empty()
                && measure.width(&candidate, cellix_render::Font::default()) > f32::from(end - x)
            {
                break;
            }
            words = candidate;
        }
        if chat.partial_draft {
            words.insert_str(0, "Part of draft  ·  ");
        }
        grid.label(x, status, &words, quiet, end);
        let end = x + width;
        let top = area.y + 1;
        let available = usize::from(status.saturating_sub(top + 1));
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
