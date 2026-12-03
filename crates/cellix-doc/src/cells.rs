//! Tables whose cells merge and stand on colours: LaTeX's `tabular`, `tabular*` and
//! `tabularx`, and an HTML table written a row to a line, as Cellix writes one. Both read into
//! one grid, where a merge, a split or a colour is made, and are written back in their own
//! words. A LaTeX row nothing changed is written again exactly as it was.
//!
//! LaTeX keeps a cell under a `\multirow` as an empty cell of its own row; HTML leaves it out.
//! The grid keeps neither: a merged cell is one cell that takes several rows and columns.

use pulldown_cmark::{Options, Parser, html as markdown_html};

use crate::table::{Align, Edit};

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

/// A cell of the grid, which may take several rows and columns from its top left.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub row: usize,
    pub column: usize,
    pub rows: usize,
    pub columns: usize,
    pub text: String,
    pub shade: Option<Shade>,
    /// Its own alignment, where it has one: `l`, `c` or `r`.
    pub align: Option<char>,
    /// LaTeX's `\multicolumn` alignment as written, such as `c|`.
    pub spec: Option<String>,
    pub header: bool,
    /// As written, while nothing about it has changed.
    pub raw: Option<String>,
    /// An HTML cell's attributes Cellix doesn't read, kept as they were.
    pub extra: String,
}

impl Cell {
    fn blank(row: usize, column: usize, header: bool) -> Self {
        Self {
            row,
            column,
            rows: 1,
            columns: 1,
            header,
            raw: Some(String::new()),
            ..Self::default()
        }
    }

    fn covers(&self, row: usize, column: usize) -> bool {
        (self.row..self.row + self.rows).contains(&row)
            && (self.column..self.column + self.columns).contains(&column)
    }

    fn meets(&self, area: Area) -> bool {
        self.row <= area.bottom
            && area.top < self.row + self.rows
            && self.column <= area.right
            && area.left < self.column + self.columns
    }

    /// Whether it takes more than one place.
    pub fn merged(&self) -> bool {
        self.rows > 1 || self.columns > 1
    }
}

/// Rows and columns from one corner to the other, both included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub top: usize,
    pub left: usize,
    pub bottom: usize,
    pub right: usize,
}

impl Area {
    /// The area between two places, in either order.
    pub fn between(a: (usize, usize), b: (usize, usize)) -> Self {
        Self {
            top: a.0.min(b.0),
            left: a.1.min(b.1),
            bottom: a.0.max(b.0),
            right: a.1.max(b.1),
        }
    }
}

/// A table as rows and columns of places, each held by one cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    pub rows: usize,
    pub columns: usize,
    pub cells: Vec<Cell>,
    /// A LaTeX row's `\rowcolor`.
    pub row_shades: Vec<Option<Shade>>,
    /// Rows changed since the table was read, which LaTeX writes afresh.
    pub dirty: Vec<bool>,
}

impl Grid {
    fn new(rows: usize, columns: usize, cells: Vec<Cell>) -> Self {
        let mut grid = Self {
            rows,
            columns,
            cells,
            row_shades: vec![None; rows],
            dirty: vec![false; rows],
        };
        grid.fill();
        grid
    }

    /// The cell that holds a place.
    pub fn owner(&self, row: usize, column: usize) -> Option<usize> {
        self.cells.iter().position(|c| c.covers(row, column))
    }

    /// The cell that holds a place, itself.
    pub fn cell(&self, row: usize, column: usize) -> Option<&Cell> {
        self.owner(row, column).map(|index| &self.cells[index])
    }

    fn touch(&mut self, from: usize, to: usize) {
        for row in from..=to.min(self.rows.saturating_sub(1)) {
            if let Some(dirty) = self.dirty.get_mut(row) {
                *dirty = true;
            }
        }
    }

    /// Every place without a cell gets an empty one, and cells go in reading order.
    fn fill(&mut self) {
        for row in 0..self.rows {
            let header = self.cells.iter().any(|c| c.row == row && c.header);
            for column in 0..self.columns {
                if self.owner(row, column).is_none() {
                    self.cells.push(Cell::blank(row, column, header));
                }
            }
        }
        self.cells.sort_by_key(|c| (c.row, c.column));
    }

    /// The area grown until no cell is part in and part out of it, as a sheet merges.
    pub fn grown(&self, mut area: Area) -> Area {
        area.bottom = area.bottom.min(self.rows.saturating_sub(1));
        area.right = area.right.min(self.columns.saturating_sub(1));
        loop {
            let before = area;
            for cell in self.cells.iter().filter(|c| c.meets(before)) {
                area.top = area.top.min(cell.row);
                area.left = area.left.min(cell.column);
                area.bottom = area.bottom.max(cell.row + cell.rows - 1);
                area.right = area.right.max(cell.column + cell.columns - 1);
            }
            if area == before {
                return area;
            }
        }
    }

    /// How many cells an area holds, whole or in part.
    pub fn count(&self, area: Area) -> usize {
        self.cells.iter().filter(|c| c.meets(area)).count()
    }

    /// Makes one cell of all those in an area, with their words in reading order. None when
    /// there's only one.
    pub fn merge(&mut self, area: Area) -> Option<Area> {
        let area = self.grown(area);
        if self.count(area) < 2 {
            return None;
        }
        let taken: Vec<Cell> = self
            .cells
            .iter()
            .filter(|c| c.meets(area))
            .cloned()
            .collect();
        self.cells.retain(|c| !c.meets(area));
        let first = &taken[0];
        let words: Vec<&str> = taken
            .iter()
            .map(|c| c.text.trim())
            .filter(|t| !t.is_empty())
            .collect();
        self.cells.push(Cell {
            row: area.top,
            column: area.left,
            rows: area.bottom - area.top + 1,
            columns: area.right - area.left + 1,
            text: words.join(" "),
            shade: taken.iter().find_map(|c| c.shade),
            // Across columns, centred unless it said otherwise, as LaTeX's merge is written.
            align: first.align.or((area.right > area.left).then_some('c')),
            spec: None,
            header: first.header,
            raw: None,
            extra: first.extra.clone(),
        });
        self.cells.sort_by_key(|c| (c.row, c.column));
        self.touch(area.top, area.bottom);
        Some(area)
    }

    /// Makes a merged cell the places it took again, its words in the first. False for a
    /// cell that isn't merged.
    pub fn split(&mut self, row: usize, column: usize) -> bool {
        let Some(index) = self.owner(row, column) else {
            return false;
        };
        let cell = self.cells.remove(index);
        if !cell.merged() {
            self.cells.insert(index, cell);
            return false;
        }
        for r in cell.row..cell.row + cell.rows {
            for c in cell.column..cell.column + cell.columns {
                let first = r == cell.row && c == cell.column;
                self.cells.push(Cell {
                    row: r,
                    column: c,
                    rows: 1,
                    columns: 1,
                    text: if first {
                        cell.text.clone()
                    } else {
                        String::new()
                    },
                    shade: cell.shade,
                    align: cell.align,
                    header: cell.header,
                    extra: if first {
                        cell.extra.clone()
                    } else {
                        String::new()
                    },
                    ..Cell::default()
                });
            }
        }
        self.cells.sort_by_key(|c| (c.row, c.column));
        self.touch(cell.row, cell.row + cell.rows - 1);
        true
    }

    /// Colours the cells of an area, or takes their colour away. Whole rows, where `rows`
    /// says LaTeX colours rows, take the colour as the row's.
    pub fn shade(&mut self, area: Area, shade: Option<Shade>, rows: bool) {
        let area = self.grown(area);
        let whole = rows && area.left == 0 && area.right + 1 >= self.columns;
        for row in area.top..=area.bottom {
            if whole {
                self.row_shades[row] = shade;
            } else if shade.is_none() {
                // A row's colour under a cell whose colour goes would still show.
                self.row_shades[row] = self.row_shades[row].filter(|_| self.columns > 1);
            }
        }
        for cell in self.cells.iter_mut().filter(|c| c.meets(area)) {
            let inside = cell.row >= area.top && cell.row + cell.rows - 1 <= area.bottom;
            cell.shade = if whole && inside { None } else { shade };
            cell.raw = None;
        }
        // Taking colour from part of a row leaves the row's colour on the rest, cell by cell.
        if shade.is_none() && !whole {
            for row in area.top..=area.bottom {
                let Some(colour) = self.row_shades[row].take() else {
                    continue;
                };
                for cell in self.cells.iter_mut().filter(|c| c.row == row) {
                    if !cell.meets(area) && cell.shade.is_none() {
                        cell.shade = Some(colour);
                        cell.raw = None;
                    }
                }
            }
        }
        self.touch(area.top, area.bottom);
    }

