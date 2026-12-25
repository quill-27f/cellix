//! Which icon stands for what, so every client picks the same one.

use cellix_render::{Bounds, Grid, Icon, Paint, Rect, Rgb, Style};

use crate::theme::Theme;

/// A file's icon: a mark of its own for the kinds met most, and a page for the rest.
pub fn file_icon(name: &str) -> Icon {
    let lower = name.to_lowercase();
    if lower.starts_with(".git") {
        return Icon::FileGit;
    }
    if lower.starts_with(".env") {
        return Icon::FileConfig;
    }
    // Cargo's two are Rust's, as an icon theme has them.
    if lower == "cargo.toml" || lower == "cargo.lock" {
        return Icon::FileRust;
    }
    if !lower.contains('.') {
        return Icon::File;
    }
    match lower.rsplit('.').next().unwrap_or("") {
        "rs" => Icon::FileRust,
        "py" | "pyi" => Icon::FilePython,
        "md" | "markdown" | "mdx" => Icon::FileMarkdown,
        "json" | "jsonc" => Icon::FileJson,
        "toml" | "ini" | "cfg" | "conf" | "yml" | "yaml" | "lock" => Icon::FileConfig,
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "go" | "sh" | "bash" | "zsh" | "html" | "htm"
        | "css" | "scss" | "c" | "h" | "cpp" | "cc" | "hpp" | "java" | "rb" | "sql" | "tf"
        | "tfvars" | "hcl" | "swift" | "kt" | "lua" => Icon::FileCode,
        _ => Icon::File,
    }
}

/// A file's colour, standing in for the logo a full icon theme would draw.
pub fn file_color(name: &str) -> Rgb {
    let lower = name.to_lowercase();
    if lower == "cargo.toml" || lower == "cargo.lock" {
        return Rgb(235, 140, 90);
    }
    if lower.starts_with(".env") {
        return Rgb(235, 200, 90);
    }
    if lower.starts_with("dockerfile") {
        return Rgb(90, 170, 235);
    }
    if lower.starts_with("license") {
        return Rgb(220, 190, 110);
    }
    match lower.rsplit('.').next().unwrap_or("") {
        "rs" => Rgb(235, 140, 90),
        "md" | "markdown" | "mdx" => Rgb(100, 170, 240),
        "json" | "jsonc" => Rgb(235, 200, 90),
        "toml" | "ini" | "cfg" | "conf" => Rgb(170, 170, 190),
        "yml" | "yaml" => Rgb(225, 110, 130),
        "tf" | "tfvars" | "hcl" => Rgb(165, 140, 235),
        "py" => Rgb(90, 165, 225),
        "ts" | "tsx" => Rgb(80, 150, 235),
        "js" | "jsx" | "mjs" => Rgb(240, 215, 100),
        "go" => Rgb(90, 200, 225),
        "sh" | "bash" | "zsh" => Rgb(140, 205, 110),
        "html" | "htm" => Rgb(235, 120, 80),
        "css" | "scss" => Rgb(110, 150, 240),
        "c" | "h" | "cpp" | "cc" | "hpp" => Rgb(110, 160, 220),
        "java" => Rgb(225, 120, 90),
        "rb" => Rgb(225, 90, 90),
        "sql" => Rgb(235, 180, 110),
        "lock" => Rgb(135, 135, 155),
        "gitignore" | "dockerignore" => Rgb(235, 130, 110),
        _ => Rgb(150, 150, 172),
    }
}

/// The letter an icon is drawn as where there are no pictures.
pub fn fallback(icon: Icon) -> &'static str {
    match icon {
        Icon::Code => "`",
        Icon::Link => "@",
        Icon::ListBullet => "•",
        Icon::ListNumber => "1",
        Icon::ListTask => "☐",
        Icon::ListTodo => "☐",
        Icon::Quote => "▌",
        Icon::Sigma => "Σ",
        Icon::Table => "▦",
        Icon::Diagram => "D",
        Icon::Track => "T",
        Icon::PlayAll => "A",
        Icon::Stop => "X",
        Icon::Restart => "R",
        Icon::AddCell => "+",
        Icon::AddText => "T",
        Icon::Layout => "▥",
        Icon::MarkApproval => "◉",
        Icon::MarkQuestion => "?",
        Icon::MarkFailed => "✗",
        Icon::MarkDone => "✓",
        Icon::Ports => "⏚",
        Icon::Gauge => "◔",
        Icon::Picture => "▣",
        Icon::Rule => "─",
        Icon::Comment => "◆",
        Icon::Export => "↓",
        Icon::More => "…",
        Icon::Cite => "[",
        Icon::Play => "▶",
        Icon::Terminal => ">",
        Icon::Git => "⎇",
        Icon::AgentClaude => "✻",
        Icon::AgentCodex => "⬡",
        Icon::AgentGemini => "✦",
        // An agent with no mark of its own is its initial, as its square has it cut out; any
        // other program's letter is its own name's, put there where it's drawn.
        Icon::AgentOpenCode => "O",
        Icon::AgentCopilot => "C",
        Icon::AgentKiro => "K",
        Icon::Log => "≣",
        Icon::AgentCursor => "↖",
        Icon::Program => "■",
        Icon::Diff => "±",
        Icon::Replace => "⇄",
        Icon::ArrowUp => "↑",
        Icon::ArrowDown => "↓",
        Icon::Maximize => "⤢",
        Icon::Minimize => "⤡",
        Icon::Close => "×",
        Icon::HidePane => "◨",
        Icon::HidePaneLeft => "◧",
        Icon::ShowPaneLeft => "◫",

        Icon::ShowPane => "◫",
        Icon::HideSidebar => "◧",
        Icon::ShowSidebar => "◫",
        Icon::HidePanel => "⬓",
        Icon::ReplaceAll => "⇉",
        Icon::ChevronRight => "›",
        Icon::ChevronLeft => "‹",
        Icon::ChevronDown => "⌄",
        Icon::Globe => "◍",
        Icon::Cloud => "☁",
        Icon::Send => "➤",
        Icon::Copy => "⧉",
        Icon::Harness => "◇",
        Icon::Radio => "○",
        Icon::RadioOn => "●",
        Icon::Agents => "◎",
        Icon::Panel => "▭",
        Icon::Bell => "◬",
        Icon::Settings => "⚙",
        Icon::Layers => "#",
        Icon::Question => "?",
        Icon::CircleCheck | Icon::Check => "✓",
        Icon::CircleX => "✗",
        Icon::FolderFilled => "▸",
        Icon::File
        | Icon::FileRust
        | Icon::FilePython
        | Icon::FileMarkdown
        | Icon::FileGit
        | Icon::FileJson
        | Icon::FileConfig
        | Icon::FileCode => "▪",
        _ => "?",
    }
}

