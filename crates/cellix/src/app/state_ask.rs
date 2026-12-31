//! One running side question per connection. Only the reusable conversation
//! belongs to the project. Its owner disappears even on an abrupt disconnect.
use super::{
    App,
    side::{About, Phase, Side},
};
use cellix_wire::{
    ask::{Answer, Ask, Event, PIECE, QUESTION, SELECTION},
    state::{Act, Change, ObjectId},
};
use std::sync::{Arc, Weak};

#[derive(Default)]
pub(super) struct Runs(Vec<(String, Weak<()>, bool)>);

impl Runs {
    pub fn claim(&mut self, file: &str, state: bool) -> (Arc<()>, bool) {
        self.0.retain(|(_, handle, _)| handle.strong_count() > 0);
        let busy = self.busy(file);
        let handle = Arc::new(());
        self.0.push((file.into(), Arc::downgrade(&handle), state));
        (handle, busy)
    }

    fn busy(&self, file: &str) -> bool {
        self.0
            .iter()
            .any(|(path, handle, _)| path == file && handle.strong_count() > 0)
    }

    fn full(&self) -> bool {
        self.0
            .iter()
            .filter(|(_, handle, state)| *state && handle.strong_count() > 0)
            .count()
            >= 4
    }
}

struct Turn {
    file: ObjectId,
    serial: u64,
    revision: u64,
    side: Side,
    sent: String,
    doing: String,
    done: bool,
}

#[derive(Default)]
pub(crate) struct StateAsk {
    turn: Option<Turn>,
    offered: Option<(ObjectId, u64, String)>,
}

impl std::fmt::Debug for StateAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("StateAsk")
            .field(&self.turn.as_ref().map(|t| t.serial))
            .finish()
    }
}

fn bounded(words: &str) -> String {
    words[..words.floor_char_boundary(PIECE.min(words.len()))].into()
}

impl StateAsk {
    pub fn cancel(&mut self, id: ObjectId, turn: u64) -> Result<(), String> {
        if self
            .turn
            .as_ref()
            .is_some_and(|t| t.file == id && t.serial == turn)
        {
            self.turn = None;
            Ok(())
        } else {
            Err("That question is no longer open".into())
        }
    }

