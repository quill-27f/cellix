//! Where a hunk of a diff stands in what git's index holds of its file, and the index's text
//! with that hunk taken in. A hunk goes in at the very lines it was drawn for: a patch handed to
//! git may be moved to another block that reads the same, and stage that one instead (#134).

use std::collections::BTreeSet;

use crate::review::Hunk;

/// Offsets followed at once in the index before it's called unclear: a file of one line repeated
/// could otherwise match in as many ways as it has lines.
const WAYS_MOST: usize = 64;

/// Where a hunk stands in the index's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Its new lines are there already.
    Staged,
    /// Its old lines are there, from this line on.
    At(usize),
    /// Neither, or more than one place could be meant.
    Unclear,
}

/// The two texts of a diff, as lines with their endings, and its hunks.
struct Lines<'a> {
    old: Vec<&'a str>,
    new: Vec<&'a str>,
    index: Vec<&'a str>,
    hunks: &'a [Hunk],
}

fn lines(text: &str) -> Vec<&str> {
    text.split_inclusive('\n').collect()
}

impl<'a> Lines<'a> {
    fn before(&self, hunk: usize) -> Option<&[&'a str]> {
        let h = self.hunks.get(hunk)?;
        self.old.get(h.old_start..h.old_start + h.old_len)
    }

    fn after(&self, hunk: usize) -> Option<&[&'a str]> {
        let h = self.hunks.get(hunk)?;
        self.new.get(h.new_start..h.new_start + h.new_len)
    }

    /// What stands unchanged before hunk `hunk`, from the one before it, or after the last.
    fn between(&self, hunk: usize) -> Option<&[&'a str]> {
        let from = match hunk.checked_sub(1) {
            Some(before) => self.hunks.get(before).map(|h| h.old_start + h.old_len)?,
            None => 0,
        };
        let to = self.hunks.get(hunk).map_or(self.old.len(), |h| h.old_start);
        self.old.get(from..to)
    }

    /// The line after `part`, where it stands in the index at `at`.
    fn past(&self, at: usize, part: &[&str]) -> Option<usize> {
        let end = at + part.len();
        (self.index.get(at..end) == Some(part)).then_some(end)
    }

    /// Where each hunk stands, the index being the old text with some of the hunks taken in and
    /// nothing else: each hunk's lines followed from the top to the very end. None where it holds
    /// anything else.
    fn by_hunks(&self) -> Option<Vec<Stands>> {
        // The index's line each hunk could start at, and each way on from there.
        let mut starts: BTreeSet<usize> = self.past(0, self.between(0)?).into_iter().collect();
        let mut ways: Vec<Vec<(usize, bool, usize)>> = Vec::new();
        for h in 0..self.hunks.len() {
            let mut from_here = Vec::new();
            for &at in &starts {
                for (part, staged) in [(self.before(h)?, false), (self.after(h)?, true)] {
                    let next = self.past(at, part);
                    if let Some(next) = next.and_then(|at| self.past(at, self.between(h + 1)?)) {
                        from_here.push((at, staged, next));
                    }
                }
            }
            starts = from_here.iter().map(|(.., next)| *next).collect();
            if starts.len() > WAYS_MOST {
                return None;
            }
            ways.push(from_here);
        }
        // Back from the end: only the ways that reach it count.
        let mut reach = BTreeSet::from([self.index.len()]);
        let mut places = vec![Stands::Unclear; self.hunks.len()];
        for (h, from_here) in ways.iter().enumerate().rev() {
            let live = from_here.iter().filter(|(.., next)| reach.contains(next));
            let live: Vec<_> = live.copied().collect();
            if let [(at, staged, _)] = live.as_slice() {
                places[h] = if *staged {
                    Stands::Staged
                } else {
                    Stands::At(*at)
                };
            }
            reach = live.iter().map(|(at, ..)| *at).collect();
        }
        (!reach.is_empty()).then_some(places)
    }
}

/// Where hunk `hunk` of the diff of `old` and `new` stands in `index`, the text git's index holds
/// of the file.
pub fn stands(old: &str, new: &str, hunks: &[Hunk], hunk: usize, index: &str) -> Stands {
    if hunk >= hunks.len() {
        return Stands::Unclear;
    }
    if index == new {
        return Stands::Staged;
    }
    if index == old {
        return Stands::At(hunks[hunk].old_start);
    }
    Kept::locations(None, old, new, hunks, index)[hunk]
}

#[cfg(test)]
fn staged_with(old: &str, new: &str, hunks: &[Hunk], hunk: usize, index: &str) -> Option<String> {
    Kept::prepare(None, old, new, hunks, hunk, index).map(|p| p.0)
}