    pub fn insert_row(&mut self, at: usize) {
        for cell in &mut self.cells {
            if cell.row >= at {
                cell.row += 1;
            } else if cell.row + cell.rows > at {
                cell.rows += 1;
            }
        }
        self.rows += 1;
        self.row_shades.insert(at, None);
        self.dirty.insert(at, true);
        self.fill();
    }

    /// False for the only row.
    pub fn delete_row(&mut self, row: usize) -> bool {
        if self.rows <= 1 {
            return false;
        }
        self.cells.retain(|c| !(c.row == row && c.rows == 1));
        for cell in &mut self.cells {
            if cell.row > row {
                cell.row -= 1;
            } else if cell.row + cell.rows > row {
                cell.rows -= 1;
            }
        }
        self.rows -= 1;
        self.row_shades.remove(row);
        self.dirty.remove(row);
        self.fill();
        true
    }

    pub fn insert_column(&mut self, at: usize) {
        for cell in &mut self.cells {
            if cell.column >= at {
                cell.column += 1;
            } else if cell.column + cell.columns > at {
                cell.columns += 1;
            }
        }
        self.columns += 1;
        self.fill();
        self.touch(0, self.rows);
    }

    /// False for the only column.
    pub fn delete_column(&mut self, column: usize) -> bool {
        if self.columns <= 1 {
            return false;
        }
        self.cells
            .retain(|c| !(c.column == column && c.columns == 1));
        for cell in &mut self.cells {
            if cell.column > column {
                cell.column -= 1;
            } else if cell.column + cell.columns > column {
                cell.columns -= 1;
            }
        }
        self.columns -= 1;
        self.fill();
        self.touch(0, self.rows);
        true
    }

    /// Sets how the cells of a column stand in it.
    pub fn align(&mut self, column: usize, align: Option<char>) {
        for cell in self.cells.iter_mut().filter(|c| c.column == column) {
            cell.align = align;
            cell.raw = None;
        }
        self.touch(0, self.rows);
    }
}

/// A cell as the page lays it out: where its words are in the table's text, and the places
/// it takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Its words, in chars from the start of the table's text.
    pub start: usize,
    pub end: usize,
    pub column: usize,
    pub columns: usize,
    pub align: Option<char>,
}

/// One row of a table as the page lays it out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// Which line of the table's text it's on, from zero.
    pub line: usize,
    pub cells: Vec<Source>,
    /// What each column of the row stands on.
    pub shades: Vec<Option<Shade>>,
    /// Columns a cell from the row above runs on into, with no line between.
    pub joined: Vec<bool>,
    /// For each line between two columns, from the first column's right: whether it's drawn,
    /// which it isn't inside a merged cell.
    pub bars: Vec<bool>,
    pub header: bool,
}

/// What a table is written in.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Form {
    Tex(Tex),
    Html(Html),
}

/// A table read from its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    pub grid: Grid,
    /// Its rows as the page lays them out.
    pub lines: Vec<Line>,
    /// Where each line of its text starts, in chars.
    starts: Vec<usize>,
    form: Form,
}

/// Something done to the cells of a table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellEdit {
    Merge,
    Split,
    Shade(Option<Shade>),
}

impl Table {
    /// A LaTeX `tabular` from its `\begin` line to its `\end` line.
    pub fn tex(text: &str) -> Option<Self> {
        let tex = Tex::read(text)?;
        let grid = tex.grid();
        Some(Self::laid_out(text, grid, Form::Tex(tex)))
    }

    /// An HTML table from its `<table>` line to its `</table>` line.
    pub fn html(text: &str) -> Option<Self> {
        let html = Html::read(text)?;
        let grid = html.grid.clone();
        Some(Self::laid_out(text, grid, Form::Html(html)))
    }

    /// A Markdown table, as the HTML table it becomes.
    pub fn from_markdown(text: &str) -> Option<Self> {
        let html = Html::from_markdown(text)?;
        let grid = html.grid.clone();
        let mut table = Self::laid_out("", grid, Form::Html(html));
        table.grid.touch(0, table.grid.rows);
        Some(table)
    }

    fn laid_out(text: &str, grid: Grid, form: Form) -> Self {
        let mut starts = Vec::new();
        let mut at = 0;
        for line in text.split('\n') {
            starts.push(at);
            at += line.chars().count() + 1;
        }
        let sources: Vec<(usize, Vec<Source>)> = match &form {
            Form::Tex(tex) => tex.sources(&starts),
            Form::Html(html) => html.sources(&starts),
        };
        let lines = sources
            .into_iter()
            .enumerate()
            .map(|(row, (line, cells))| lay_row(&grid, row, line, cells))
            .collect();
        Self {
            grid,
            lines,
            starts,
            form,
        }
    }

    /// How each column of a LaTeX table aligns, as its preamble says.
    pub fn aligns(&self) -> Vec<char> {
        match &self.form {
            Form::Tex(tex) => tex.columns.iter().map(|c| c.align).collect(),
            Form::Html(_) => Vec::new(),
        }
    }

    pub fn is_tex(&self) -> bool {
        matches!(self.form, Form::Tex(_))
    }

    /// The row and column of the place a position of the table's text is in: of the cell
    /// it's in, or the nearest before it on its row.
    pub fn locate(&self, pos: usize) -> Option<(usize, usize)> {
        let line = self.starts.iter().rposition(|start| *start <= pos)?;
        let row = self.lines.iter().position(|l| l.line == line)?;
        let cells = &self.lines[row].cells;
        let cell = cells
            .iter()
            .rposition(|c| c.start <= pos)
            .or((!cells.is_empty()).then_some(0))?;
        Some((row, cells[cell].column))
    }

    /// Where the words of the cell holding a place start.
    pub fn cell_start(&self, row: usize, column: usize) -> Option<usize> {
        let anchor = self.grid.cell(row, column)?;
        // A LaTeX cell merged down has an empty cell in each of its rows, and its words in
        // one of them: its first, or coloured, its last.
        let rows = self.lines.iter().skip(anchor.row).take(anchor.rows);
        let held: Vec<&Source> = rows
            .filter_map(|line| line.cells.iter().find(|c| c.column == anchor.column))
            .collect();
        let found = held.iter().find(|c| c.end > c.start).or(held.first());
        found.map(|c| c.start)
    }

    /// Writes the table out again, as it now stands.
    pub fn print(&self) -> String {
        match &self.form {
            Form::Tex(tex) => tex.print(&self.grid),
            Form::Html(html) => html.print(&self.grid),
        }
    }

    /// Merges, splits or colours the cells between two places, and returns the table's new
    /// text and where the caret goes in it. None when there's nothing to do.
    pub fn apply(
        &mut self,
        edit: CellEdit,
        a: (usize, usize),
        b: (usize, usize),
    ) -> Option<(String, usize)> {
        let area = Area::between(a, b);
        let area = self.grid.grown(area);
        match edit {
            CellEdit::Merge => {
                self.grid.merge(area)?;
            }
            CellEdit::Split => {
                let mut any = false;
                for row in area.top..=area.bottom {
                    for column in area.left..=area.right {
                        any |= self.grid.split(row, column);
                    }
                }
                if !any {
                    return None;
                }
            }
            CellEdit::Shade(shade) => self.grid.shade(area, shade, self.is_tex()),
        }
        self.finish((area.top, area.left))
    }

