//! Translate a small browser key vocabulary into DevTools key events.
//! Clipboard, file and browser shortcuts are deliberately not forwarded.
use cellix_wire::browser::computer::modifiers;
use serde_json::{Value, json};

pub(super) fn key(chord: &str) -> Result<Value, String> {
    let words: Vec<_> = chord.split('+').collect();
    let (key, held) = words.split_last().ok_or("Missing key")?;
    let mask = modifiers(held.iter().copied())?;
    let lower = key.to_ascii_lowercase();
    let mut commands = Vec::new();
    if mask & 6 != 0 {
        if lower == "a" && matches!(mask, 2 | 4) {
            commands.push("selectAll");
        } else {
            return Err("Only Select All is available with Cmd or Ctrl".into());
        }
    }
    let (name, code, vk, text) = match lower.as_str() {
        "enter" | "return" => ("Enter", "Enter", 13, "\r"),
        "tab" => ("Tab", "Tab", 9, ""),
        "esc" | "escape" => ("Escape", "Escape", 27, ""),
        "space" => (" ", "Space", 32, " "),
        "backspace" => ("Backspace", "Backspace", 8, ""),
        "delete" => ("Delete", "Delete", 46, ""),
        "up" | "arrowup" => ("ArrowUp", "ArrowUp", 38, ""),
        "down" | "arrowdown" => ("ArrowDown", "ArrowDown", 40, ""),
        "left" | "arrowleft" => ("ArrowLeft", "ArrowLeft", 37, ""),
        "right" | "arrowright" => ("ArrowRight", "ArrowRight", 39, ""),
        "home" => ("Home", "Home", 36, ""),
        "end" => ("End", "End", 35, ""),
        "pageup" => ("PageUp", "PageUp", 33, ""),
        "pagedown" => ("PageDown", "PageDown", 34, ""),
        k if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => {
            let upper = k.to_ascii_uppercase();
            let digit = k.as_bytes()[0].is_ascii_digit();
            let code = format!("{}{upper}", if digit { "Digit" } else { "Key" });
            let label = if mask & 8 != 0 { &upper } else { k };
            return Ok(
                json!({"key":label,"code":code,"windowsVirtualKeyCode":upper.as_bytes()[0],
                "modifiers":mask,"text":if mask&7==0 {label}else{""},"commands":commands}),
            );
        }
        _ => return Err("Use a navigation key, Return, Tab, Escape, letter or number".into()),
    };
    Ok(json!({"key":name,"code":code,"windowsVirtualKeyCode":vk,"modifiers":mask,"text":text}))
}
