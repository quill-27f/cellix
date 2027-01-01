//! Row breaks shared by the frame editor and client-side plan review.
use unicode_width::UnicodeWidthChar;

/// One row on screen: chars `start..end` of a line, counted from the line's start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeRow {
    pub line: usize,
    pub start: usize,
    /// `usize::MAX` for the rest of the line.
    pub end: usize,
    /// Columns of space before a wrapped line's later rows, so they keep its indent.
    pub indent: u16,
}

impl CodeRow {
    /// Whether this is the first row of its line.
    pub fn first(&self) -> bool {
        self.start == 0
    }
}

/// The display width of `c` at `column`, with tabs to the next stop.
pub fn width_of(c: char, column: usize, tab: usize) -> usize {
    if c == '\t' {
        tab - column % tab
    } else {
        c.width().unwrap_or(0)
    }
}

/// A line that is only closing brackets, such as `}` or `});`, which folds in with the block
/// it closes and shows after the fold's chip.
pub fn is_closer(text: &str) -> bool {
    let text = text.trim();
    text.starts_with(['}', ')', ']']) && text.chars().all(|c| "}])>;,".contains(c))
}

/// Tabs line up in source columns even when a line is continued.
/// Keep combining marks and joined emoji in the same row as their base.
pub(crate) fn cells(glyph: &str, column: usize, tab: usize) -> usize {
    use unicode_width::UnicodeWidthStr;
    if glyph == "\t" {
        width_of('\t', column, tab)
    } else {
        glyph.width()
    }
}

/// Break after the last space where possible. Track columns on the source
/// line, so moving a word to the next row doesn't count its width twice.
pub fn wrap_line(text: &str, line: usize, width: usize, tab: usize, rows: &mut Vec<CodeRow>) {
    use unicode_segmentation::UnicodeSegmentation;
    let text = text.trim_end_matches(['\n', '\r']);
    let mut indent = 0;
    for c in text.chars().take_while(|c| matches!(c, ' ' | '\t')) {
        indent += width_of(c, indent, tab);
    }
    if indent * 2 > width {
        indent = 0;
    }
    let (mut start, mut origin) = (0, 0);
    let (mut at, mut column) = (0, 0);
    let mut space = None;
    let padding = |start| if start == 0 { 0 } else { indent };
    for glyph in text.graphemes(true) {
        let w = cells(glyph, column, tab);
        while padding(start) + column - origin + w > width && at > start {
            let (end, next) = space.take().unwrap_or((at, column));
            rows.push(CodeRow {
                line,
                start,
                end,
                indent: padding(start) as u16,
            });
            start = end;
            origin = next;
        }
        at += glyph.chars().count();
        column += w;
        if glyph == " " {
            space = Some((at, column));
        }
    }
    rows.push(CodeRow {
        line,
        start,
        end: usize::MAX,
        indent: padding(start) as u16,
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wrapping_keeps_joined_characters_and_the_original_tab_stops() {
        let mut rows = Vec::new();
        wrap_line("ab👩‍💻e\u{301}cd", 0, 4, 4, &mut rows);
        assert_eq!(rows.iter().map(|r| r.start).collect::<Vec<_>>(), [0, 5]);
        rows.clear();
        wrap_line("ab wxyz\tx", 0, 6, 4, &mut rows);
        assert_eq!(rows.iter().map(|r| r.start).collect::<Vec<_>>(), [0, 3]);
    }
}