    /// Changes rows and columns as a Markdown table's menu does, from the cell at a place.
    /// None for the text when the table goes.
    pub fn edit(&mut self, edit: Edit, (row, column): (usize, usize)) -> Option<(String, usize)> {
        let anchor = self.grid.cell(row, column)?.clone();
        let header = self.grid.cells.iter().any(|c| c.row == 0 && c.header);
        let target = match edit {
            Edit::RowAbove => {
                // A table keeps its header first, so a row above it goes under it.
                let at = if anchor.row == 0 && header {
                    1
                } else {
                    anchor.row
                };
                self.grid.insert_row(at);
                (at, column)
            }
            Edit::RowBelow => {
                let at = anchor.row + anchor.rows;
                self.grid.insert_row(at);
                (at, column)
            }
            Edit::ColumnLeft => {
                self.grid.insert_column(anchor.column);
                (row, anchor.column)
            }
            Edit::ColumnRight => {
                let at = anchor.column + anchor.columns;
                self.grid.insert_column(at);
                (row, at)
            }
            Edit::DeleteRow => {
                if !self.grid.delete_row(row) {
                    return None;
                }
                (row.min(self.grid.rows - 1), column)
            }
            Edit::DeleteColumn => {
                if !self.grid.delete_column(column) {
                    return None;
                }
                (row, column.min(self.grid.columns - 1))
            }
            Edit::Align(align) => {
                let letter = match align {
                    Align::Left => Some('l'),
                    Align::Centre => Some('c'),
                    Align::Right => Some('r'),
                    Align::Default => None,
                };
                self.grid.align(anchor.column, letter);
                (row, column)
            }
            Edit::Delete => return None,
        };
        self.finish(target)
    }

    fn finish(&self, (row, column): (usize, usize)) -> Option<(String, usize)> {
        let text = self.print();
        let again = match &self.form {
            Form::Tex(_) => Self::tex(&text),
            Form::Html(_) => Self::html(&text),
        };
        let at = again.and_then(|t| t.cell_start(row, column)).unwrap_or(0);
        Some((text, at))
    }
}

/// A row of the page from the grid: what each column stands on, which cells run on from
/// above, and which lines between columns show.
fn lay_row(grid: &Grid, row: usize, line: usize, cells: Vec<Source>) -> Line {
    let owner = |column: usize| grid.owner(row, column);
    let shades = (0..grid.columns)
        .map(|column| {
            let own = owner(column).and_then(|i| grid.cells[i].shade);
            own.or(grid.row_shades.get(row).copied().flatten())
        })
        .collect();
    let joined = (0..grid.columns)
        .map(|column| owner(column).is_some_and(|i| grid.cells[i].row < row))
        .collect();
    let bars = (1..grid.columns)
        .map(|column| owner(column - 1) != owner(column) || owner(column).is_none())
        .collect();
    let header = grid.cells.iter().any(|c| c.row == row && c.header);
    Line {
        line,
        cells,
        shades,
        joined,
        bars,
        header,
    }
}

/// The char index of the brace closing the one at `open`.
fn matching(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0;
    let mut i = open;
    while i < chars.len() {
        match chars[i] {
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn skip_spaces(chars: &[char], mut at: usize) -> usize {
    while chars.get(at).is_some_and(|c| c.is_whitespace()) {
        at += 1;
    }
    at
}

/// A brace group at `at`, after any spaces: its inside's start and its closing brace.
fn group(chars: &[char], at: usize) -> Option<(usize, usize)> {
    let at = skip_spaces(chars, at);
    if chars.get(at) != Some(&'{') {
        return None;
    }
    Some((at + 1, matching(chars, at)?))
}

/// Past an optional `[...]` at `at`, after any spaces; `at` itself if there's none.
fn optional(chars: &[char], at: usize) -> usize {
    let spaced = skip_spaces(chars, at);
    if chars.get(spaced) != Some(&'[') {
        return at;
    }
    chars[spaced..]
        .iter()
        .position(|c| *c == ']')
        .map_or(at, |end| spaced + end + 1)
}

/// Whether a command starts at `at`: its name, and not a longer one.
fn command(chars: &[char], at: usize, name: &str) -> Option<usize> {
    let wanted: Vec<char> = name.chars().collect();
    if chars.get(at) != Some(&'\\') || !chars[at + 1..].starts_with(&wanted) {
        return None;
    }
    let end = at + 1 + wanted.len();
    (!chars.get(end).is_some_and(|c| c.is_ascii_alphabetic())).then_some(end)
}

fn slice(chars: &[char], (from, to): (usize, usize)) -> String {
    chars[from..to].iter().collect()
}

/// A column of a `tabular`'s preamble: how it aligns, and its rules either side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    pub align: char,
    pub left_bar: bool,
    pub right_bar: bool,
}

/// The columns a `tabular` preamble such as `|l|p{3cm}|*{2}{c}|` sets.
pub fn columns_of(spec: &str) -> Vec<Column> {
    let chars: Vec<char> = spec.chars().collect();
    let mut out: Vec<Column> = Vec::new();
    let mut bar = false;
    let mut i = 0;
    let push = |out: &mut Vec<Column>, align: char, bar: &mut bool| {
        out.push(Column {
            align,
            left_bar: std::mem::take(bar),
            right_bar: false,
        });
    };
    while i < chars.len() {
        let c = chars[i];
        i += 1;
        match c {
            '|' => match out.last_mut() {
                Some(last) if !bar => last.right_bar = true,
                _ => bar = true,
            },
            'l' | 'c' | 'r' => push(&mut out, c, &mut bar),
            'L' | 'C' | 'R' => push(&mut out, c.to_ascii_lowercase(), &mut bar),
            'X' | 'Y' | 'S' => push(&mut out, if c == 'S' { 'c' } else { 'l' }, &mut bar),
            'p' | 'm' | 'b' | 'P' | 'M' | 'B' => {
                if let Some((_, close)) = group(&chars, i) {
                    i = close + 1;
                }
                push(&mut out, 'l', &mut bar);
            }
            '>' | '<' | '@' | '!' => {
                if let Some((_, close)) = group(&chars, i) {
                    i = close + 1;
                }
            }
            '*' => {
                let count = group(&chars, i);
                let inner = count.and_then(|(_, close)| group(&chars, close + 1));
                if let (Some(count), Some(inner)) = (count, inner) {
                    let times: usize = slice(&chars, count).trim().parse().unwrap_or(1);
                    let repeated = columns_of(&slice(&chars, inner));
                    for _ in 0..times.min(64) {
                        out.extend(repeated.iter().copied());
                    }
                    i = inner.1 + 1;
                }
            }
            _ => {}
        }
    }
    out
}

/// Commands that draw a table's rules, which can stand before a row's cells.
const RULES: [&str; 10] = [
    "hline",
    "toprule",
    "midrule",
    "bottomrule",
    "cline",
    "cmidrule",
    "addlinespace",
    "specialrule",
    "hhline",
    "morecmidrules",
];

/// A cell of a LaTeX row, in chars of its line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TexCell {
    columns: usize,
    rows: isize,
    spec: Option<String>,
    shade: Option<Shade>,
    /// The cell as written, trimmed.
    whole: (usize, usize),
    /// Its words, inside whatever merges or colours it.
    words: (usize, usize),
}

/// A row of a `tabular`: one line, as Cellix reads them.
#[derive(Clone, Debug, PartialEq, Eq)]
struct TexRow {
    /// Which line of the table's text.
    line: usize,
    indent: String,
    /// Rules drawn before its cells, as written.
    lead: String,
    shade: Option<Shade>,
    cells: Vec<TexCell>,
    /// From the `\\` that ends it to the line's end.
    tail: String,
}

/// A colour command's colour: `\cellcolor[HTML]{FFF3BF}` or `\rowcolor{yellow!30}`.
fn colour_at(chars: &[char], at: usize) -> Option<(Option<Shade>, usize)> {
    let model_start = skip_spaces(chars, at);
    let after_model = optional(chars, at);
    let model = if after_model > at {
        slice(chars, (model_start + 1, after_model - 1))
    } else {
        String::new()
    };
    let (open, close) = group(chars, after_model)?;
    let value = slice(chars, (open, close));
    let shade = match model.trim().to_lowercase().as_str() {
        "html" => Shade::from_css(&format!("#{}", value.trim())),
        "rgb" => {
            let parts: Vec<f32> = value
                .split(',')
                .filter_map(|p| p.trim().parse().ok())
                .collect();
            match parts[..] {
                [r, g, b] => {
                    let scale = |v: f32| (v * 255.0).round().clamp(0.0, 255.0) as u8;
                    Shade::from_css(&format!("rgb({},{},{})", scale(r), scale(g), scale(b)))
                }
                _ => Some(Shade::Grey),
            }
        }
        "gray" => Some(Shade::Grey),
        _ => Shade::from_latex(&value),
    };
    // `\rowcolor{a}[b]` has a colour for the space around the cells too.
    Some((shade, optional(chars, close + 1)))
}

fn tex_cell(chars: &[char], (from, to): (usize, usize)) -> TexCell {
    let trim = |(mut a, mut b): (usize, usize)| {
        while a < b && chars[a].is_whitespace() {
            a += 1;
        }
        while b > a && chars[b - 1].is_whitespace() {
            b -= 1;
        }
        (a, b)
    };
    let whole = trim((from, to));
    let mut cell = TexCell {
        columns: 1,
        rows: 1,
        spec: None,
        shade: None,
        whole,
        words: whole,
    };
    let (mut a, mut b) = whole;
    loop {
        (a, b) = trim((a, b));
        if let Some(after) = command(chars, a, "multicolumn") {
            let count = group(chars, after);
            let spec = count.and_then(|(_, close)| group(chars, close + 1));
            let inner = spec.and_then(|(_, close)| group(chars, close + 1));
            if let (Some(count), Some(spec), Some(inner)) = (count, spec, inner)
                && inner.1 + 1 == b
            {
                cell.columns = slice(chars, count).trim().parse().unwrap_or(1).max(1);
                cell.spec = Some(slice(chars, spec).trim().to_string());
                (a, b) = inner;
                continue;
            }
        } else if let Some(after) = command(chars, a, "multirow") {
            let count = group(chars, optional(chars, after));
            let width = count.and_then(|(_, close)| group(chars, optional(chars, close + 1)));
            let inner = width.and_then(|(_, close)| group(chars, optional(chars, close + 1)));
            if let (Some(count), Some(inner)) = (count, inner)
                && inner.1 + 1 == b
            {
                let rows: isize = slice(chars, count).trim().parse().unwrap_or(1);
                cell.rows = if rows == 0 { 1 } else { rows };
                (a, b) = inner;
                continue;
            }
        } else if let Some(after) = command(chars, a, "cellcolor")
            && let Some((shade, end)) = colour_at(chars, after)
        {
            cell.shade = shade;
            a = end;
            continue;
        }
        break;
    }
    cell.words = trim((a, b));
    cell
}

/// A line of a `tabular` as a row, unless it holds no cells: a rule, a comment, nothing.
fn tex_row(line: &str, index: usize) -> Option<TexRow> {
    let chars: Vec<char> = line.chars().collect();
    let indent_end = skip_spaces(&chars, 0);
    if chars.get(indent_end).is_none_or(|c| *c == '%') {
        return None;
    }
    let mut lead = String::new();
    let mut shade = None;
    let mut at = indent_end;
    loop {
        at = skip_spaces(&chars, at);
        if let Some(after) = command(&chars, at, "rowcolor")
            && let Some((colour, end)) = colour_at(&chars, after)
        {
            shade = colour;
            at = end;
            continue;
        }
        let Some(after) = RULES.iter().find_map(|name| command(&chars, at, name)) else {
            break;
        };
        let mut end = after;
        // A rule's arguments: `\cmidrule(lr){2-3}`, `\addlinespace[4pt]`.
        loop {
            let next = skip_spaces(&chars, end);
            let close = match chars.get(next) {
                Some('{') => matching(&chars, next),
                Some('[') => chars[next..]
                    .iter()
                    .position(|c| *c == ']')
                    .map(|p| next + p),
                Some('(') => chars[next..]
                    .iter()
                    .position(|c| *c == ')')
                    .map(|p| next + p),
                _ => None,
            };
            match close {
                Some(close) => end = close + 1,
                None => break,
            }
        }
        lead.push_str(&slice(&chars, (at, end)));
        lead.push(' ');
        at = end;
    }
    // The row ends at its `\\`, outside any braces.
    let mut depth = 0i32;
    let mut i = at;
    let mut end = chars.len();
    let mut splits = Vec::new();
    while i < chars.len() {
        match chars[i] {
            '\\' if chars.get(i + 1) == Some(&'\\') && depth == 0 => {
                end = i;
                break;
            }
            '\\' => i += 1,
            '{' => depth += 1,
            '}' => depth -= 1,
            '&' if depth == 0 => splits.push(i),
            '%' => {
                end = i;
                break;
            }
            _ => {}
        }
        i += 1;
    }
    let body: String = slice(&chars, (at, end));
    let tail = slice(&chars, (end, chars.len()));
    if body.trim().is_empty() && splits.is_empty() {
        return None;
    }
    let mut cells = Vec::new();
    let mut from = at;
    for split in splits.into_iter().chain([end]) {
        cells.push(tex_cell(&chars, (from, split)));
        from = split + 1;
    }
    Some(TexRow {
        line: index,
        indent: slice(&chars, (0, indent_end)),
        lead,
        shade,
        cells,
        tail,
    })
}

/// A `tabular` as written.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Tex {
    lines: Vec<String>,
    columns: Vec<Column>,
    rows: Vec<TexRow>,
}

