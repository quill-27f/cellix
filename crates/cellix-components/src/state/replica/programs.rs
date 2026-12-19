//! A window's copy of a program it watches (1.23): its head and the lines it holds, each by
//! the number the head gives it, so nothing it holds moves when the program's output scrolls.

use std::collections::BTreeMap;

use cellix_wire::state::Lines;
use cellix_wire::state::program::{Found, Head, Line, Placed, Row};

/// One program as held.
#[derive(Clone, Debug, Default)]
pub struct Prog {
    pub head: Head,
    /// Whether the head came from the server, or stands in until it does.
    pub known: bool,
    /// The newest watch sent for it.
    pub generation: u32,
    lines: BTreeMap<u32, Row>,
    /// Lines the newest watch asked for that haven't come yet.
    coming: Vec<Lines>,
    /// Lines past the screen the newest watch keeps: the server compares only these and the
    /// screen's, so no others are held.
    kept: Vec<Lines>,
    /// What Find found last, in the epoch it was found in.
    pub found: Option<(u32, Vec<Found>)>,
    /// The pictures it shows.
    pub placed: Vec<Placed>,
}

impl Prog {
    pub(super) fn new(head: Head) -> Self {
        Self {
            head,
            known: true,
            ..Self::default()
        }
    }

    /// One watched and not yet sent.
    pub(super) fn unknown() -> Self {
        Self::default()
    }

    /// Takes over what the watch of `old`, the copy this one replaces, keeps and has coming,
    /// unless the numbering changed under it, as the server does.
    pub(super) fn follow(&mut self, old: &Prog) {
        if !old.known || old.head.epoch == self.head.epoch {
            self.kept = old.kept.clone();
            self.coming = old.coming.clone();
        }
        self.generation = old.generation;
        self.trim();
    }

    /// The lines its head numbers: its history and its screen.
    pub fn numbered(&self) -> Lines {
        let head = &self.head;
        Lines::new(
            head.base.saturating_sub(head.history),
            head.base.saturating_add(u32::from(head.rows)),
        )
    }

    /// Its screen's lines.
    pub fn screen(&self) -> Lines {
        let head = &self.head;
        Lines::new(head.base, head.base.saturating_add(u32::from(head.rows)))
    }

    /// Line `at`, if held.
    pub fn line(&self, at: u32) -> Option<&Row> {
        self.lines.get(&at)
    }

    /// Whether `line` was asked for by the newest watch and is on its way.
    pub fn coming(&self, line: u32) -> bool {
        self.coming.iter().any(|c| c.contains(line))
    }

    /// Lines held.
    pub fn held(&self) -> usize {
        self.lines.len()
    }

    /// The lines of `range` not held, as runs.
    pub(super) fn missing(&self, range: Lines) -> Vec<Lines> {
        let mut out: Vec<Lines> = Vec::new();
        for at in range.start..range.end {
            if self.lines.contains_key(&at) {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.end == at => last.end = at + 1,
                _ => out.push(Lines::new(at, at + 1)),
            }
        }
        out
    }

    /// Keeps `keep` and the screen from now, and lets go of other lines.
    pub(super) fn evict(&mut self, keep: &[Lines]) {
        self.kept = keep.to_vec();
        self.trim();
    }

    /// Lets go of the lines outside what it keeps and the screen, and of those its head
    /// doesn't number.
    fn trim(&mut self) {
        let (screen, numbered, kept) = (self.screen(), self.numbered(), &self.kept);
        self.lines.retain(|at, _| {
            numbered.contains(*at) && (screen.contains(*at) || kept.iter().any(|k| k.contains(*at)))
        });
    }

    pub(super) fn ask(&mut self, need: Vec<Lines>) {
        self.coming = need;
    }

    /// Takes a new head: every line held goes when the numbering starts again, and the lines
    /// it no longer numbers go in any case.
    pub(super) fn take_head(&mut self, head: Head) {
        let again = !self.known || head.epoch != self.head.epoch;
        self.head = head;
        self.known = true;
        if again {
            // What it kept was numbered otherwise: the window watches again by these numbers.
            self.lines.clear();
            self.kept.clear();
            self.found = None;
        } else {
            self.trim();
        }
        let numbered = self.numbered();
        for coming in &mut self.coming {
            *coming = Lines::new(
                coming.start.max(numbered.start),
                coming.end.min(numbered.end),
            );
        }
        self.coming.retain(|c| !c.is_empty());
    }

    /// Takes lines its head numbers; one it doesn't is a mistake on the server's side.
    pub(super) fn take(&mut self, lines: Vec<Line>) -> Result<(), String> {
        let numbered = self.numbered();
        if let Some(bad) = lines.iter().find(|l| !numbered.contains(l.at)) {
            return Err(format!(
                "line {} outside {}..{}",
                bad.at, numbered.start, numbered.end
            ));
        }
        for line in lines {
            // What's still coming, either side of the line.
            let at = line.at;
            self.coming = (self.coming.drain(..))
                .flat_map(|c| {
                    if c.contains(at) {
                        vec![Lines::new(c.start, at), Lines::new(at + 1, c.end)]
                    } else {
                        vec![c]
                    }
                })
                .filter(|c| !c.is_empty())
                .collect();
            self.lines.insert(line.at, line.row);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
