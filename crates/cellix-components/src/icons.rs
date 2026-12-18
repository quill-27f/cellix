//! Which icon stands for what, so every client picks the same one.

use cellix_render::Icon;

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
