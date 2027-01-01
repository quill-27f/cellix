//! Every turn of a chat whose page holds only its last bytes: read whole, or searched, on a
//! thread. A state window asks for its own and is told what came of it; the rest is the
//! editor's (`App::show_all_turns`, `App::start_source_find`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::TryRecvError;

use cellix_core::Buffer;
use cellix_wire::git::{List, Row};
use cellix_wire::state::ObjectId;
use cellix_wire::turns::{LETTERS, Press};

use super::{AllTurns, App, SourceSearch};
use crate::transcript::{self, SourceMatch};

const ALREADY: &str = "Still reading the chat. Press Esc to stop that first";

/// The chat `page` holds only the last bytes of, and the page's name.
pub(super) fn chat_of(root: &Path, page: &Path) -> Option<(PathBuf, String)> {
    if !transcript::is_page(root, page) {
        return None;
    }
    let stem = page.file_stem()?.to_str()?.to_string();
    if stem.ends_with("-all") {
        return None;
    }
    let source = transcript::source_of(page)?;
    let length = std::fs::metadata(&source).ok()?.len();
    (length > transcript::TAIL_BYTES).then_some((source, stem))
}

pub(super) fn read(root: &Path, name: String, chat: PathBuf) -> AllTurns {
    let root = root.to_path_buf();
    let (send, done) = crate::wake::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let stopping = cancel.clone();
    std::thread::spawn(move || {
        let result = transcript::write_all(&root, &format!("{name}-all"), &chat, &stopping)
            .and_then(|page| {
                Buffer::open(&page)
                    .map(|buffer| (page, buffer))
                    .map_err(|e| format!("Could not open all of the chat: {e}"))
            });
        let _ = send.send(result);
    });
    AllTurns { cancel, done }
}

pub(super) fn search(source: PathBuf, query: &str) -> SourceSearch {
    let length = std::fs::metadata(&source).map_or(0, |m| m.len());
    let (send, done) = crate::wake::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let read = Arc::new(AtomicU64::new(0));
    let (stopping, counted) = (cancel.clone(), read.clone());
    let chat = source.clone();
    let words = query.to_string();
    std::thread::spawn(move || {
        let mut ask = |bytes: u64| {
            counted.store(bytes, Ordering::SeqCst);
            !stopping.load(Ordering::SeqCst)
        };
        let result =
            transcript::search_source(&chat, &words, transcript::MAX_SOURCE_MATCHES, &mut ask)
                .map_err(|e| format!("Could not search the chat: {e}"));
        let _ = send.send(result);
    });
    SourceSearch {
        cancel,
        read,
        length,
        done,
    }
}

enum Job {
    All(AllTurns),
    Find(SourceSearch, Found),
}

/// A search one window asked for, and where its words were.
#[derive(Debug)]
struct Found {
    serial: u64,
    chat: PathBuf,
    name: String,
    query: String,
    matches: Vec<SourceMatch>,
}

enum Answer {
    All(PathBuf, Box<Buffer>),
    Find(Found, bool),
    Said(String),
}

/// What one window drawn from data asked of a chat's turns. It ends with the window.
#[derive(Default)]
pub(crate) struct Turns {
    job: Option<Job>,
    answer: Option<Answer>,
    found: Option<Found>,
}

impl std::fmt::Debug for Turns {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Turns")
            .field("running", &self.running())
            .finish_non_exhaustive()
    }
}

impl Drop for Turns {
    fn drop(&mut self) {
        self.stop();
    }
}

/// What came of it, for the window that asked.
#[derive(Debug, Default)]
pub(crate) struct Came {
    pub said: String,
    pub opened: Option<(ObjectId, Option<u32>)>,
    pub list: Option<List>,
}

impl Turns {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    fn stop(&self) -> Option<&'static str> {
        let (cancel, said) = match self.job.as_ref()? {
            Job::All(job) => (&job.cancel, "Stopping the chat's read"),
            Job::Find(job, _) => (&job.cancel, "Stopping the chat's search"),
        };
        cancel.store(true, Ordering::SeqCst);
        Some(said)
    }

    /// Takes in what the thread found. True once it has.
    pub fn poll(&mut self) -> bool {
        let answer = match &self.job {
            None => return false,
            Some(Job::All(job)) => match job.done.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => Answer::Said("Reading the chat stopped".into()),
                Ok(Ok((page, buffer))) => Answer::All(page, Box::new(buffer)),
                Ok(Err(why)) => Answer::Said(why),
            },
            Some(Job::Find(job, _)) => match job.done.try_recv() {
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => {
                    Answer::Said("Searching the chat stopped".into())
                }
                Ok(Err(why)) => Answer::Said(why),
                Ok(Ok(None)) => {
                    let mb = |bytes: u64| format!("{:.1} MB", bytes as f64 / 1_000_000.0);
                    let read = mb(job.read.load(Ordering::SeqCst));
                    let length = mb(job.length);
                    Answer::Said(format!(
                        "Searching the chat stopped after {read} of {length}"
                    ))
                }
                Ok(Ok(Some(found))) if found.matches.is_empty() => {
                    Answer::Said("No turn of the chat has those words".into())
                }
                Ok(Ok(Some(found))) => {
                    let Some(Job::Find(_, mut asked)) = self.job.take() else {
                        return false;
                    };
                    asked.matches = found.matches;
                    Answer::Find(asked, found.more)
                }
            },
        };
        self.job = None;
        self.answer = Some(answer);
        true
    }
}