impl Tex {
    fn read(text: &str) -> Option<Self> {
        let lines: Vec<String> = text.split('\n').map(str::to_string).collect();
        let first: Vec<char> = lines.first()?.chars().collect();
        let begin = (0..first.len()).find(|i| command(&first, *i, "begin").is_some())?;
        let (name_open, name_close) = group(&first, begin + "\\begin".len())?;
        let name = slice(&first, (name_open, name_close));
        let mut at = optional(&first, name_close + 1);
        match name.as_str() {
            "tabular" => {}
            "tabularx" | "tabular*" => at = group(&first, at)?.1 + 1,
            _ => return None,
        }
        let at = optional(&first, at);
        let spec = group(&first, at)?;
        let columns = columns_of(&slice(&first, spec));
        let last = lines.len().saturating_sub(1).max(1);
        let rows: Vec<TexRow> = (1..last.min(lines.len()))
            .filter_map(|index| tex_row(&lines[index], index))
            .collect();
        if rows.is_empty() {
            return None;
        }
        Some(Self {
            lines,
            columns,
            rows,
        })
    }

    fn line_chars(&self, row: &TexRow) -> Vec<char> {
        self.lines[row.line].chars().collect()
    }

    /// The grid the rows make, with a `\multirow`'s empty cells taken into it.
    fn grid(&self) -> Grid {
        let count = self.rows.len();
        // Each cell's place, as LaTeX sets them: one after another along the row.
        let mut placed: Vec<Vec<usize>> = Vec::new();
        let mut columns = self.columns.len();
        for row in &self.rows {
            let mut at = 0;
            let mut places = Vec::new();
            for cell in &row.cells {
                places.push(at);
                at += cell.columns;
            }
            columns = columns.max(at);
            placed.push(places);
        }
        let empty = |r: usize, i: usize| {
            let cell = &self.rows[r].cells[i];
            cell.words.0 == cell.words.1
        };
        // The cells a `\multirow` takes: the empty ones above or below it, in its column.
        let mut taken: Vec<Vec<Option<(usize, usize)>>> = self
            .rows
            .iter()
            .map(|r| vec![None; r.cells.len()])
            .collect();
        let mut spans: Vec<Vec<(usize, usize)>> = self
            .rows
            .iter()
            .map(|r| vec![(0, 1); r.cells.len()])
            .collect();
        for r in 0..count {
            for i in 0..self.rows[r].cells.len() {
                let rows = self.rows[r].cells[i].rows;
                if rows == 1 || taken[r][i].is_some() {
                    spans[r][i] = (r, 1);
                    continue;
                }
                let column = placed[r][i];
                let others: Vec<usize> = if rows > 0 {
                    (r + 1..(r + rows as usize).min(count)).collect()
                } else {
                    (r.saturating_sub(rows.unsigned_abs() - 1)..r)
                        .rev()
                        .collect()
                };
                let mut reach = vec![r];
                for other in others {
                    let Some(at) = placed[other].iter().position(|c| *c == column) else {
                        break;
                    };
                    if !empty(other, at) || taken[other][at].is_some() {
                        break;
                    }
                    taken[other][at] = Some((r, i));
                    reach.push(other);
                }
                let top = *reach.iter().min().unwrap_or(&r);
                spans[r][i] = (top, reach.len());
            }
        }
        let mut cells = Vec::new();
        for (r, row) in self.rows.iter().enumerate() {
            let chars = self.line_chars(row);
            for (i, cell) in row.cells.iter().enumerate() {
                if taken[r][i].is_some() {
                    continue;
                }
                let (top, rows) = spans[r][i];
                let spec = cell.spec.clone();
                let align = spec
                    .as_deref()
                    .and_then(|s| columns_of(s).first().map(|c| c.align))
                    .or_else(|| self.columns.get(placed[r][i]).map(|c| c.align));
                cells.push(Cell {
                    row: top,
                    column: placed[r][i],
                    rows,
                    columns: cell.columns,
                    text: slice(&chars, cell.words),
                    shade: cell.shade,
                    align,
                    spec,
                    header: r == 0,
                    raw: (rows == 1).then(|| slice(&chars, cell.whole)),
                    extra: String::new(),
                });
            }
        }
        // A merged cell's colour, found on one of its rows below it, is the cell's.
        for (r, row) in self.rows.iter().enumerate() {
            for (i, cell) in row.cells.iter().enumerate() {
                if let (Some((from_row, from_cell)), Some(shade)) = (taken[r][i], cell.shade) {
                    let column = placed[from_row][from_cell];
                    let top = spans[from_row][from_cell].0;
                    if let Some(anchor) = cells
                        .iter_mut()
                        .find(|c| c.row == top && c.column == column)
                        && anchor.shade.is_none()
                    {
                        anchor.shade = Some(shade);
                    }
                }
            }
        }
        let mut grid = Grid::new(count, columns, cells);
        grid.row_shades = self.rows.iter().map(|r| r.shade).collect();
        grid
    }

