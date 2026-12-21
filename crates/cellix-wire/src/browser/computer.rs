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

/// How the page is made to look or behave for a check. Each one is undone by `Reset`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "what", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Emulation {
    Viewport {
        width: u32,
        height: u32,
        /// Device pixel ratio in hundredths: 300 is 3x.
        dpr: u16,
        mobile: bool,
        touch: bool,
    },
    ColorScheme {
        dark: bool,
    },
    ReducedMotion {
        on: bool,
    },
    ForcedColors {
        on: bool,
    },
    Print {
        on: bool,
    },
    /// 1 is normal speed; 4 makes the page's CPU four times slower.
    Cpu {
        rate: u8,
    },
    /// Latency in milliseconds, throughput in bytes a second; `offline` ignores both.
    Network {
        offline: bool,
        latency: u32,
        down: u32,
        up: u32,
    },
    /// Degrees in millionths.
    Geo {
        lat: i32,
        lon: i32,
    },
    Timezone {
        id: String,
    },
    Locale {
        tag: String,
    },
    Reset,
}

impl Emulation {
    fn valid(&self) -> bool {
        match self {
            Self::Viewport {
                width, height, dpr, ..
            } => {
                (1..=10_000).contains(width)
                    && (1..=10_000).contains(height)
                    && (50..=500).contains(dpr)
            }
            Self::Cpu { rate } => (1..=20).contains(rate),
            Self::Network { latency, .. } => *latency <= 60_000,
            Self::Geo { lat, lon } => {
                lat.unsigned_abs() <= 90_000_000 && lon.unsigned_abs() <= 180_000_000
            }
            Self::Timezone { id } => {
                !id.is_empty()
                    && id.len() <= 64
                    && id
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "/_+-".contains(c))
            }
            Self::Locale { tag } => {
                !tag.is_empty()
                    && tag.len() <= 35
                    && tag.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
            }
            _ => true,
        }
    }
}

/// A check of the page as it is now, answered in words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Audit {
    /// Console errors, exceptions, and requests that failed or answered 400 or more.
    Failures,
    /// What sticks out past the width the tab is emulating, layout shifts and load timings.
    Layout,
    /// What axe-core finds wrong for people using assistive technology, with each box.
    Axe,
}

/// What a screenshot covers beyond the visible viewport.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "of", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Capture {
    /// The whole scrollable page.
    Full,
    /// One element, by `@e` reference or selector.
    Element { selector: String },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Input {
    Emulate {
        emulation: Emulation,
    },
    Capture {
        capture: Capture,
    },
    Audit {
        audit: Audit,
    },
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
            Self::Emulate { emulation } => emulation.valid(),
            Self::Capture { capture } => match capture {
                Capture::Full => true,
                Capture::Element { selector } => {
                    !selector.is_empty() && selector.len() <= 1024 && !selector.contains('\0')
                }
            },
            Self::Back | Self::Forward | Self::InteractiveTree | Self::Audit { .. } => true,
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
            Self::Emulate { .. } => "Change how the page is shown for a check",
            Self::Capture { .. } => "Capture the page",
            Self::Audit { .. } => "Check the page",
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_coordinate_at_the_edge_of_the_integers_is_refused_without_overflow() {
        for (lat, lon) in [(i32::MIN, 0), (0, i32::MIN), (i32::MAX, 0), (0, i32::MAX)] {
            let input = Input::Emulate {
                emulation: Emulation::Geo { lat, lon },
            };
            assert!(input.validate().is_err(), "{lat} {lon}");
        }
        let edge = Input::Emulate {
            emulation: Emulation::Geo {
                lat: -90_000_000,
                lon: 180_000_000,
            },
        };
        assert!(edge.validate().is_ok());
    }
}
