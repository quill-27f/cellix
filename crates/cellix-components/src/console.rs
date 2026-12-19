//! Controls for a terminal with a basic monospaced font. The actual
//! program and document text must pass through unchanged.
use cellix_render::{Grid, Icon, Rect, Rgb, Style};

/// Give common actions words where the strip has room for them all, else every one its
/// letter: never some of each, as "C T  W AI L" read (#126). In a narrow split the
/// one-column mark still has space on its left.
pub fn action(icon: Icon, words: bool) -> &'static str {
    let (name, short) = match icon {
        Icon::Comment => ("Notes", "C"),
        Icon::Terminal => ("Term", "T"),
        Icon::Globe => ("Web", "W"),
        Icon::Agents => ("AI", "A"),
        Icon::Layout => ("View", "L"),
        Icon::Panel => ("Panel", "^"),
        _ => return "",
    };
    if words { name } else { short }
}

/// These spans are shared by drawing, tooltips and hit testing.
pub const ACTION_SPANS: [u16; 5] = [6, 5, 4, 3, 5];

/// The spans where the strip has letters, as many columns as the pixel tier's narrow strip:
/// each letter a column in, two columns apart, the last span taking what's left.
pub const LETTER_SPANS: [u16; 5] = [2, 2, 2, 2, 4];

pub fn draw_action(
    grid: &mut Grid,
    (icon, words): (Icon, bool),
    rect: Rect,
    ink: Rgb,
    ground: Style,
    active: bool,
) {
    let style = Style {
        fg: ink,
        bold: active,
        ..ground
    };
    grid.put_str(rect.x + 1, rect.y, action(icon, words), style, rect.right());
}

/// An underline on padding is a row of underscores on many consoles.
pub fn selected(style: Style, accent: Rgb) -> Style {
    Style {
        fg: accent,
        bold: true,
        underline: false,
        ..style
    }
}

/// Private-plane tiles and the single-column stand-ins for painted controls
/// are UI. Leave ordinary cells alone, including text from programs.
pub fn symbol(cell: &cellix_render::Cell) -> &str {
    let s = cell.symbol.as_str();
    if s.is_ascii() {
        return s;
    }
    if let Some(part) = cellix_render::Piece::decode(s) {
        if part.row != 0 || part.column != 0 {
            return " ";
        }
        return match part.icon {
            Icon::Files => "F",
            Icon::Search => "/",
            Icon::Outline => "=",
            Icon::Git => "G",
            Icon::Layers => "#",
            Icon::ListTodo => "T",
            Icon::Compass => "@",
            Icon::Agents => "A",
            _ => "S",
        };
    }
    if !cell.style.painted {
        return s;
    }
    if let Some(step) = cellix_render::spinner::FRAMES
        .iter()
        .position(|&frame| frame == s)
    {
        return ["|", "/", "-", "\\"][step % 4];
    }
    match s {
        "✻" => "C",
        "⬡" => "X",
        "✦" => "G",
        "⎇" => "G",
        "×" | "✗" => "x",
        "⤢" => "^",
        "⤡" => "v",
        "▸" | "›" | "▶" | "➤" | "◨" | "◫" => ">",
        "‹" | "◧" => "<",
        "⌄" | "↓" | "⬓" => "v",
        "↑" => "^",
        "▪" | "•" | "·" => ".",
        "●" | "◉" | "✳" | "■" => "*",
        "◬" => "!",
        "⊞" => "W",
        "☐" | "○" | "◍" => "o",
        "✓" | "☑" => "V",
        "◐" => "-",
        "◎" => "A",
        "◇" | "◆" => "#",
        "▥" | "≣" | "▭" | "▤" => "=",
        "▾" => "v",
        "▌" => "|",
        "▦" => "+",
        "▣" => "I",
        "↖" => "C",
        "↳" => "+",
        "☁" => "~",
        "⧉" => "c",
        "⇄" | "↻" => "r",
        "⇉" => "R",
        "◈" => "@",
        "⌕" => "/",
        "⚙" => "S",
        _ => s,
    }
}
