//! What one window is owed by language servers, and the fixes it was offered last.

use cellix_lang::lsp::Fix;
use cellix_wire::state::{Change, LanguageAnswer, LanguageAsk, ObjectId};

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
