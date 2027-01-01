//! The call being typed, over its line, as both routes draw it.

use cellix_render::{Bounds, Font, Grid, Measure, Rect, Style};
use cellix_wire::state::Signature;

use crate::palette::raised;
use crate::theme::Theme;
use crate::threads::wrap;

/// As wide as VS Code's, about 900 pixels; longer docs wrap.
const WIDTH: usize = 52;
/// The most lines of what the function does.
const ABOUT: usize = 3;

/// The call being typed, over the line, as VS Code shows it: the signature with the parameter
/// being typed picked out, a rule, what that parameter is, and then what the function does,
/// quieter. The call starts at column `x`, and the caret is on row `y`.
pub fn draw(
    grid: &mut Grid,
    signature: &Signature,
    (x, y): (f32, u16),
    (width, height): (u16, u16),
    (measure, theme): (&dyn Measure, &Theme),
) {
    let active = signature.active.map(|(a, b)| (a as usize, b as usize));
    let room = (width as usize).saturating_sub(4).min(WIDTH);
    let overloads =
        (signature.count > 1).then(|| format!("{} of {}", signature.index + 1, signature.count));
    let label_room = room.saturating_sub(overloads.as_ref().map_or(0, |o| o.len() + 2));
    let label: String = signature.label.chars().take(label_room).collect();
    // What the parameter is: its name, then the server's words about it.
    let mut about: Vec<(String, bool)> = Vec::new();
    let mut parameter = String::new();
    if let Some((start, end)) = active
        && !signature.parameter_doc.is_empty()
    {
        let name: String = signature
            .label
            .chars()
            .skip(start)
            .take(end - start)
            .collect();
        parameter = name.split(':').next().unwrap_or("").trim().to_string();
        let text = format!("{parameter} — {}", signature.parameter_doc);
        let lines = wrap(&text, room as f32, measure);
        about.extend(lines.into_iter().map(|line| (line, true)));
    }
    let mut quiet = if signature.documentation.is_empty() {
        Vec::new()
    } else {
        wrap(&signature.documentation, room as f32, measure)
    };
    quiet.truncate(ABOUT);
    about.extend(quiet.into_iter().map(|line| (line, false)));
    // Measured, since on the pixel tiers text is narrower than its cells.
    let mono = Font {
        mono: true,
        ..Font::default()
    };
    let small = Font {
        size: 85,
        ..Font::default()
    };
    let tag = overloads
        .as_ref()
        .map_or(0.0, |o| measure.width(o, small) + 2.0);
    let widest = about
        .iter()
        .map(|(line, _)| measure.width(line, Font::default()))
        .fold(measure.width(&label, mono) + tag, f32::max);
    let wide = (widest.ceil() as u16 + 2).min(room as u16 + 2);
    let high = 1 + about.len() as u16;
    let left = (x.max(1.0) as u16 - 1).min(width.saturating_sub(wide + 1));
    // Over the line being typed, so it never hides it, or under it near the top.
    let top = if y >= high + 2 {
        y - high - 1
    } else if y + 2 + high < height {
        y + 2
    } else {
        return;
    };
    let panel = Rect::new(left, top, wide, high);
    raised(grid, panel, theme);
    let base = Style {
        fg: theme.text.fg,
        bg: theme.popup,
        ..theme.bar
    };
    // The signature is code, so it's in the code's font.
    let chars: Vec<char> = label.chars().collect();
    let (start, end) = active.unwrap_or((0, 0));
    let runs = [
        (0, start.min(chars.len()), false),
        (start.min(chars.len()), end.min(chars.len()), true),
        (end.min(chars.len()), chars.len(), false),
    ];
    let right = panel.right().saturating_sub(1);
    for (from, to, active) in runs {
        if from >= to {
            continue;
        }
        let text: String = chars[from..to].iter().collect();
        let before: String = chars[..from].iter().collect();
        let x = panel.x + 1 + from as u16;
        let style = Style {
            fg: if active { theme.accent } else { theme.text.fg },
            bold: active,
            underline: active,
            painted: true,
            ..base
        };
        grid.put_str(x, top, &text, style, right);
        let font = cellix_render::Font {
            mono: true,
            bold: active,
            ..cellix_render::Font::default()
        };
        grid.text_run(
            (
                panel.x as f32 + 1.0 + measure.width(&before, mono),
                top as f32,
            ),
            right as f32,
            &text,
            (style.fg, active),
            font,
        );
    }
    if let Some(overloads) = overloads {
        let quiet = Style {
            fg: theme.popup_dim,
            ..base
        };
        grid.label_right(right, top, &overloads, quiet, 85);
    }
    if !about.is_empty() {
        let rule = Bounds::cells(
            panel.x as f32 + 1.0,
            top as f32 + 1.0,
            wide as f32 - 2.0,
            0.0,
        );
        grid.hairline(rule, theme.popup_border);
    }
    for (n, (line, strong)) in about.iter().enumerate() {
        let style = Style {
            fg: if *strong {
                theme.text.fg
            } else {
                theme.popup_dim
            },
            ..base
        };
        let y = top + 1 + n as u16;
        // The parameter's name stands out from what's said about it.
        let rest = (n == 0 && *strong && !parameter.is_empty())
            .then(|| line.strip_prefix(parameter.as_str()))
            .flatten();
        let Some(rest) = rest else {
            grid.label(panel.x + 1, y, line, style, right);
            continue;
        };
        let bold = Style {
            bold: true,
            ..style
        };
        grid.label(panel.x + 1, y, &parameter, bold, right);
        let font = Font {
            bold: true,
            ..Font::default()
        };
        let after = panel.x as f32 + 1.0 + measure.width(&parameter, font);
        let cell = panel.x + 1 + parameter.chars().count() as u16;
        grid.label_at(after, cell, y, rest, style, right, 100);
    }
}
