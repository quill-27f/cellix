//! The choices and selection shared by a table and its menu.

/// What a cell stands on: light tints that read under black text in a PDF and on a web page.
/// Each is a mix of one of xcolor's own colours with white, and an HTML table writes the same
/// tint, so a cell looks the same in both.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shade {
    Yellow,
    Orange,
    Red,
    Green,
    Blue,
    Violet,
    Grey,
}

impl Shade {
    pub const ALL: [Self; 7] = [
        Self::Yellow,
        Self::Orange,
        Self::Red,
        Self::Green,
        Self::Blue,
        Self::Violet,
        Self::Grey,
    ];

    /// As a menu names it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Yellow => "Yellow",
            Self::Orange => "Orange",
            Self::Red => "Red",
            Self::Green => "Green",
            Self::Blue => "Blue",
            Self::Violet => "Violet",
            Self::Grey => "Grey",
        }
    }

    /// As xcolor writes it: the colour, and how much of it is mixed with white.
    pub fn latex(self) -> &'static str {
        match self {
            Self::Yellow => "yellow!30",
            Self::Orange => "orange!25",
            Self::Red => "red!20",
            Self::Green => "green!20",
            Self::Blue => "blue!15",
            Self::Violet => "violet!20",
            Self::Grey => "gray!20",
        }
    }

    /// The same tint as CSS writes it.
    pub fn css(self) -> &'static str {
        match self {
            Self::Yellow => "#ffffb3",
            Self::Orange => "#ffdfbf",
            Self::Red => "#ffcccc",
            Self::Green => "#ccffcc",
            Self::Blue => "#d9d9ff",
            Self::Violet => "#e6cce6",
            Self::Grey => "#e6e6e6",
        }
    }

    /// The tint, as red, green and blue: what a light page shows.
    pub fn tint(self) -> (u8, u8, u8) {
        hex(self.css()).unwrap_or((255, 255, 255))
    }

    /// The colour itself, deeper than its tint, for a dark page to wash its ground with.
    pub fn hue(self) -> (u8, u8, u8) {
        match self {
            Self::Yellow => (0xd6, 0xb8, 0x2c),
            Self::Orange => (0xe0, 0x8a, 0x3a),
            Self::Red => (0xe0, 0x5a, 0x5a),
            Self::Green => (0x4c, 0xb8, 0x6a),
            Self::Blue => (0x5a, 0x82, 0xe6),
            Self::Violet => (0xa8, 0x6c, 0xd0),
            Self::Grey => (0x9a, 0x9a, 0xa0),
        }
    }

    /// The palette's colour nearest one xcolor names, such as `yellow!30` or `Gray`: by the
    /// colour it starts from. A name the palette has nothing near is grey, since a cell with
    /// any colour should look coloured.
    pub fn from_latex(spec: &str) -> Option<Self> {
        let base = spec.split('!').next().unwrap_or("").trim().to_lowercase();
        Some(match base.as_str() {
            "" | "white" | "none" => return None,
            "yellow" | "goldenrod" | "dandelion" | "lemonchiffon" => Self::Yellow,
            "orange" | "brown" | "apricot" | "peach" | "melon" | "bittersweet" => Self::Orange,
            "red" | "pink" | "salmon" | "rose" | "carnationpink" | "brickred" => Self::Red,
            "green" | "lime" | "olive" | "teal" | "limegreen" | "forestgreen" | "seagreen"
            | "junglegreen" | "emerald" | "pinegreen" | "yellowgreen" => Self::Green,
            "blue" | "cyan" | "skyblue" | "cornflowerblue" | "processblue" | "navyblue"
            | "royalblue" | "cerulean" | "aquamarine" | "turquoise" | "periwinkle" => Self::Blue,
            "violet" | "purple" | "magenta" | "lavender" | "orchid" | "plum" | "thistle"
            | "mulberry" | "fuchsia" | "rhodamine" => Self::Violet,
            _ => Self::Grey,
        })
    }

    /// The palette's colour nearest a CSS colour: a hex, `rgb(…)` or a name.
    pub fn from_css(value: &str) -> Option<Self> {
        let value = value.trim().trim_end_matches("!important").trim();
        let value = value.to_lowercase();
        if let Some(shade) = Self::ALL.iter().find(|s| s.css() == value) {
            return Some(*shade);
        }
        if let Some(rgb) = hex(&value) {
            return nearest(rgb);
        }
        if let Some(inner) = value
            .strip_prefix("rgb(")
            .or_else(|| value.strip_prefix("rgba("))
        {
            let parts: Vec<u8> = inner
                .trim_end_matches(')')
                .split(',')
                .take(3)
                .filter_map(|p| p.trim().parse().ok())
                .collect();
            if let [r, g, b] = parts[..] {
                return nearest((r, g, b));
            }
            return None;
        }
        Some(match value.as_str() {
            "" | "none" | "transparent" | "white" | "inherit" | "initial" => return None,
            "yellow"
            | "lightyellow"
            | "lemonchiffon"
            | "khaki"
            | "gold"
            | "cornsilk"
            | "lightgoldenrodyellow"
            | "palegoldenrod" => Self::Yellow,
            "orange" | "peachpuff" | "moccasin" | "bisque" | "navajowhite" | "wheat"
            | "papayawhip" | "blanchedalmond" | "antiquewhite" | "linen" => Self::Orange,
            "red" | "pink" | "lightpink" | "mistyrose" | "salmon" | "lightsalmon"
            | "lightcoral" | "seashell" => Self::Red,
            "green" | "lightgreen" | "palegreen" | "honeydew" | "lime" | "mintcream"
            | "aquamarine" => Self::Green,
            "blue" | "lightblue" | "aliceblue" | "lightcyan" | "azure" | "skyblue"
            | "lightskyblue" | "powderblue" | "cyan" | "lightsteelblue" => Self::Blue,
            "violet" | "purple" | "lavender" | "thistle" | "plum" | "orchid" | "magenta"
            | "lavenderblush" => Self::Violet,
            _ => Self::Grey,
        })
    }
}

