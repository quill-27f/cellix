//! Only data and bounded input travel to the browser. Coordinates refer to
//! the top-level document's CSS viewport, regardless of image density.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Button {
    #[default]
    Left,
    Right,
    Middle,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Input {
    Click {
        at: [u32; 2],
        button: Button,
        count: u8,
        modifiers: u8,
    },
    Hover {
        at: [u32; 2],
    },
    Drag {
        from: [u32; 2],
        to: [u32; 2],
    },
    Scroll {
        at: [u32; 2],
        dx: i32,
        dy: i32,
    },
    Type {
        text: String,
    },
    Key {
        chord: String,
    },
    Wait {
        millis: u32,
    },
    Zoom {
        from: [u32; 2],
        to: [u32; 2],
    },
    Back,
    Forward,
    InteractiveTree,
}

impl Input {
    pub fn validate(&self) -> Result<(), &'static str> {
        let point = |[x, y]: [u32; 2]| x <= 32768 && y <= 32768;
        let valid = match self {
            Self::Click {
                at,
                count,
                modifiers,
                ..
            } => point(*at) && (1..=3).contains(count) && *modifiers <= 15,
            Self::Hover { at } => point(*at),
            Self::Drag { from, to } => point(*from) && point(*to),
            Self::Scroll { at, dx, dy } => {
                point(*at) && dx.unsigned_abs() <= 100_000 && dy.unsigned_abs() <= 100_000
            }
            Self::Type { text } => text.len() <= 8192 && !text.contains('\0'),
            Self::Key { chord } => {
                !chord.is_empty() && chord.len() <= 64 && !chord.chars().any(char::is_control)
            }
            Self::Wait { millis } => *millis <= 10000,
            Self::Zoom { from, to } => {
                point(*from) && point(*to) && from[0] < to[0] && from[1] < to[1]
            }
            Self::Back | Self::Forward | Self::InteractiveTree => true,
        };
        valid
            .then_some(())
            .ok_or("Invalid browser coordinates, key, text, click options or wait duration")
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Click { .. } => "Click on the page",
            Self::Hover { .. } => "Move the pointer",
            Self::Drag { .. } => "Drag on the page",
            Self::Scroll { .. } => "Scroll",
            Self::Type { .. } => "Type on the page",
            Self::Key { .. } => "Press a key",
            Self::Wait { .. } => "Wait for the page",
            Self::Zoom { .. } => "Capture a region",
            Self::Back => "Go back",
            Self::Forward => "Go forward",
            Self::InteractiveTree => "Read controls",
        }
    }
}

/// DevTools uses the same modifier mask for pointer and keyboard events.
pub fn modifiers<'a>(names: impl IntoIterator<Item = &'a str>) -> Result<u8, &'static str> {
    let mut mask = 0;
    for name in names {
        mask |= match name.to_ascii_lowercase().as_str() {
            "alt" | "option" => 1,
            "ctrl" | "control" => 2,
            "meta" | "cmd" | "command" => 4,
            "shift" => 8,
            _ => return Err("Use cmd, ctrl, shift or alt"),
        };
    }
    Ok(mask)
}