/// The exact text from the last successful Keep in this Review, with each
/// replacement located in its base. This lets another hunk be kept even if the
/// first was edited again. Never infer these ranges from arbitrary index text.
#[derive(Clone, Debug)]
pub struct Kept {
    base: String,
    written: String,
    spans: Vec<(usize, usize, usize)>,
}

impl Kept {
    fn places(&self, h: &Hunk, put: &[&str], held: &[&str]) -> Stands {
        let mut at = h.old_start;
        for &(from, old_len, new_len) in &self.spans {
            if from == h.old_start && old_len == h.old_len {
                return if held.get(at..at + new_len) == Some(put) {
                    Stands::Staged
                } else {
                    Stands::Unclear
                };
            }
            if from + old_len <= h.old_start {
                at = at - old_len + new_len;
            } else if h.old_start + h.old_len > from {
                return Stands::Unclear;
            }
        }
        Stands::At(at)
    }

    fn matches(&self, old: &str, index: &str) -> bool {
        self.base == old && self.written == index
    }

    /// All the hunk positions for one reading. Split each file once and trace
    /// the paths through a partially staged index just once, even for a long diff.
    pub fn locations(
        previous: Option<&Self>,
        old: &str,
        new: &str,
        hunks: &[Hunk],
        index: &str,
    ) -> Vec<Stands> {
        if let Some(known) = previous.filter(|k| k.matches(old, index)) {
            let (new, held) = (lines(new), lines(index));
            return hunks
                .iter()
                .map(|h| {
                    new.get(h.new_start..h.new_start + h.new_len)
                        .map_or(Stands::Unclear, |put| known.places(h, put, &held))
                })
                .collect();
        }
        if index == new {
            return vec![Stands::Staged; hunks.len()];
        }
        if index == old {
            return hunks.iter().map(|h| Stands::At(h.old_start)).collect();
        }
        Lines {
            old: lines(old),
            new: lines(new),
            index: lines(index),
            hunks,
        }
        .by_hunks()
        .unwrap_or_else(|| vec![Stands::Unclear; hunks.len()])
    }

    pub fn location(
        previous: Option<&Self>,
        old: &str,
        new: &str,
        hunks: &[Hunk],
        hunk: usize,
        index: &str,
    ) -> Stands {
        let Some(h) = hunks.get(hunk) else {
            return Stands::Unclear;
        };
        if let Some(known) = previous.filter(|k| k.matches(old, index)) {
            let new = lines(new);
            if let Some(put) = new.get(h.new_start..h.new_start + h.new_len) {
                return known.places(h, put, &lines(index));
            }
        }
        stands(old, new, hunks, hunk, index)
    }

    /// Build the complete replacement and a record to retain only after Git
    /// accepted it. A pre-existing partial index needs a full match by hunks.
    pub fn prepare(
        previous: Option<&Self>,
        old: &str,
        new: &str,
        hunks: &[Hunk],
        hunk: usize,
        index: &str,
    ) -> Option<(String, Option<Self>)> {
        let previous = previous.filter(|k| k.matches(old, index));
        let at = match Self::location(previous, old, new, hunks, hunk, index) {
            Stands::At(at) => at,
            Stands::Staged => return Some((index.to_string(), previous.cloned())),
            Stands::Unclear => return None,
        };
        let h = hunks.get(hunk)?;
        let (held, new) = (lines(index), lines(new));
        let put = new.get(h.new_start..h.new_start + h.new_len)?;
        let before = lines(old);
        if held.get(at..at + h.old_len)? != before.get(h.old_start..h.old_start + h.old_len)? {
            return None;
        }
        let text = [held.get(..at)?, put, held.get(at + h.old_len..)?]
            .concat()
            .concat();
        let kept = (index == old || previous.is_some()).then(|| {
            let mut spans = previous.map(|k| k.spans.clone()).unwrap_or_default();
            spans.push((h.old_start, h.old_len, h.new_len));
            spans.sort_unstable();
            Self {
                base: old.into(),
                written: text.clone(),
                spans,
            }
        });
        Some((text, kept))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hunk(old_start: usize, old_len: usize, new_start: usize, new_len: usize) -> Hunk {
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
        }
    }