/// `#rgb` or `#rrggbb`.
fn hex(value: &str) -> Option<(u8, u8, u8)> {
    let digits = value.strip_prefix('#')?;
    let wide: String = match digits.len() {
        3 => digits.chars().flat_map(|c| [c, c]).collect(),
        6 => digits.to_string(),
        _ => return None,
    };
    let channel = |at: usize| u8::from_str_radix(wide.get(at..at + 2)?, 16).ok();
    Some((channel(0)?, channel(2)?, channel(4)?))
}

/// The palette's colour of the hue nearest a colour; white is none.
fn nearest((r, g, b): (u8, u8, u8)) -> Option<Shade> {
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    if least >= 250 {
        return None;
    }
    if most - least < 24 {
        return Some(Shade::Grey);
    }
    let (r, g, b) = (f32::from(r), f32::from(g), f32::from(b));
    let (most, spread) = (f32::from(most), f32::from(most - least));
    let hue = if most == r {
        60.0 * ((g - b) / spread)
    } else if most == g {
        60.0 * ((b - r) / spread) + 120.0
    } else {
        60.0 * ((r - g) / spread) + 240.0
    };
    let hue = hue.rem_euclid(360.0);
    Some(match hue {
        h if !(15.0..330.0).contains(&h) => Shade::Red,
        h if h < 45.0 => Shade::Orange,
        h if h < 70.0 => Shade::Yellow,
        h if h < 170.0 => Shade::Green,
        h if h < 260.0 => Shade::Blue,
        _ => Shade::Violet,
    })
}

/// Something done to the cells of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellEdit {
    Merge,
    Split,
    Shade(Option<Shade>),
}

/// What a table is written as, for merging and colouring its cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellForm {
    Tex,
    Html,
    /// A Markdown table, which can't merge or colour cells until it's an HTML table.
    Markdown,
}

/// The cells a selection takes in a table, from one place to another, each a row and a column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellBlock {
    pub form: CellForm,
    pub from: (usize, usize),
    pub to: (usize, usize),
    /// How many cells it takes.
    pub cells: usize,
    /// Whether any of them is merged.
    pub merged: bool,
}
