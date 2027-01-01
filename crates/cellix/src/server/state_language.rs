//! What one window is owed by language servers, and the fixes it was offered last.

use cellix_lang::lsp::Fix;
use std::time::{Duration, Instant};

use cellix_wire::state::{Change, Hint, LanguageAnswer, LanguageAsk, Lines, ObjectId};

use crate::app::App;
use crate::app::state_language::Answer;

/// Asks still out that a window waits for, the oldest forgotten: a server that never answers
/// one holds nothing.
const KEPT: usize = 16;

#[derive(Debug, Default)]
pub(super) struct Language {
    /// The window's minor knows these.
    pub on: bool,
    owed: Vec<Owed>,
    offered: Option<(u64, ObjectId, u64, Vec<Fix>)>,
}

#[derive(Debug)]
struct Owed {
    tag: u64,
    serial: u64,
    id: ObjectId,
    revision: u64,
    word: String,
}

impl Language {
    pub fn ask(
        &mut self,
        app: &mut App,
        (id, revision, serial): (ObjectId, u64, u64),
        at: u64,
        ask: &LanguageAsk,
    ) -> Result<(), String> {
        let tag = app.state_ask_language(id, at, ask)?;
        let word = (app.state_buffer(id))
            .filter(|_| *ask == LanguageAsk::References)
            .map(|b| {
                let (start, end) = b.word_at(b.rope().byte_to_char(at as usize));
                b.rope().slice(start..end).to_string()
            });
        if self.owed.len() == KEPT {
            self.owed.remove(0);
        }
        self.owed.push(Owed {
            tag,
            serial,
            id,
            revision,
            word: word.unwrap_or_default(),
        });
        Ok(())
    }

    /// The answers that have come since.
    pub fn changes(&mut self, app: &App) -> Vec<Change> {
        let mut changes = Vec::new();
        let mut waiting = Vec::new();
        for owed in std::mem::take(&mut self.owed) {
            let Some(reply) = app.state_language.iter().find(|r| r.tag == owed.tag) else {
                waiting.push(owed);
                continue;
            };
            let result = reply.result.clone().map(|answer| match answer {
                Answer::Hover(text) => LanguageAnswer::Hover(text),
                Answer::References(hits, limited) => LanguageAnswer::References {
                    word: owed.word,
                    hits,
                    limited,
                },
                Answer::Signature(found) => LanguageAnswer::Signature(found),
                Answer::Hints(_) => LanguageAnswer::Hover(String::new()),
                Answer::Renamed(words) => LanguageAnswer::Renamed(words),
                Answer::Fixes(fixes) => {
                    let titles = fixes.iter().map(|(title, _)| title.clone()).collect();
                    self.offered = Some((owed.serial, owed.id, owed.revision, fixes));
                    LanguageAnswer::Fixes(titles)
                }
            });
            changes.push(Change::Language {
                serial: owed.serial,
                result,
            });
        }
        self.owed = waiting;
        changes
    }

    pub fn apply(
        &mut self,
        app: &mut App,
        id: ObjectId,
        serial: u64,
        index: u32,
    ) -> Result<String, String> {
        let gone = "Those fixes are gone. Ask for them again";
        let (_, _, revision, mut fixes) = (self.offered.take())
            .filter(|(from, of, ..)| (*from, *of) == (serial, id))
            .ok_or(gone)?;
        let index = index as usize;
        if index >= fixes.len() {
            return Err(gone.into());
        }
        app.state_apply_fix(id, revision, fixes.swap_remove(index))
    }
}

/// How long an ask for hints is waited for before the next goes: a server that never answers
/// one still gets the next.
const PATIENCE: Duration = Duration::from_secs(5);
/// The most lines asked about at once. Panes further apart than this get the first's.
const MOST_LINES: u32 = 2_000;

/// A watched document's hints: what was asked last, and what the window holds.
#[derive(Debug, Default)]
pub(super) struct Hinted {
    /// The revision, lines and whether the server had settled.
    asked: Option<(u64, Lines, bool)>,
    out: Option<(u64, Instant)>,
    held: Option<(u64, Vec<Hint>)>,
}

impl Hinted {
    /// Asks for the hints of the lines watched, one ask at a time, once for each text.
    pub fn ask(&mut self, app: &mut App, id: ObjectId, interest: &[Lines]) {
        let Some(settled) = app.state_hints(id) else {
            (self.asked, self.out) = (None, None);
            return;
        };
        if self.out.is_some_and(|(_, at)| at.elapsed() < PATIENCE) {
            return;
        }
        let Some(revision) = app.state_buffer(id).map(cellix_core::Buffer::revision) else {
            return;
        };
        let Some(first) = interest.iter().min_by_key(|r| r.start) else {
            return;
        };
        let end = (interest.iter().map(|r| r.end))
            .filter(|end| end - first.start <= MOST_LINES)
            .max();
        let lines = Lines::new(first.start, end.unwrap_or(first.start + MOST_LINES));
        let covered = self.asked.is_some_and(|(of, had, was)| {
            of == revision && was == settled && had.start <= lines.start && lines.end <= had.end
        });
        if covered {
            return;
        }
        self.asked = Some((revision, lines, settled));
        self.out = (app.state_ask_hints(id, lines)).map(|tag| (tag, Instant::now()));
    }

    /// What the window is to hold instead, where that's something else: its own copy moves
    /// with its edits, so hints of the text as it is are all it's sent.
    pub fn change(&mut self, app: &App, id: ObjectId, holds: Option<u64>) -> Option<Change> {
        // One of text the window doesn't hold yet waits for it.
        let now = app.state_buffer(id).map(cellix_core::Buffer::revision);
        let revision = holds.filter(|holds| Some(*holds) == now)?;
        let hints = if self.asked.is_none() {
            // Turned off, or no server now.
            self.held.as_ref().filter(|(_, held)| !held.is_empty())?;
            Vec::new()
        } else {
            let (tag, _) = self.out?;
            let reply = app.state_language.iter().find(|r| r.tag == tag)?;
            self.out = None;
            match &reply.result {
                Ok(Answer::Hints(Some(hints))) => hints.clone(),
                _ => return None,
            }
        };
        if (self.held.as_ref()).is_some_and(|(of, held)| *of == revision && *held == hints) {
            return None;
        }
        self.held = Some((revision, hints.clone()));
        Some(Change::Hints {
            id,
            revision,
            hints,
        })
    }
}