    #[test]
    fn all_hunk_positions_follow_the_partial_index_and_the_previous_keep() {
        let hunks = [hunk(0, 1, 0, 2), hunk(2, 1, 3, 1)];
        let old = "a\nb\nc\n";
        let new = "A\nmore\nb\nC\n";
        let (index, kept) = Kept::prepare(None, old, new, &hunks, 0, old).unwrap();
        let kept = kept.unwrap();
        for previous in [None, Some(&kept)] {
            assert_eq!(
                Kept::locations(previous, old, new, &hunks, &index),
                [Stands::Staged, Stands::At(3)]
            );
        }
        let edited = new.replace("more", "edited");
        assert_eq!(
            Kept::locations(Some(&kept), old, &edited, &hunks, &index),
            [Stands::Unclear, Stands::At(3)]
        );
        assert_eq!(
            Kept::locations(None, old, &edited, &hunks, &index),
            [Stands::Unclear; 2]
        );
    }

    /// Two blocks that read the same, only the first changed: once it's staged, the second is
    /// never taken for it (codex-review on #134's Keep).
    #[test]
    fn a_staged_hunk_is_never_found_again_in_a_block_that_reads_the_same() {
        let block = "a\nb\nc\nOLD\nd\ne\nf\n";
        let old = format!("one\n{block}two\n{block}three\n");
        let new = old.replacen("OLD", "NEW", 1);
        let hunks = [hunk(1, 7, 1, 7)];
        assert_eq!(stands(&old, &new, &hunks, 0, &old), Stands::At(1));
        assert_eq!(stands(&old, &new, &hunks, 0, &new), Stands::Staged);
        assert_eq!(staged_with(&old, &new, &hunks, 0, &old), Some(new.clone()));
        assert_eq!(staged_with(&old, &new, &hunks, 0, &new), Some(new.clone()));
        // Something else staged as well: which of the two is meant can't be told.
        let index = old.replace("three", "3");
        assert_eq!(staged_with(&old, &new, &hunks, 0, &index), None);
    }

    /// A hunk above, staged, moves the one below by the lines it added.
    #[test]
    fn a_hunk_is_placed_past_the_ones_staged_above_it() {
        let old = "x\ny\nz\nm\nn\no\n";
        let new = "x\n+\n+\ny\nz\nm\nn\nO\n";
        let hunks = [hunk(0, 2, 0, 4), hunk(4, 2, 6, 2)];
        let index = "x\n+\n+\ny\nz\nm\nn\no\n";
        assert_eq!(stands(old, new, &hunks, 1, index), Stands::At(6));
        assert_eq!(
            staged_with(old, new, &hunks, 1, index).as_deref(),
            Some(new)
        );
        assert_eq!(stands(old, new, &hunks, 0, index), Stands::Staged);
        // Only the second staged: the first still goes in over it.
        let index = "x\ny\nz\nm\nn\nO\n";
        assert_eq!(
            staged_with(old, new, &hunks, 0, index).as_deref(),
            Some(new)
        );
    }

    #[test]
    fn unrelated_staged_text_is_never_an_anchor_for_a_hunk() {
        let hunks = [hunk(0, 1, 0, 1), hunk(3, 3, 3, 4)];
        let old = "top\n1\n2\n3\n4\nend\n";
        let new = "TOP\n1\n2\n3\n4\nend\nmore\n";
        for held in ["Top\n1\n2\n3\n4\nend\n", "3\n4\nend\nTop\n1\n2\n"] {
            assert_eq!(staged_with(old, new, &hunks, 1, held), None);
        }
    }

    /// Endings are lines' own: with or without a newline at the end, and CRLF, are other lines.
    #[test]
    fn a_line_with_another_ending_is_another_line() {
        let hunks = [hunk(0, 1, 0, 1)];
        for (old, new) in [("a", "a\n"), ("a\n", "a"), ("a\n", "a\r\n")] {
            assert_eq!(stands(old, new, &hunks, 0, old), Stands::At(0));
            assert_eq!(stands(old, new, &hunks, 0, new), Stands::Staged);
            assert_eq!(staged_with(old, new, &hunks, 0, old).as_deref(), Some(new));
        }
        assert_eq!(stands("a\n", "a\r\n", &hunks, 0, "a"), Stands::Unclear);
    }

    /// A new file and one deleted: nothing, and all of it.
    #[test]
    fn a_whole_file_is_a_hunk() {
        let made = [hunk(0, 0, 0, 2)];
        assert_eq!(
            staged_with("", "x\ny\n", &made, 0, "").as_deref(),
            Some("x\ny\n")
        );
        assert_eq!(stands("", "x\ny\n", &made, 0, "x\ny\n"), Stands::Staged);
        assert_eq!(stands("", "x\ny\n", &made, 0, "other\n"), Stands::Unclear);
        let gone = [hunk(0, 2, 0, 0)];
        assert_eq!(
            staged_with("x\ny\n", "", &gone, 0, "x\ny\n").as_deref(),
            Some("")
        );
        assert_eq!(stands("x\ny\n", "", &gone, 0, ""), Stands::Staged);
    }
}
