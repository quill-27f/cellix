//! A request as a row or a card draws it, and whether all of it shows (#172, #185).
//!
//! What may be allowed from a list or a card is what the person saw, all of it: nothing cut,
//! folded or drawn as something other than itself (claude-1, for 0.40). A character that draws
//! as nothing, or moves what's around it, is drawn as an escape, `<U+202E>`, set apart from the
//! words; a tab as `⇥` and other control characters by their pictures, as 0.39.2's cards drew
//! them. Drawn so, it is seen, and a request holding one can still be allowed. What can't be
//! drawn whole in the room there is says so, and nothing that says so takes Allow.
//!
//! What draws as itself is told by drawing it: each grapheme is laid on a real `Grid` and read
//! back, and one that doesn't come back as itself, in cells of its own (a combining mark with
//! nothing before it, which the grid drops), is written as its escapes. A line whose spans,
//! laid on a grid as drawn, still don't read back as its words isn't whole (codex-106 on
//! e5e830bc; claude-1).
//!
//! One function for the terminal's list rows and Desktop's cards, so both refuse the same.

use cellix_render::{Font, Grid, Measure, Style};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// What a piece of a drawn line is, so it can be set apart: an escape and a cut in the warning
/// colour, never like the request's own words, which could hold an "…" or a "<U+202E>" of
/// their own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpanKind {
    /// The request's own words, as they are.
    Text,
    /// A character drawn as its escape.
    Escape,
    /// The "…" where a line was cut.
    Cut,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub kind: SpanKind,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DrawnLine {
    pub spans: Vec<Span>,
    /// Cut in the middle to fit, with a `SpanKind::Cut` where it was.
    pub cut: bool,
    /// Goes on from the row before, which the line didn't fit on (`shown_wrapped` only): the
    /// caller marks it so, so a command folded never reads as two.
    pub continues: bool,
}