impl App {
    /// Does what a window asked of the chat whose page is document `id`: what to say, and the
    /// page a pick opened with the line its words are on.
    pub(crate) fn state_turns(
        &mut self,
        turns: &mut Turns,
        (id, serial): (ObjectId, u64),
        press: Press,
    ) -> Result<Came, String> {
        let page = |app: &App| {
            let path = app.state_buffer(id)?.path()?;
            chat_of(app.workspace.root(), path)
        };
        let said = match press {
            Press::Stop => turns.stop().unwrap_or_default(),
            Press::All | Press::Find(_) if turns.running() => return Err(ALREADY.into()),
            Press::All => {
                let (chat, name) = page(self).ok_or(
                    "Show All Turns reads a big chat's page. Open an agent's transcript first",
                )?;
                turns.job = Some(Job::All(read(self.workspace.root(), name, chat)));
                "Reading every turn of the chat… Esc stops"
            }
            Press::Find(query) => {
                let query = query.trim();
                if query.is_empty() {
                    return Err("Type the words to find".into());
                }
                if query.chars().count() > LETTERS {
                    return Err("That's too much to find. Look for fewer words".into());
                }
                let (chat, name) = page(self)
                    .ok_or("Find in All Turns searches a big chat's transcript. Open one first")?;
                let found = Found {
                    serial,
                    chat: chat.clone(),
                    name,
                    query: query.into(),
                    matches: Vec::new(),
                };
                turns.job = Some(Job::Find(search(chat, query), found));
                "Searching every turn of the chat… Esc stops"
            }
            Press::Pick { list, index } => {
                let gone = "That list is gone. Find in the chat's turns again";
                let found = turns
                    .found
                    .take()
                    .filter(|f| f.serial == list)
                    .ok_or(gone)?;
                return self.open_turn(&found, index as usize).ok_or(gone)?;
            }
            Press::Unknown => return Err("Update the server to do that here".into()),
        };
        Ok(Came {
            said: said.into(),
            ..Came::default()
        })
    }

    /// The turns around a match, as a bounded page at the words found.
    fn open_turn(&mut self, found: &Found, index: usize) -> Option<Result<Came, String>> {
        let hit = found.matches.get(index)?;
        let line = hit.line;
        let name = format!("{}-at-{line}", found.name);
        let (root, cancel) = (self.workspace.root().to_path_buf(), AtomicBool::new(false));
        let page =
            transcript::write_around(&root, &name, &found.chat, hit.at, &hit.snippet(), &cancel);
        Some(page.and_then(|page| {
            (self.open(&page))
                .map_err(|e| format!("Could not open the turns around that line: {e}"))?;
            let id = self.state_id_of(&page).ok_or("That page didn't open")?;
            let text = self.state_buffer(id).map(Buffer::text).unwrap_or_default();
            let at = text.find(&found.query);
            let at = at.map(|byte| text[..byte].matches('\n').count() as u32 + 1);
            Ok(Came {
                said: format!("The turns around line {line} are here"),
                opened: Some((id, at)),
                list: None,
            })
        }))
    }

    /// What came of the last read or search, once it has: the whole chat opens as text.
    pub(crate) fn state_turns_came(&mut self, turns: &mut Turns) -> Option<Came> {
        Some(match turns.answer.take()? {
            Answer::Said(said) => Came {
                said,
                ..Came::default()
            },
            Answer::All(page, buffer) => {
                if let Err(e) = self.open_file(&page, |_| Ok(*buffer)) {
                    return Some(Came {
                        said: format!("Could not open all of the chat: {e}"),
                        ..Came::default()
                    });
                }
                let editor = (self.editors.iter_mut()).find(|e| e.buffer.path() == Some(&page));
                if let Some(editor) = editor {
                    // Every turn is too much to lay out, as the last bytes were: it's text.
                    editor.rendered = false;
                    editor.top = 0;
                }
                Came {
                    said: "Every turn of the chat is here. Find looks through all of them".into(),
                    opened: self.state_id_of(&page).map(|id| (id, None)),
                    list: None,
                }
            }
            Answer::Find(found, more) => {
                let shown = found.matches.len();
                let rows = (found.matches.iter())
                    .map(|hit| Row {
                        label: hit.snippet(),
                        note: format!("Ln {}", hit.line),
                        apart: false,
                    })
                    .collect();
                let list = List {
                    serial: found.serial,
                    hint: "Find in every turn · Enter opens one".into(),
                    rows,
                };
                turns.found = Some(found);
                Came {
                    said: match more {
                        true => format!("{shown} matches, the first shown here; Enter opens one"),
                        false => format!("{shown} matches; Enter opens one"),
                    },
                    opened: None,
                    list: Some(list),
                }
            }
        })
    }
}
