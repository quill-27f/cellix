//! Text broken into rows that fit a width, as every client sets a paragraph (#115).

use cellix_render::{Font, Measure};

/// How wide a stretch of a paragraph's letters is, from the advances the whole of it was
/// measured to: `from` and `count` are in letters.
pub fn stretch(advances: &[f32], from: usize, count: usize) -> f32 {
    let end = (from + count).min(advances.len());
    advances[from.min(end)..end].iter().sum()
}

/// Breaks text into rows no wider than `width`, at spaces, and a word wider than a row
/// between its letters: after a `/`, `?` or `&` where one fills at least half the row, else
/// after a `=`, `-`, `_` or `.` that does, as an address or a path reads best, else where the
/// row is full.
///
/// A paragraph is measured once, whole, and its rows are sums of that. Measuring each row
/// again as it grew by a word asked for a different string per word, and a long list of
/// comments then held more strings than the measure remembers, so every frame shaped all
/// of them afresh: two thirds of a second for three hundred comments.
pub fn wrap(text: &str, width: f32, measure: &dyn Measure) -> Vec<String> {
    wrap_in(text, width, Font::default(), measure)
}

/// The same for words set in `font`, as a quiet paragraph smaller than the interface's is.
/// It breaks where `wrap_spans` does, without the spaces at a row's ends.
pub fn wrap_in(text: &str, width: f32, font: Font, measure: &dyn Measure) -> Vec<String> {
    let mut rows = Vec::new();
    for paragraph in text.lines() {
        let advances = measure.advances(paragraph, font);
        let chars: Vec<char> = paragraph.chars().collect();
        let mut from = 0;
        for start in row_breaks(&chars, &advances, width)
            .into_iter()
            .chain([chars.len()])
        {
            let row: String = chars[from..start].iter().collect();
            rows.push(row.trim_matches(' ').to_string());
            from = start;
        }
    }
    rows
}

/// What a word wider than a row may break after: first what parts a path's or an address's
/// pieces, then what parts the words inside them. With `_` as good as `/`, a path broke inside
/// a folder's name with the folder's end in reach.
const BREAK_AFTER: [&[char]; 2] = [&['/', '?', '&'], &['=', '-', '_', '.']];

/// Where a paragraph's rows after its first start, as indices of its letters: at a word that
/// doesn't fit beside those before it, the spaces before it staying at the row's end, and
/// inside a word wider than the row. `advances` are its letters' widths.
pub fn row_breaks(chars: &[char], advances: &[f32], width: f32) -> Vec<usize> {
    let wide_of = |from: usize, to: usize| stretch(advances, from, to.saturating_sub(from));
    let mut starts = Vec::new();
    // Where the row starts, how wide it is so far with the spaces after its words, and where
    // the word being placed starts.
    let (mut row, mut wide, mut at) = (0, 0.0, 0);
    while at <= chars.len() {
        let end = (at..chars.len())
            .find(|&i| chars[i] == ' ')
            .unwrap_or(chars.len());
        let worded = chars[row..at].iter().any(|c| *c != ' ');
        if worded && wide + wide_of(at, end) > width {
            starts.push(at);
            (row, wide) = (at, 0.0);
        }
        // A word wider than what's left of the row fills it and goes on in the next.
        let mut from = at;
        while end - from > 1 && wide + wide_of(from, end) > width {
            let cut = cut_word(chars, advances, (from, end), width - wide);
            starts.push(cut);
            (row, wide, from) = (cut, 0.0, cut);
        }
        wide += wide_of(from, end) + wide_of(end, end + 1);
        at = end + 1;
    }
    starts
}

/// Where to break the letters from `from` to `end`, which don't fit in `room`: after the
/// last of the first of `BREAK_AFTER` that fills at least half of what fits, then the second,
/// not inside a run of them nor right after a `://`, else after the last letter that fits,
/// and never before the first.
fn cut_word(chars: &[char], advances: &[f32], (from, end): (usize, usize), room: f32) -> usize {
    let mut fit = from;
    let mut used = 0.0;
    while fit < end {
        let next = advances.get(fit).copied().unwrap_or(0.0);
        if used + next > room {
            break;
        }
        used += next;
        fit += 1;
    }
    let fit = fit.clamp(from + 1, end - 1);
    let mark = |c: char| BREAK_AFTER.iter().any(|marks| marks.contains(&c));
    let allowed = |at: usize, marks: &[char]| {
        marks.contains(&chars[at - 1])
            && !mark(chars[at])
            && !(at >= from + 3 && chars[at - 3..at] == [':', '/', '/'])
    };
    let half = from + (fit - from).div_ceil(2);
    (BREAK_AFTER.iter())
        .find_map(|marks| {
            (half.max(from + 1)..=fit)
                .rev()
                .find(|&at| allowed(at, marks))
        })
        .unwrap_or(fit)
}