    fn sources(&self, starts: &[usize]) -> Vec<(usize, Vec<Source>)> {
        self.rows
            .iter()
            .map(|row| {
                let base = starts.get(row.line).copied().unwrap_or(0);
                let mut at = 0;
                let cells = row
                    .cells
                    .iter()
                    .map(|cell| {
                        let source = Source {
                            start: base + cell.words.0,
                            end: base + cell.words.1,
                            column: at,
                            columns: cell.columns,
                            align: cell
                                .spec
                                .as_deref()
                                .and_then(|s| columns_of(s).first().map(|c| c.align)),
                        };
                        at += cell.columns;
                        source
                    })
                    .collect();
                (row.line, cells)
            })
            .collect()
    }

    /// The `\multicolumn` alignment for a cell that has none of its own: centred across the
    /// columns it joins, with the rules at its edges the table's own there.
    fn spec_for(&self, cell: &Cell) -> String {
        if let Some(spec) = &cell.spec {
            return spec.clone();
        }
        let first = self.columns.get(cell.column);
        let last = self.columns.get(cell.column + cell.columns - 1);
        let letter = if cell.columns > 1 {
            'c'
        } else {
            cell.align.or(first.map(|c| c.align)).unwrap_or('l')
        };
        let left = if cell.column == 0 && first.is_some_and(|c| c.left_bar) {
            "|"
        } else {
            ""
        };
        let right = if last.is_some_and(|c| c.right_bar) {
            "|"
        } else {
            ""
        };
        format!("{left}{letter}{right}")
    }

    fn print(&self, grid: &Grid) -> String {
        let mut lines = self.lines.clone();
        for (r, row) in self.rows.iter().enumerate() {
            if grid.dirty.get(r).copied().unwrap_or(false) {
                lines[row.line] = self.print_row(grid, r, row);
            }
        }
        lines.join("\n")
    }

    fn print_row(&self, grid: &Grid, r: usize, row: &TexRow) -> String {
        let row_shade = grid.row_shades.get(r).copied().flatten();
        let mut parts = Vec::new();
        let mut column = 0;
        while column < grid.columns {
            let Some(cell) = grid.cell(r, column) else {
                parts.push(String::new());
                column += 1;
                continue;
            };
            // Coloured, a cell merged down is written in its last row, `\multirow{-n}`, or the
            // colour of the rows under it would be drawn over its words.
            let rows_coloured = (cell.row..cell.row + cell.rows)
                .any(|r| grid.row_shades.get(r).copied().flatten().is_some());
            let foot = cell.rows > 1 && (cell.shade.is_some() || rows_coloured);
            let last = cell.row + cell.rows - 1;
            let holds = if foot { r == last } else { r == cell.row };
            let colour = cell
                .shade
                .filter(|s| Some(*s) != row_shade)
                .map(|s| format!("\\cellcolor{{{}}}", s.latex()))
                .unwrap_or_default();
            let inner = if !holds {
                colour
            } else if let Some(raw) = cell.raw.as_ref().filter(|_| cell.row == r) {
                parts.push(raw.clone());
                column += cell.columns;
                continue;
            } else if cell.rows > 1 {
                let count = if foot {
                    -(cell.rows as isize)
                } else {
                    cell.rows as isize
                };
                format!("{colour}\\multirow{{{count}}}{{*}}{{{}}}", cell.text)
            } else {
                format!("{colour}{}", cell.text)
            };
            let wrapped = cell.columns > 1 || (holds && cell.spec.is_some());
            parts.push(if wrapped {
                format!(
                    "\\multicolumn{{{}}}{{{}}}{{{inner}}}",
                    cell.columns,
                    self.spec_for(cell)
                )
            } else {
                inner
            });
            column += cell.columns;
        }
        let colour = row_shade
            .map(|s| format!("\\rowcolor{{{}}} ", s.latex()))
            .unwrap_or_default();
        let gap = if row.tail.is_empty() { "" } else { " " };
        format!(
            "{}{colour}{}{}{gap}{}",
            row.indent,
            row.lead,
            parts.join(" & "),
            row.tail
        )
    }
}

/// An attribute of an HTML tag, by name.
fn attribute<'a>(attributes: &'a [(String, String)], name: &str) -> Option<&'a str> {
    attributes
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// A tag's attributes, from after its name to its `>`.
fn attributes_of(text: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        i = skip_spaces(&chars, i);
        let start = i;
        while i < chars.len() && !chars[i].is_whitespace() && chars[i] != '=' {
            i += 1;
        }
        let name: String = text_lower(&chars[start..i]);
        if name.is_empty() {
            i += 1;
            continue;
        }
        let after = skip_spaces(&chars, i);
        if chars.get(after) != Some(&'=') {
            out.push((name, String::new()));
            continue;
        }
        let mut at = skip_spaces(&chars, after + 1);
        let value = match chars.get(at) {
            Some(quote @ ('"' | '\'')) => {
                let close = chars[at + 1..]
                    .iter()
                    .position(|c| c == quote)
                    .map_or(chars.len(), |p| at + 1 + p);
                let value = slice(&chars, (at + 1, close));
                at = close + 1;
                value
            }
            _ => {
                let from = at;
                while at < chars.len() && !chars[at].is_whitespace() {
                    at += 1;
                }
                slice(&chars, (from, at))
            }
        };
        out.push((name, value));
        i = at;
    }
    out
}

fn text_lower(chars: &[char]) -> String {
    chars.iter().collect::<String>().to_lowercase()
}

/// A cell of an HTML row, in chars of its line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct HtmlCell {
    header: bool,
    columns: usize,
    rows: usize,
    align: Option<char>,
    shade: Option<Shade>,
    extra: String,
    words: (usize, usize),
}