/// A folder's colour, for the names that mean something, as VS Code's icon themes do.
pub fn folder_color(name: &str) -> Rgb {
    match name {
        "src" | "lib" | "app" | "crates" | "packages" => Rgb(120, 170, 240),
        "test" | "tests" | "spec" | "__tests__" => Rgb(120, 200, 150),
        "docs" | "doc" => Rgb(110, 190, 220),
        ".github" | ".git" | ".gitlab" => Rgb(235, 130, 110),
        ".claude" | ".codex" | ".cursor" => Rgb(230, 150, 110),
        "target" | "dist" | "build" | "out" | "node_modules" | ".venv" => Rgb(135, 135, 155),
        "scripts" | "harness" | "bin" | "tools" => Rgb(170, 200, 110),
        "terraform" | "infra" | "deploy" | "k8s" => Rgb(165, 140, 235),
        "assets" | "public" | "static" | "images" => Rgb(230, 190, 100),
        _ => Rgb(143, 168, 205),
    }
}

/// Cellix's own mark for a program in the side pane, by what the pane calls it. One meaning
/// each: an agent with no mark of its own is a filled square with its initial, a shell and a
/// task are a prompt, and nothing is a hollow square, which read as a box to tick.
pub fn program_icon(name: &str, shell: bool, browser: bool) -> Icon {
    match name {
        _ if shell => Icon::Terminal,
        _ if browser => Icon::Globe,
        "Claude Code" => Icon::AgentClaude,
        "Codex" => Icon::AgentCodex,
        "Gemini CLI" | "Gemini" => Icon::AgentGemini,
        "OpenCode" => Icon::AgentOpenCode,
        "Copilot CLI" | "Copilot" => Icon::AgentCopilot,
        "Cursor CLI" | "Cursor" => Icon::AgentCursor,
        "Kiro CLI" | "Kiro" => Icon::AgentKiro,
        // Any agent that speaks the Agent Client Protocol, as a kind: a link, what it is.
        "ACP agent" => Icon::Link,
        _ => Icon::Program,
    }
}

/// A program's mark as a tab draws it: its icon, its colour, and the initial any other
/// program has on its square.
pub type ProgramMark = (Icon, Rgb, Option<char>);

/// The colour a program's mark is drawn in: Claude Code's warm clay, Gemini CLI's blue, Kiro
/// CLI's violet, a shell's and any other program's in the quieter text colour, Codex's in the
/// text's own.
pub fn icon_colour(icon: Icon, theme: &Theme) -> Rgb {
    match icon {
        Icon::AgentClaude => theme.claude_mark(),
        Icon::AgentGemini => theme.gemini_mark(),
        Icon::AgentKiro => theme.kiro_mark(),
        Icon::AgentCodex => theme.text.fg,
        _ => theme.tab.fg,
    }
}

/// The letter any other program has on its square: the first of its name, as a capital.
pub fn initial(icon: Icon, name: &str) -> Option<char> {
    let first = name.chars().find(|c| c.is_alphanumeric());
    (icon == Icon::Program)
        .then_some(first)
        .flatten()
        .map(|c| c.to_uppercase().next().unwrap_or(c))
}

/// A program's own mark, or a square with its initial cut out in the colour behind it.
pub fn paint_program_mark(
    grid: &mut Grid,
    bounds: Bounds,
    (icon, color, letter): ProgramMark,
    ground: Rgb,
) {
    grid.paint.push(match letter {
        Some(letter) => Paint::Monogram {
            bounds,
            color,
            letter,
            ground,
        },
        None => Paint::Icon {
            bounds,
            icon,
            color,
        },
    });
}

/// One icon in the middle of `cell`, `side` rows tall, with its letter on the cell tier.
pub fn draw_icon(grid: &mut Grid, (icon, side): (Icon, f32), cell: Rect, color: Rgb, style: Style) {
    let middle = cell.x as f32 + cell.w as f32 / 2.0;
    // A square in pixels: a cell is about twice as tall as it's wide.
    let across = side * 2.0;
    let top = cell.y as f32 + (cell.h as f32 - side) / 2.0;
    grid.paint.push(Paint::Icon {
        bounds: Bounds::cells(middle - across / 2.0, top, across, side),
        icon,
        color,
    });
    let shown = Style {
        fg: color,
        painted: true,
        ..style
    };
    grid.put_str(cell.x + 1, cell.y, fallback(icon), shown, cell.right());
}