    pub fn act(&mut self, app: &mut App, act: &Act, ask: Ask) -> Result<Change, String> {
        let file = act.target;
        let serial = act.serial;
        let answer = |event| {
            Ok(Change::Ask(Answer {
                turn: serial,
                event,
            }))
        };
        let index = app.state_index(file).ok_or("That file was closed")?;
        app.state_in_view(index)?;
        let question = match &ask {
            Ask::Integrations => {
                app.state_set_up_agents();
                return answer(Event::Done);
            }
            Ask::Open { turn, address } => {
                let Some(t) = self
                    .turn
                    .as_ref()
                    .filter(|t| t.serial == *turn && t.file == file)
                else {
                    return Err("That answer is no longer open".into());
                };
                if address.len() > PIECE
                    || !cellix_components::links::web_address(address)
                    || !crate::threads::web_spans(&t.sent)
                        .iter()
                        .any(|&(s, e)| t.sent.get(s..e) == Some(address))
                {
                    return Err("That link is no longer in the answer".into());
                }
                app.open_page(address.clone());
                return answer(Event::Done);
            }
            Ask::Comment { turn } => {
                let t = self
                    .turn
                    .as_mut()
                    .filter(|t| {
                        t.serial == *turn
                            && t.file == file
                            && t.done
                            && t.side.phase == Phase::Answered
                    })
                    .ok_or("That answer is no longer open")?;
                let buffer = &app.editors[index].buffer;
                let changed = "The selection changed. Select the words again";
                let About::Page {
                    editor, file: path, ..
                } = &mut t.side.about
                else {
                    return Err(changed.into());
                };
                if buffer.revision() != t.revision
                    || buffer.path().is_none_or(|p| app.relative(p) != *path)
                {
                    return Err(changed.into());
                }
                *editor = index;
                let id = app.record_answer(&t.side).ok_or(changed)?;
                self.turn = None;
                return answer(Event::Comment(id));
            }
            Ask::Agent => {
                let cli = app.side_cli();
                self.offered = cli
                    .ok()
                    .filter(|cli| cli.copies())
                    .and_then(|_| app.copyable_session())
                    .map(|id| (file, serial, id));
                return answer(Event::Agent {
                    cli,
                    copy: self.offered.is_some(),
                });
            }
            Ask::Start { question, .. } | Ask::Follow { question, .. } => question,
        };
        if question.len() > QUESTION {
            return Err("Shorten the question to 8 KiB or less".into());
        }
        if self.turn.as_ref().is_some_and(|t| t.side.running.is_some()) {
            return Err("A question is already running".into());
        }
        if app.side_runs.full() {
            return Err("Four questions are running. Wait for one to finish".into());
        }
        let mut revision = act.revision;
        let mut side = match &ask {
            Ask::Start {
                from, to, copy_of, ..
            } => {
                let buffer = &app.editors[index].buffer;
                let path = buffer
                    .path()
                    .ok_or("Save the file first, so the agent can read it")?;
                let rope = buffer.rope();
                let changed = "The selection changed. Select the words again";
                if to.saturating_sub(*from) > SELECTION {
                    return Err("Select at most 1 MiB to ask about".into());
                }
                if act.revision != buffer.revision() || from >= to || *to > rope.len_bytes() as u64
                {
                    return Err(changed.into());
                }

                let at = |b: u64| {
                    let c = rope.byte_to_char(b as usize);
                    (rope.char_to_byte(c) == b as usize)
                        .then_some(c)
                        .ok_or(changed)
                };
                let range = (at(*from)?, at(*to)?);
                let quote = rope.slice(range.0..range.1).to_string();
                if quote.trim().is_empty() {
                    return Err("Select the words to ask about".into());
                }
                let mut side = app.side_for(
                    About::Page {
                        editor: index,
                        range,
                        file: app.relative(path),
                    },
                    quote,
                );
                if let Some(offer) = copy_of {
                    if !self.offered.as_ref().is_some_and(|(id, issued, session)| {
                        (*id, *issued) == (file, *offer) && side.main.as_ref() == Some(session)
                    }) {
                        return Err("The agent’s conversation changed. Ask again".into());
                    }
                    side.copy = true;
                }
                side
            }
            Ask::Follow { turn, .. } => {
                let prior = self
                    .turn
                    .as_ref()
                    .filter(|t| {
                        t.serial == *turn
                            && t.file == file
                            && t.done
                            && t.side.phase == Phase::Answered
                    })
                    .ok_or("That answer is no longer open")?;
                if !matches!(app.side_cli(),Ok(cli) if Some(cli)==prior.side.cli) {
                    return Err("The Default agent changed. Ask again".into());
                }
                revision = prior.revision;
                // With no session to resume, start_answer rebuilds the prompt
                // from the original range. Never apply that range to new text.
                if let About::Page { file: path, .. } = &prior.side.about
                    && (prior.side.session.is_none() || app.side_runs.busy(path))
                    && app.editors[index].buffer.revision() != revision
                {
                    return Err("The selection changed. Select the words again".into());
                }
                let mut side = self.turn.take().unwrap().side;
                if let About::Page { editor, .. } = &mut side.about {
                    *editor = index
                }
                side
            }
            Ask::Agent | Ask::Integrations | Ask::Comment { .. } | Ask::Open { .. } => {
                unreachable!()
            }
        };
        let Some(cli) = side.cli else {
            return answer(Event::Agent {
                cli: app.side_cli(),
                copy: false,
            });
        };
        app.start_answer(&mut side, question, true);
        self.turn = Some(Turn {
            file,
            serial,
            revision,
            side,
            sent: String::new(),
            doing: String::new(),
            done: false,
        });
        answer(Event::Started(cli))
    }

    pub fn poll(&mut self, app: &mut App) -> bool {
        let Some(t) = self.turn.as_mut() else {
            return false;
        };
        if app.state_buffer(t.file).is_none() {
            self.turn = None;
            return true;
        }
        let changed = app.poll_answer(&mut t.side, true);
        if changed && t.side.running.is_none() {
            t.side.prompt = String::new();
            t.side.fresh = None;
        }
        changed
    }

    pub fn active(&self) -> bool {
        self.turn.is_some()
    }

    pub fn owed(&self) -> bool {
        self.turn
            .as_ref()
            .is_some_and(|t| !t.done && (t.sent != t.side.answer || t.side.running.is_none()))
    }

    /// Keep a single cursor into the latest answer. An unacknowledged
    /// batch consumes no extra queue of per-token events.
    pub fn change(&mut self) -> Option<Change> {
        let t = self.turn.as_mut().filter(|t| !t.done)?;
        let event = if t.sent != t.side.answer {
            if !t.side.answer.starts_with(&t.sent) {
                t.sent.clear()
            }
            let at = t.sent.len();
            let words = bounded(&t.side.answer[at..]);
            t.sent.push_str(&words);
            Event::Text {
                at: at as u32,
                words,
            }
        } else if let Phase::Failed(why) = &t.side.phase {
            t.done = true;
            Event::Failed {
                why: bounded(why),
                sign_in: t.side.sign_in,
            }
        } else if t.side.phase == Phase::Answered {
            t.done = true;
            Event::Done
        } else if t.sent.is_empty() && t.doing != t.side.doing {
            t.doing.clone_from(&t.side.doing);
            Event::Doing(bounded(&t.doing))
        } else {
            return None;
        };
        Some(Change::Ask(Answer {
            turn: t.serial,
            event,
        }))
    }
}