fn html_cells(line: &str) -> Vec<HtmlCell> {
    let chars: Vec<char> = line.chars().collect();
    let lower: Vec<char> = chars.iter().map(char::to_ascii_lowercase).collect();
    let opens = |at: usize| {
        let name = if lower[at..].starts_with(&['<', 't', 'd']) {
            false
        } else if lower[at..].starts_with(&['<', 't', 'h']) {
            true
        } else {
            return None;
        };
        matches!(lower.get(at + 3), Some(' ' | '>' | '\t')).then_some(name)
    };
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let Some(header) = opens(i) else {
            i += 1;
            continue;
        };
        let Some(close) = chars[i..].iter().position(|c| *c == '>').map(|p| i + p) else {
            break;
        };
        let attributes = attributes_of(&slice(&chars, (i + 3, close)));
        let start = close + 1;
        let closing: Vec<char> = if header { "</th>" } else { "</td>" }.chars().collect();
        let end = (start..chars.len())
            .find(|at| {
                lower[*at..].starts_with(&closing)
                    || opens(*at).is_some()
                    || lower[*at..].starts_with(&['<', '/', 't', 'r'])
            })
            .unwrap_or(chars.len());
        let style = attribute(&attributes, "style").unwrap_or("");
        let styles: Vec<(String, String)> = style
            .split(';')
            .filter_map(|part| {
                let (name, value) = part.split_once(':')?;
                Some((name.trim().to_lowercase(), value.trim().to_string()))
            })
            .collect();
        let from_style = |name: &str| attribute(&styles, name);
        let colour = from_style("background-color")
            .or_else(|| from_style("background"))
            .or_else(|| attribute(&attributes, "bgcolor"));
        let align = attribute(&attributes, "align")
            .or_else(|| from_style("text-align"))
            .and_then(|a| match a.trim().to_lowercase().as_str() {
                "left" => Some('l'),
                "center" | "centre" => Some('c'),
                "right" => Some('r'),
                _ => None,
            });
        let number = |name: &str| {
            attribute(&attributes, name)
                .and_then(|v| v.trim().parse::<usize>().ok())
                .unwrap_or(1)
                .max(1)
        };
        // What isn't read is kept as written: other attributes, and other styles.
        let known = ["colspan", "rowspan", "align", "style", "bgcolor"];
        let mut extra: Vec<String> = attributes
            .iter()
            .filter(|(n, _)| !known.contains(&n.as_str()))
            .map(|(n, v)| {
                if v.is_empty() {
                    n.clone()
                } else {
                    format!("{n}=\"{v}\"")
                }
            })
            .collect();
        let other_styles: Vec<String> = styles
            .iter()
            .filter(|(n, _)| {
                !["background", "background-color", "text-align"].contains(&n.as_str())
            })
            .map(|(n, v)| format!("{n}: {v}"))
            .collect();
        if !other_styles.is_empty() {
            extra.push(format!("style=\"{}\"", other_styles.join("; ")));
        }
        let (mut a, mut b) = (start, end);
        while a < b && chars[a].is_whitespace() {
            a += 1;
        }
        while b > a && chars[b - 1].is_whitespace() {
            b -= 1;
        }
        out.push(HtmlCell {
            header,
            columns: number("colspan"),
            rows: number("rowspan"),
            align,
            shade: colour.and_then(Shade::from_css),
            extra: extra.join(" "),
            words: (a, b),
        });
        i = end;
    }
    out
}

/// Whether a line holds a table row.
fn is_html_row(line: &str) -> bool {
    let lower = line.to_lowercase();
    lower.contains("<tr>") || lower.contains("<tr ")
}

/// An HTML table written a row to a line.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Html {
    indent: String,
    /// The opening tag as written.
    open: String,
    /// Each row's line, and its cells.
    rows: Vec<(usize, Vec<HtmlCell>)>,
    /// Each row's cells' places, as HTML sets them: past those a cell above runs down into.
    places: Vec<Vec<usize>>,
    grid: Grid,
}

impl Html {
    fn read(text: &str) -> Option<Self> {
        let lines: Vec<&str> = text.split('\n').collect();
        let first = lines.first()?.trim_start();
        if !first.to_lowercase().starts_with("<table") {
            return None;
        }
        let indent: String = lines[0].chars().take_while(|c| c.is_whitespace()).collect();
        let open_end = first.find('>')?;
        let open = first[..=open_end].to_string();
        let rows: Vec<(usize, Vec<HtmlCell>)> = (0..lines.len())
            .filter(|i| is_html_row(lines[*i]))
            .map(|i| (i, html_cells(lines[i])))
            .collect();
        if rows.is_empty() {
            return None;
        }
        let chars_of = |i: usize| lines[i].chars().collect::<Vec<char>>();
        let count = rows.len();
        let mut busy: Vec<Vec<bool>> = vec![Vec::new(); count];
        let mut places = Vec::new();
        let mut cells = Vec::new();
        let mut columns = 0;
        for (r, (line, row)) in rows.iter().enumerate() {
            let chars = chars_of(*line);
            let mut at = 0;
            let mut placed = Vec::new();
            for cell in row {
                while busy[r].get(at).copied().unwrap_or(false) {
                    at += 1;
                }
                let reach = cell.rows.min(count - r);
                for taken in busy.iter_mut().skip(r).take(reach) {
                    if taken.len() < at + cell.columns {
                        taken.resize(at + cell.columns, false);
                    }
                    for slot in &mut taken[at..at + cell.columns] {
                        *slot = true;
                    }
                }
                placed.push(at);
                cells.push(Cell {
                    row: r,
                    column: at,
                    rows: reach,
                    columns: cell.columns,
                    text: slice(&chars, cell.words),
                    shade: cell.shade,
                    align: cell.align,
                    spec: None,
                    header: cell.header,
                    raw: None,
                    extra: cell.extra.clone(),
                });
                at += cell.columns;
            }
            columns = columns.max(at).max(busy[r].len());
            places.push(placed);
        }
        let grid = Grid::new(count, columns, cells);
        Some(Self {
            indent,
            open,
            rows,
            places,
            grid,
        })
    }

    /// A Markdown table as an HTML one: its header row in `<th>`, its alignment on each cell,
    /// its words in HTML.
    fn from_markdown(text: &str) -> Option<Self> {
        let (rows, aligns) = crate::table::rows_of(text)?;
        let indent: String = text.chars().take_while(|c| c.is_whitespace()).collect();
        let columns = aligns.len();
        let mut cells = Vec::new();
        for (r, row) in rows.iter().enumerate() {
            for (c, words) in row.iter().enumerate() {
                cells.push(Cell {
                    row: r,
                    column: c,
                    rows: 1,
                    columns: 1,
                    text: inline_html(words),
                    align: match aligns[c] {
                        Align::Left => Some('l'),
                        Align::Centre => Some('c'),
                        Align::Right => Some('r'),
                        Align::Default => None,
                    },
                    header: r == 0,
                    ..Cell::default()
                });
            }
        }
        Some(Self {
            indent,
            open: "<table>".to_string(),
            rows: Vec::new(),
            places: Vec::new(),
            grid: Grid::new(rows.len(), columns, cells),
        })
    }

    fn sources(&self, starts: &[usize]) -> Vec<(usize, Vec<Source>)> {
        self.rows
            .iter()
            .zip(&self.places)
            .map(|((line, cells), places)| {
                let base = starts.get(*line).copied().unwrap_or(0);
                let sources = cells
                    .iter()
                    .zip(places)
                    .map(|(cell, at)| Source {
                        start: base + cell.words.0,
                        end: base + cell.words.1,
                        column: *at,
                        columns: cell.columns,
                        // A browser centres a header; a merged cell reads best centred too.
                        align: cell.align.or((cell.columns > 1).then_some('c')),
                    })
                    .collect();
                (*line, sources)
            })
            .collect()
    }

    fn print(&self, grid: &Grid) -> String {
        let indent = &self.indent;
        let mut out = vec![format!("{indent}{}", self.open)];
        for row in 0..grid.rows {
            let mut cells = String::new();
            for cell in grid.cells.iter().filter(|c| c.row == row) {
                let tag = if cell.header { "th" } else { "td" };
                let mut attributes = String::new();
                if cell.columns > 1 {
                    attributes.push_str(&format!(" colspan=\"{}\"", cell.columns));
                }
                if cell.rows > 1 {
                    attributes.push_str(&format!(" rowspan=\"{}\"", cell.rows));
                }
                if let Some(align) = cell.align {
                    let word = match align {
                        'c' => "center",
                        'r' => "right",
                        _ => "left",
                    };
                    attributes.push_str(&format!(" align=\"{word}\""));
                }
                if let Some(shade) = cell.shade {
                    attributes.push_str(&format!(" style=\"background:{}\"", shade.css()));
                }
                if !cell.extra.is_empty() {
                    attributes.push(' ');
                    attributes.push_str(&cell.extra);
                }
                cells.push_str(&format!("<{tag}{attributes}>{}</{tag}>", cell.text));
            }
            out.push(format!("{indent}  <tr>{cells}</tr>"));
        }
        out.push(format!("{indent}</table>"));
        out.join("\n")
    }
}