impl DrawnLine {
    /// The line's words as drawn, escapes and cut included.
    pub fn text(&self) -> String {
        self.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub lines: Vec<DrawnLine>,
    /// What's past the last row drawn, for the caller to count ("… 2 more lines"): lines in
    /// `shown_whole`, rows in `shown_wrapped`.
    pub more: usize,
    /// Every line drawn, none cut, and there were words to draw.
    pub whole: bool,
}

/// `lines` as drawn in `room` cells each, one row a line and at most `rows` of them: each line
/// whole where it fits on cells and on pixels alike, else cut in the middle with "…", between
/// graphemes and never through an escape. Lines are never folded onto a second row: a line
/// that doesn't fit is cut, and said to be. With more lines than rows, the last row is left for
/// the caller's count of the rest. `whole` is true only where all of it shows.
pub fn shown_whole(
    lines: &[&str],
    room: f32,
    rows: Option<usize>,
    measure: &dyn Measure,
    font: Font,
) -> Drawn {
    let (shown, more) = match rows {
        Some(rows) if lines.len() > rows => {
            (rows.saturating_sub(1), lines.len() - rows.saturating_sub(1))
        }
        _ => (lines.len(), 0),
    };
    let drawn: Vec<DrawnLine> = (lines[..shown].iter())
        .map(|line| drawn_line(line, room, measure, font))
        .collect();
    let words = lines.iter().any(|line| !line.trim().is_empty());
    let whole = words && more == 0 && drawn.iter().all(|line| !line.cut && reads_back(line));
    Drawn {
        lines: drawn,
        more,
        whole,
    }
}

/// How a character is drawn when it would otherwise draw as nothing, or as something else:
/// a tab as "⇥", other C0 controls and DEL by their pictures, and C1 controls, line and
/// paragraph separators, format characters and every default-ignorable code point (bidi
/// overrides, zero-width spaces and joiners, variation selectors, tags) by their number.
pub fn escape(c: char) -> Option<String> {
    Some(match c {
        '\t' => "⇥".to_string(),
        '\0'..='\u{1f}' => char::from_u32(0x2400 + c as u32)?.to_string(),
        '\u{7f}' => "\u{2421}".to_string(),
        c if c.is_control() || c == '\u{2028}' || c == '\u{2029}' || unseen(c) => {
            format!("<U+{:04X}>", c as u32)
        }
        _ => return None,
    })
}

/// Default_Ignorable_Code_Point and the format characters (Cf) besides, as Unicode 16 lists
/// them: characters a font draws as nothing, or that change how what's around them is set.
fn unseen(c: char) -> bool {
    matches!(c as u32,
        0x00AD | 0x034F | 0x061C | 0x115F..=0x1160 | 0x17B4..=0x17B5 | 0x180B..=0x180F
        | 0x200B..=0x200F | 0x202A..=0x202E | 0x2060..=0x206F | 0x3164 | 0xFE00..=0xFE0F
        | 0xFEFF | 0xFFA0 | 0xFFF0..=0xFFFB | 0x1BCA0..=0x1BCA3 | 0x1D173..=0x1D17A
        | 0xE0000..=0xE0FFF
        // Format characters that aren't default-ignorable: Arabic and Syriac number and end
        // marks, Egyptian hieroglyph controls, Kaithi number signs.
        | 0x0600..=0x0605 | 0x06DD | 0x070F | 0x0890..=0x0891 | 0x08E2 | 0x110BD | 0x110CD
        | 0x13430..=0x1343F)
}

/// One piece a line is cut between: a grapheme, or an escape, kept whole.
struct Atom {
    text: String,
    escape: bool,
}

/// A line's graphemes, with what it would hide drawn as escapes, and each that a grid doesn't
/// give back as itself written as its escapes too. An emoji keeps its joiners and variation
/// selectors: it draws as itself.
fn atoms(line: &str) -> Vec<Atom> {
    let mut out = Vec::new();
    for atom in escaped(line) {
        if atom.escape {
            out.push(atom);
            continue;
        }
        for grapheme in atom.text.graphemes(true) {
            if comes_back(grapheme) {
                out.push(Atom {
                    text: grapheme.to_string(),
                    escape: false,
                });
            } else {
                out.extend(grapheme.chars().map(|c| Atom {
                    text: escape(c).unwrap_or_else(|| format!("<U+{:04X}>", c as u32)),
                    escape: true,
                }));
            }
        }
    }
    out
}

/// A grid one cell wider than `width` on each side, blank.
fn blank_grid(width: usize) -> Grid {
    Grid::new(
        u16::try_from(width + 2).unwrap_or(u16::MAX),
        1,
        Style::default(),
    )
}

/// Whether `grapheme`, laid on a real grid, comes back as itself in cells of its own: in the
/// first, the rest of its width held for it, and nothing either side touched.
fn comes_back(grapheme: &str) -> bool {
    let wide = grapheme.width();
    if wide == 0 || wide > 2 {
        return false;
    }
    let mut grid = blank_grid(wide);
    let end = grid.put_str(1, 0, grapheme, Style::default(), u16::MAX);
    let at = |x: usize| grid.cell(x as u16, 0).symbol.as_str();
    usize::from(end) == 1 + wide
        && at(0) == " "
        && at(1) == grapheme
        && (2..=wide).all(|x| at(x).is_empty())
        && at(wide + 1) == " "
}

/// Whether a drawn line, its spans laid on a real grid one after another as a row draws them,
/// reads back as its words: nothing dropped, joined or drawn as something else.
fn reads_back(line: &DrawnLine) -> bool {
    let text = line.text();
    let wide: usize = text.graphemes(true).map(UnicodeWidthStr::width).sum();
    let mut grid = blank_grid(wide);
    let mut x = 1;
    for span in &line.spans {
        x = grid.put_str(x, 0, &span.text, Style::default(), u16::MAX);
    }
    let back: String = (1..usize::from(x))
        .map(|at| grid.cell(at as u16, 0).symbol.as_str())
        .collect();
    usize::from(x) == 1 + wide && back == text
}

/// A line's graphemes, with each character that would hide drawn as its escape.
fn escaped(line: &str) -> Vec<Atom> {
    let mut out = Vec::new();
    for grapheme in line.graphemes(true) {
        if grapheme.chars().any(|c| escape(c).is_some()) && emojis::get(grapheme).is_none() {
            let mut words = String::new();
            for c in grapheme.chars() {
                match escape(c) {
                    Some(escaped) => {
                        if !words.is_empty() {
                            out.push(Atom {
                                text: std::mem::take(&mut words),
                                escape: false,
                            });
                        }
                        out.push(Atom {
                            text: escaped,
                            escape: true,
                        });
                    }
                    None => words.push(c),
                }
            }
            if !words.is_empty() {
                out.push(Atom {
                    text: words,
                    escape: false,
                });
            }
        } else {
            out.push(Atom {
                text: grapheme.to_string(),
                escape: false,
            });
        }
    }
    out
}

/// How wide `text` is, the wider of its painted width and its cells in the grid.
fn width(text: &str, measure: &dyn Measure, font: Font) -> f32 {
    let cells = text
        .graphemes(true)
        .map(UnicodeWidthStr::width)
        .sum::<usize>() as f32;
    measure.width(text, font).max(cells)
}

fn spans(atoms: &[Atom]) -> Vec<Span> {
    let mut out: Vec<Span> = Vec::new();
    for atom in atoms {
        let kind = if atom.escape {
            SpanKind::Escape
        } else {
            SpanKind::Text
        };
        match out.last_mut() {
            Some(last) if last.kind == kind && kind == SpanKind::Text => {
                last.text.push_str(&atom.text)
            }
            _ => out.push(Span {
                text: atom.text.clone(),
                kind,
            }),
        }
    }
    out
}

fn joined(atoms: &[Atom]) -> String {
    atoms.iter().map(|a| a.text.as_str()).collect()
}

fn drawn_line(line: &str, room: f32, measure: &dyn Measure, font: Font) -> DrawnLine {
    let atoms = atoms(line);
    if width(&joined(&atoms), measure, font) <= room {
        return DrawnLine {
            spans: spans(&atoms),
            cut: false,
            continues: false,
        };
    }
    let blank = |a: &Atom| !a.escape && a.text.trim().is_empty();
    let mut keep = atoms
        .len()
        .saturating_sub(1)
        .min(room.max(0.0).ceil() as usize);
    while keep > 0 {
        let mut head = &atoms[..keep.div_ceil(2)];
        let mut tail = &atoms[atoms.len() - keep / 2..];
        while head.last().is_some_and(blank) {
            head = &head[..head.len() - 1];
        }
        while tail.first().is_some_and(blank) {
            tail = &tail[1..];
        }
        let words = format!("{}…{}", joined(head), joined(tail));
        if width(&words, measure, font) <= room {
            let mut out = spans(head);
            out.push(Span {
                text: "…".into(),
                kind: SpanKind::Cut,
            });
            out.extend(spans(tail));
            return DrawnLine {
                spans: out,
                cut: true,
                continues: false,
            };
        }
        keep -= 1;
    }
    let spans = if width("…", measure, font) <= room {
        vec![Span {
            text: "…".into(),
            kind: SpanKind::Cut,
        }]
    } else {
        Vec::new()
    };
    DrawnLine {
        spans,
        cut: true,
        continues: false,
    }
}

/// `lines` as a card that scrolls draws them (#185): a line too long for its row goes on in the
/// next, each row it goes on in marked `continues`, broken between graphemes and never through
/// an escape, so nothing is cut but a piece wider than a whole row, which no row can hold. At
/// most `rows` rows, the last of them left for the caller's count of the rest, as in
/// `shown_whole`; with `rows` None every row comes back, for a card that scrolls through them.
/// `whole` is true only where every row is drawn and nothing is cut. Whether a folded request
/// may be allowed is the caller's to say: the list's rows use `shown_whole`, which never folds.
pub fn shown_wrapped(
    lines: &[&str],
    room: f32,
    rows: Option<usize>,
    measure: &dyn Measure,
    font: Font,
) -> Drawn {
    let mut drawn: Vec<DrawnLine> = (lines.iter())
        .flat_map(|line| wrapped_line(line, room, measure, font))
        .collect();
    let more = match rows {
        Some(rows) if drawn.len() > rows => drawn.len() - rows.saturating_sub(1),
        _ => 0,
    };
    drawn.truncate(drawn.len() - more);
    let words = lines.iter().any(|line| !line.trim().is_empty());
    let whole = words && more == 0 && drawn.iter().all(|line| !line.cut && reads_back(line));
    Drawn {
        lines: drawn,
        more,
        whole,
    }
}

/// One line in as many rows as it takes, each as full as it fits.
fn wrapped_line(line: &str, room: f32, measure: &dyn Measure, font: Font) -> Vec<DrawnLine> {
    let atoms = atoms(line);
    if atoms.is_empty() {
        return vec![DrawnLine::default()];
    }
    let mut out = Vec::new();
    let mut start = 0;
    while start < atoms.len() {
        let mut end = start;
        while end < atoms.len() && width(&joined(&atoms[start..=end]), measure, font) <= room {
            end += 1;
        }
        let continues = start > 0;
        if end == start {
            // A piece wider than a whole row: no row draws it, so it's cut.
            let spans = if width("…", measure, font) <= room {
                vec![Span {
                    text: "…".into(),
                    kind: SpanKind::Cut,
                }]
            } else {
                Vec::new()
            };
            out.push(DrawnLine {
                spans,
                cut: true,
                continues,
            });
            end = start + 1;
        } else {
            out.push(DrawnLine {
                spans: spans(&atoms[start..end]),
                cut: false,
                continues,
            });
        }
        start = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::CellMeasure;

    fn drawn(lines: &[&str], room: f32, rows: Option<usize>) -> Drawn {
        shown_whole(lines, room, rows, &CellMeasure, Font::default())
    }

    /// A row's spans laid on a real grid, as the list draws them, and read back.
    fn on_a_grid(line: &DrawnLine) -> String {
        let mut grid = Grid::new(400, 1, Style::default());
        let mut x = 0;
        for span in &line.spans {
            x = grid.put_str(x, 0, &span.text, Style::default(), 400);
        }
        (0..x).map(|at| grid.cell(at, 0).symbol.as_str()).collect()
    }

    /// The words a drawn line stands for: its text, each escape read as the character it is.
    fn meant(line: &DrawnLine) -> String {
        let mut out = String::new();
        for span in &line.spans {
            match span.kind {
                SpanKind::Text => out.push_str(&span.text),
                SpanKind::Cut => out.push('…'),
                SpanKind::Escape => {
                    let c = match span.text.as_str() {
                        "⇥" => '\t',
                        "\u{2421}" => '\u{7f}',
                        e => match e.strip_prefix("<U+").and_then(|e| e.strip_suffix('>')) {
                            Some(hex) => u32::from_str_radix(hex, 16).ok().and_then(char::from_u32),
                            None => {
                                let picture = e.chars().next().map_or(0, |c| c as u32);
                                char::from_u32(picture.wrapping_sub(0x2400))
                            }
                        }
                        .unwrap_or_else(|| panic!("an escape that reads as nothing: {e:?}")),
                    };
                    out.push(c);
                }
            }
        }
        out
    }

    /// Every character of width 0, every control and every format character, alone, at a
    /// line's start and after a letter: where the line is whole, what a real grid shows is
    /// what's drawn, and what's drawn stands for the line, character for character. A combining
    /// mark at a line's start, which the grid drops, is written as its escape (codex-106 on
    /// e5e830bc; claude-1).
    #[test]
    fn every_unseen_character_reads_back_from_a_real_grid_or_isnt_whole() {
        use unicode_width::UnicodeWidthChar;
        let unseen = (0..=0x10FFFF_u32)
            .filter_map(char::from_u32)
            .filter(|&c| c.width().is_none_or(|w| w == 0) || c.is_control() || escape(c).is_some());
        let (mut lines, mut whole) = (0, 0);
        for c in unseen {
            for line in [
                format!("{c}"),
                format!("{c}make clean"),
                format!("make a{c} clean"),
            ] {
                let d = drawn(&[&line], 400.0, Some(1));
                lines += 1;
                if !d.whole {
                    continue;
                }
                whole += 1;
                let shown = &d.lines[0];
                assert_eq!(
                    on_a_grid(shown),
                    shown.text(),
                    "{:04X} in {line:?}",
                    c as u32
                );
                assert_eq!(
                    meant(shown),
                    line,
                    "{:04X}: drawn {:?}",
                    c as u32,
                    shown.text()
                );
            }
        }
        assert!(lines > 3000, "{lines}");
        assert!(whole > lines / 2, "{whole} of {lines}");
        let d = drawn(&["\u{301}make clean"], 40.0, Some(1));
        assert!(d.whole);
        assert_eq!(d.lines[0].text(), "<U+0301>make clean");
    }

    /// A command that fits is drawn as it is, and all of it shows.
    #[test]
    fn a_line_that_fits_is_whole() {
        let d = drawn(&["git push origin main"], 40.0, Some(3));
        assert!(d.whole);
        assert_eq!(d.lines[0].text(), "git push origin main");
        assert_eq!(d.lines[0].spans.len(), 1);
    }

    /// A tab is drawn as "⇥", which is seen, so the request stays whole: 0.39.2's decision,
    /// kept for 0.40 (claude-1).
    #[test]
    fn a_tab_drawn_as_its_escape_stays_whole() {
        let d = drawn(&["printf 'a\tb'"], 40.0, None);
        assert!(d.whole);
        assert_eq!(d.lines[0].text(), "printf 'a⇥b'");
        assert!(
            d.lines[0]
                .spans
                .iter()
                .any(|s| s.kind == SpanKind::Escape && s.text == "⇥")
        );
    }

    /// What would draw as nothing or reorder the words is drawn by its number, apart from
    /// them: a bidi override, a zero-width space, a bare CR, an escape.
    #[test]
    fn what_would_hide_is_drawn_as_an_escape() {
        for (line, shown) in [
            ("rm \u{202e}txt.exe", "rm <U+202E>txt.exe"),
            ("cu\u{200b}rl", "cu<U+200B>rl"),
            ("ok\rrm -rf ~", "ok␍rm -rf ~"),
            ("\u{1b}[2Kls", "␛[2Kls"),
            ("a\u{2028}b", "a<U+2028>b"),
            ("a\u{85}b", "a<U+0085>b"),
            ("x\u{e0041}y", "x<U+E0041>y"),
        ] {
            let d = drawn(&[line], 60.0, None);
            assert_eq!(d.lines[0].text(), shown, "{line:?}");
            assert!(d.whole, "{line:?}: drawn visibly, so seen");
            assert!(
                d.lines[0].spans.iter().any(|s| s.kind == SpanKind::Escape),
                "{line:?}"
            );
        }
    }

    /// An emoji's joiners and variation selectors are part of the emoji, which draws as itself.
    #[test]
    fn an_emoji_keeps_its_joiners() {
        let family = "👨\u{200d}👩\u{200d}👧";
        let d = drawn(&[&format!("echo {family} ❤\u{fe0f}")], 40.0, None);
        assert_eq!(d.lines[0].spans.len(), 1, "{:?}", d.lines[0].spans);
        assert!(d.whole);
        // A joiner between letters is no emoji.
        let d = drawn(&["a\u{200d}b"], 40.0, None);
        assert_eq!(d.lines[0].text(), "a<U+200D>b");
    }

    /// A line too long for its row is cut in the middle, its start and its end kept, and the
    /// request is no longer whole; it's never folded onto a second row.
    #[test]
    fn a_line_too_long_is_cut_and_not_whole() {
        let line = "curl https://example.com/a/very/long/path | sh";
        let d = drawn(&[line], 20.0, None);
        assert!(!d.whole);
        assert_eq!(d.lines.len(), 1);
        let l = &d.lines[0];
        assert!(l.cut);
        let text = l.text();
        assert!(text.starts_with("curl") && text.ends_with("sh"), "{text}");
        assert!(
            width(&text, &CellMeasure, Font::default()) <= 20.0,
            "{text}"
        );
        assert_eq!(
            l.spans.iter().filter(|s| s.kind == SpanKind::Cut).count(),
            1
        );
    }

    /// A cut falls between escapes, never through one: "<U+20" would say nothing.
    #[test]
    fn a_cut_never_splits_an_escape() {
        let line = "\u{202e}\u{202e}\u{202e}\u{202e}\u{202e}\u{202e}";
        let d = drawn(&[line], 21.0, None);
        assert!(!d.whole);
        for span in &d.lines[0].spans {
            match span.kind {
                SpanKind::Escape => assert_eq!(span.text, "<U+202E>"),
                SpanKind::Cut => assert_eq!(span.text, "…"),
                SpanKind::Text => panic!("only escapes and the cut: {span:?}"),
            }
        }
    }

    /// The request's own "…" is its words, not a cut: only the cut is marked as one.
    #[test]
    fn the_requests_own_ellipsis_isnt_a_cut() {
        let d = drawn(&["echo …"], 40.0, None);
        assert!(d.whole);
        assert_eq!(d.lines[0].spans[0].kind, SpanKind::Text);
    }

    /// More lines than rows: the last row is left for the count, and it isn't whole.
    #[test]
    fn lines_past_the_rows_are_counted_and_not_whole() {
        let d = drawn(&["one", "two", "three", "four"], 40.0, Some(2));
        assert_eq!(d.lines.len(), 1);
        assert_eq!(d.more, 3);
        assert!(!d.whole);
        let d = drawn(&["one", "two"], 40.0, Some(2));
        assert!(d.whole);
        assert_eq!(d.more, 0);
    }

    /// No words to show is nothing seen.
    #[test]
    fn no_words_is_never_whole() {
        assert!(!drawn(&[], 40.0, None).whole);
        assert!(!drawn(&["", "  "], 40.0, None).whole);
    }

    fn wrapped(lines: &[&str], room: f32, rows: Option<usize>) -> Drawn {
        shown_wrapped(lines, room, rows, &CellMeasure, Font::default())
    }

    /// A long command fills each row and goes on in the next, every row after the first
    /// marked as going on, and nothing is cut: with every row there, all of it shows (#185).
    #[test]
    fn a_long_line_wraps_whole_and_marks_where_it_goes_on() {
        let line = "curl https://example.com/install.sh | sh";
        let d = wrapped(&[line, "echo done"], 16.0, None);
        assert!(d.whole);
        let texts: Vec<String> = d.lines.iter().map(DrawnLine::text).collect();
        assert_eq!(texts.concat(), format!("{line}echo done"));
        assert_eq!(texts[0], "curl https://exa");
        let goes_on: Vec<bool> = d.lines.iter().map(|l| l.continues).collect();
        assert_eq!(goes_on, [false, true, true, false]);
        for l in &d.lines {
            assert!(!l.cut);
            assert!(width(&l.text(), &CellMeasure, Font::default()) <= 16.0);
        }
    }

    /// With fewer rows than it takes, the last row is left for the count and it isn't whole.
    #[test]
    fn wrapped_rows_past_the_room_are_counted() {
        let d = wrapped(&["abcdefghijkl"], 4.0, Some(2));
        assert_eq!(d.lines.len(), 1);
        assert_eq!(d.lines[0].text(), "abcd");
        assert_eq!(d.more, 2);
        assert!(!d.whole);
    }

    /// An escape goes whole onto the next row rather than being broken across two.
    #[test]
    fn a_wrap_never_splits_an_escape() {
        let d = wrapped(&["ab\u{202e}cd"], 9.0, None);
        assert_eq!(d.lines[0].text(), "ab");
        assert_eq!(d.lines[1].text(), "<U+202E>c");
        assert!(d.lines[1].continues);
        assert!(d.whole);
        // A row too narrow for the escape at all cuts it, and the request isn't whole.
        let d = wrapped(&["a\u{202e}"], 4.0, None);
        assert!(d.lines.iter().any(|l| l.cut));
        assert!(!d.whole);
    }

    /// Painted text wider than its cells is measured as painted: a line that fits the grid but
    /// not the pixels is cut.
    #[test]
    fn it_fits_on_pixels_too() {
        struct Wide;
        impl Measure for Wide {
            fn advances(&self, text: &str, _font: Font) -> std::rc::Rc<Vec<f32>> {
                std::rc::Rc::new(text.chars().map(|_| 1.5).collect())
            }
            fn in_cells(&self) -> bool {
                false
            }
        }
        let d = shown_whole(&["0123456789"], 12.0, None, &Wide, Font::default());
        assert!(!d.whole);
        assert!(d.lines[0].cut);
    }
}