/// A cell's Markdown as the HTML it reads as, without a paragraph round it.
fn inline_html(markdown: &str) -> String {
    let mut out = String::new();
    let parser = Parser::new_ext(markdown, Options::ENABLE_STRIKETHROUGH);
    markdown_html::push_html(&mut out, parser);
    let out = out.trim();
    let bare = out
        .strip_prefix("<p>")
        .and_then(|rest| rest.strip_suffix("</p>"))
        .unwrap_or(out);
    bare.to_string()
}

/// What a LaTeX paper needs loaded for what its tables now use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    /// `\multirow`.
    Multirow,
    /// `\cellcolor` and `\rowcolor`: xcolor with its `table` option.
    TableColours,
}

impl Package {
    /// What a table's text needs.
    pub fn needed(text: &str) -> Vec<Self> {
        let mut out = Vec::new();
        if text.contains("\\multirow") {
            out.push(Self::Multirow);
        }
        if text.contains("\\cellcolor") || text.contains("\\rowcolor") {
            out.push(Self::TableColours);
        }
        out
    }

    /// The line that loads it, as said to the person.
    pub fn line(self) -> &'static str {
        match self {
            Self::Multirow => "\\usepackage{multirow}",
            Self::TableColours => "\\usepackage[table]{xcolor}",
        }
    }
}

/// A preamble's `\usepackage[options]{names}` line: its options, names and char range of the
/// options' and names' insides.
struct Uses {
    options: Option<(usize, usize)>,
    names: (usize, usize),
}

fn uses_of(chars: &[char], at: usize) -> Option<Uses> {
    let after = command(chars, at, "usepackage")?;
    let spaced = skip_spaces(chars, after);
    let past = optional(chars, after);
    let options = (past > after).then(|| (spaced + 1, past - 1));
    let names = group(chars, past)?;
    Some(Uses { options, names })
}

/// Where a document's text loads what its tables need: char-range edits of the text, in
/// order, each `(start, end, text)`, empty when everything is loaded already. None when the
/// text has no preamble, as a file a paper takes in with `\input` has none.
pub fn preamble_edits(text: &str, packages: &[Package]) -> Option<Vec<(usize, usize, String)>> {
    let chars: Vec<char> = text.chars().collect();
    let mut starts = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        starts.push(at);
        at += line.chars().count() + 1;
    }
    let lines: Vec<&str> = text.split('\n').collect();
    let uncommented = |line: &str| line.split('%').next().unwrap_or("").to_string();
    let class = lines
        .iter()
        .position(|l| uncommented(l).contains("\\documentclass"))?;
    let end = lines
        .iter()
        .position(|l| uncommented(l).contains("\\begin{document}"))
        .unwrap_or(lines.len());
    if end <= class {
        return None;
    }
    let class_text = uncommented(lines[class]);
    // Each `\usepackage` of the preamble, by its line.
    let mut loads: Vec<(usize, Uses)> = Vec::new();
    for (index, line) in lines.iter().enumerate().take(end).skip(class) {
        let code = uncommented(line);
        let base = starts[index];
        for (offset, _) in code.match_indices("\\usepackage") {
            let column = code[..offset].chars().count();
            if let Some(uses) = uses_of(&chars, base + column) {
                loads.push((index, uses));
            }
        }
    }
    let names_of = |uses: &Uses| -> Vec<String> {
        text_of(&chars, uses.names)
            .split(',')
            .map(|n| n.trim().to_string())
            .collect()
    };
    let options_of = |uses: &Uses| -> Vec<String> {
        uses.options
            .map(|o| {
                text_of(&chars, o)
                    .split(',')
                    .map(|n| n.trim().to_string())
                    .collect()
            })
            .unwrap_or_default()
    };
    let loaded = |name: &str| {
        loads
            .iter()
            .find(|(_, u)| names_of(u).iter().any(|n| n == name))
    };
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    // New lines go under the last package loaded, or under the class.
    let last_line = loads.last().map_or(class, |(line, _)| *line);
    let under = |line: usize| starts[line] + lines[line].chars().count();
    for package in packages {
        match package {
            Package::Multirow => {
                if loaded("multirow").is_none() {
                    edits.push((
                        under(last_line),
                        under(last_line),
                        "\n\\usepackage{multirow}".into(),
                    ));
                }
            }
            Package::TableColours => {
                let in_class = class_text.contains("table") && class_text.contains('[');
                let passed = lines[class..end].iter().any(|l| {
                    let l = uncommented(l);
                    l.contains("\\PassOptionsToPackage")
                        && l.contains("table")
                        && l.contains("xcolor")
                });
                if in_class || passed || loaded("colortbl").is_some() {
                    continue;
                }
                match loaded("xcolor") {
                    Some((_, uses)) if options_of(uses).iter().any(|o| o == "table") => {}
                    Some((line, uses)) if names_of(uses).len() == 1 => match uses.options {
                        Some((from, to)) => {
                            let joiner = if from == to { "" } else { "," };
                            edits.push((to, to, format!("{joiner}table")));
                        }
                        None => {
                            let at = uses.names.0 - 1;
                            edits.push((at, at, "[table]".into()));
                        }
                    },
                    // Loaded with others, its options would go to them all.
                    Some((line, _)) => {
                        let at = starts[*line];
                        edits.push((at, at, "\\PassOptionsToPackage{table}{xcolor}\n".into()));
                    }
                    // Before anything that loads xcolor itself, as TikZ does, so its options
                    // don't clash.
                    None => {
                        edits.push((
                            under(class),
                            under(class),
                            "\n\\usepackage[table]{xcolor}".into(),
                        ));
                    }
                }
            }
        }
    }
    edits.sort_by_key(|e| e.0);
    // Two insertions at one place become one, in the order they were made.
    let mut merged: Vec<(usize, usize, String)> = Vec::new();
    for edit in edits {
        match merged.last_mut() {
            Some(last) if last.0 == edit.0 && last.1 == edit.1 => last.2.push_str(&edit.2),
            _ => merged.push(edit),
        }
    }
    Some(merged)
}

/// A text with char-range edits made, given in order and apart.
pub fn edited(text: &str, edits: &[(usize, usize, String)]) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut at = 0;
    for (start, end, inserted) in edits {
        out.extend(&chars[at.min(chars.len())..(*start).min(chars.len())]);
        out.push_str(inserted);
        at = *end;
    }
    out.extend(&chars[at.min(chars.len())..]);
    out
}

fn text_of(chars: &[char], (from, to): (usize, usize)) -> String {
    chars[from.min(chars.len())..to.min(chars.len())]
        .iter()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEX: &str = "\\begin{tabular}{|l|c|r|}\n    \\hline\n    A & B & C \\\\\n    1 & 2 & 3 \\\\\n    4 & 5 & 6 \\\\ \\hline\n\\end{tabular}";

    #[test]
    fn a_tabular_reads_as_a_grid() {
        let table = Table::tex(TEX).unwrap();
        assert_eq!((table.grid.rows, table.grid.columns), (3, 3));
        assert_eq!(table.grid.cell(1, 2).unwrap().text, "3");
        assert_eq!(table.lines[0].line, 2);
        assert_eq!(table.print(), TEX, "nothing changed, nothing rewritten");
    }

    #[test]
    fn cells_merge_across_and_down() {
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table.apply(CellEdit::Merge, (1, 0), (1, 1)).unwrap();
        assert!(
            text.contains("    \\multicolumn{2}{|c|}{1 2} & 3 \\\\"),
            "{text}"
        );
        assert!(
            text.contains("    4 & 5 & 6 \\\\ \\hline"),
            "other rows as they were: {text}"
        );
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table.apply(CellEdit::Merge, (1, 2), (2, 2)).unwrap();
        assert!(
            text.contains("1 & 2 & \\multirow{2}{*}{3 6} \\\\"),
            "{text}"
        );
        assert!(text.contains("    4 & 5 &  \\\\ \\hline"), "{text}");
        let again = Table::tex(&text).unwrap();
        let cell = again.grid.cell(2, 2).unwrap();
        assert_eq!((cell.row, cell.rows), (1, 2), "read back as one cell");
        assert!(again.lines[2].joined[2], "no line over its second row");
        assert!(!again.lines[1].joined[2]);
    }

    #[test]
    fn a_block_merges_and_splits_back() {
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table.apply(CellEdit::Merge, (1, 0), (2, 1)).unwrap();
        assert!(
            text.contains("\\multicolumn{2}{|c|}{\\multirow{2}{*}{1 2 4 5}} & 3 \\\\"),
            "{text}"
        );
        assert!(text.contains("\\multicolumn{2}{|c|}{} & 6"), "{text}");
        let mut table = Table::tex(&text).unwrap();
        assert!(table.grid.cell(2, 1).unwrap().merged());
        let (split, _) = table.apply(CellEdit::Split, (2, 1), (2, 1)).unwrap();
        assert!(split.contains("    1 2 4 5 &  & 3 \\\\"), "{split}");
        assert!(split.contains("     &  & 6 \\\\"), "{split}");
    }

    #[test]
    fn colours_go_on_cells_and_rows() {
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table
            .apply(CellEdit::Shade(Some(Shade::Yellow)), (1, 1), (1, 1))
            .unwrap();
        assert!(text.contains("1 & \\cellcolor{yellow!30}2 & 3"), "{text}");
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table
            .apply(CellEdit::Shade(Some(Shade::Blue)), (2, 0), (2, 2))
            .unwrap();
        assert!(
            text.contains("    \\rowcolor{blue!15} 4 & 5 & 6 \\\\ \\hline"),
            "{text}"
        );
        let read = Table::tex(&text).unwrap();
        assert_eq!(read.lines[2].shades, vec![Some(Shade::Blue); 3]);
        let mut table = read;
        let (text, _) = table.apply(CellEdit::Shade(None), (2, 0), (2, 2)).unwrap();
        assert!(text.contains("    4 & 5 & 6 \\\\ \\hline"), "{text}");
    }

    #[test]
    fn a_coloured_cell_merged_down_is_written_at_its_foot() {
        let mut table = Table::tex(TEX).unwrap();
        let (text, _) = table.apply(CellEdit::Merge, (1, 0), (2, 0)).unwrap();
        let mut table = Table::tex(&text).unwrap();
        let (text, _) = table
            .apply(CellEdit::Shade(Some(Shade::Green)), (1, 0), (1, 0))
            .unwrap();
        assert!(
            text.contains("    \\cellcolor{green!20} & 2 & 3 \\\\"),
            "{text}"
        );
        assert!(
            text.contains("    \\cellcolor{green!20}\\multirow{-2}{*}{1 4} & 5 & 6"),
            "{text}"
        );
        let read = Table::tex(&text).unwrap();
        let cell = read.grid.cell(1, 0).unwrap();
        assert_eq!(
            (cell.row, cell.rows, cell.shade),
            (1, 2, Some(Shade::Green))
        );
    }

    #[test]
    fn tabularx_and_its_columns_are_read() {
        let text = "\\begin{tabularx}{\\linewidth}{lX*{2}{c}}\nA & B & C & D \\\\\n\\end{tabularx}";
        let table = Table::tex(text).unwrap();
        assert_eq!(table.grid.columns, 4);
        let cols: Vec<char> = columns_of("lX*{2}{c}").iter().map(|c| c.align).collect();
        assert_eq!(cols, ['l', 'l', 'c', 'c']);
        let cols = columns_of("|p{3cm}|r|");
        assert_eq!(cols.len(), 2);
        assert!(cols[0].left_bar && cols[0].right_bar && cols[1].right_bar);
    }

    const MD: &str = "| A | **B** |\n|:--|--:|\n| 1 | 2 |\n| 3 | 4 |";

    #[test]
    fn a_markdown_table_becomes_html_with_its_merge() {
        let mut table = Table::from_markdown(MD).unwrap();
        let (text, at) = table.apply(CellEdit::Merge, (1, 0), (1, 1)).unwrap();
        assert_eq!(
            text,
            "<table>\n  <tr><th align=\"left\">A</th><th align=\"right\"><strong>B</strong></th></tr>\n  <tr><td colspan=\"2\" align=\"left\">1 2</td></tr>\n  <tr><td align=\"left\">3</td><td align=\"right\">4</td></tr>\n</table>"
        );
        assert_eq!(text.chars().skip(at).take(3).collect::<String>(), "1 2");
    }

    #[test]
    fn an_html_table_reads_spans_and_colours() {
        let text = "<table>\n  <tr><th>A</th><th>B</th></tr>\n  <tr><td rowspan=\"2\" style=\"background:#ffffb3\">x</td><td>1</td></tr>\n  <tr><td>2</td></tr>\n</table>";
        let mut table = Table::html(text).unwrap();
        assert_eq!(table.print(), text);
        assert_eq!(table.lines[2].cells[0].column, 1, "past the cell above");
        assert!(table.lines[2].joined[0]);
        assert_eq!(table.lines[2].shades[0], Some(Shade::Yellow));
        let (wider, _) = table.edit(Edit::ColumnRight, (1, 1)).unwrap();
        assert!(wider.contains("<td>1</td><td></td>"), "{wider}");
        let mut table = Table::html(&wider).unwrap();
        let (fewer, _) = table.edit(Edit::DeleteRow, (1, 1)).unwrap();
        assert!(
            fewer.contains("<tr><td style=\"background:#ffffb3\">x</td><td>2</td><td></td></tr>"),
            "{fewer}"
        );
    }

    #[test]
    fn colours_are_read_from_any_notation() {
        assert_eq!(Shade::from_latex("yellow!30"), Some(Shade::Yellow));
        assert_eq!(Shade::from_latex("Gray"), Some(Shade::Grey));
        assert_eq!(Shade::from_css("#ffffb3"), Some(Shade::Yellow));
        assert_eq!(Shade::from_css("lightblue"), Some(Shade::Blue));
        assert_eq!(Shade::from_css("#fcc"), Some(Shade::Red));
        assert_eq!(Shade::from_css("rgb(200, 255, 200)"), Some(Shade::Green));
        for shade in Shade::ALL {
            assert_eq!(Shade::from_css(shade.css()), Some(shade));
            assert_eq!(Shade::from_latex(shade.latex()), Some(shade));
        }
    }

    #[test]
    fn the_preamble_loads_what_tables_use() {
        let text = "\\documentclass{article}\n\\usepackage{amsmath}\n\\begin{document}\nx\n\\end{document}\n";
        let edits = preamble_edits(text, &[Package::Multirow, Package::TableColours]).unwrap();
        let mut out = text.to_string();
        for (start, end, new) in edits.iter().rev() {
            let chars: Vec<char> = out.chars().collect();
            out = chars[..*start].iter().collect::<String>()
                + new
                + &chars[*end..].iter().collect::<String>();
        }
        assert_eq!(
            out,
            "\\documentclass{article}\n\\usepackage[table]{xcolor}\n\\usepackage{amsmath}\n\\usepackage{multirow}\n\\begin{document}\nx\n\\end{document}\n"
        );
        let apply = |text: &str| {
            let mut out = text.to_string();
            for (start, end, new) in preamble_edits(text, &[Package::TableColours])
                .unwrap()
                .iter()
                .rev()
            {
                let chars: Vec<char> = out.chars().collect();
                out = chars[..*start].iter().collect::<String>()
                    + new
                    + &chars[*end..].iter().collect::<String>();
            }
            out
        };
        assert!(
            apply("\\documentclass{article}\n\\usepackage{xcolor}\n")
                .contains("\\usepackage[table]{xcolor}")
        );
        assert!(
            apply("\\documentclass{article}\n\\usepackage[dvipsnames]{xcolor}\n")
                .contains("\\usepackage[dvipsnames,table]{xcolor}")
        );
        assert!(
            apply("\\documentclass{article}\n\\usepackage{amsmath,xcolor}\n")
                .contains("\\PassOptionsToPackage{table}{xcolor}\n\\usepackage{amsmath,xcolor}")
        );
        let done = "\\documentclass{article}\n\\usepackage[table]{xcolor}\n";
        assert_eq!(apply(done), done);
        assert_eq!(preamble_edits("\\section{x}\n", &[Package::Multirow]), None);
    }
}
