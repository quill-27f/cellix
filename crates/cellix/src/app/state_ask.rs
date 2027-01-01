//! One running side question per connection. Only the reusable conversation
//! belongs to the project. Its owner disappears even on an abrupt disconnect.
use super::{
    App,
    side::{About, Phase, Side},
};
use cellix_components::ask::page_quote;
use cellix_wire::{
    ask::{Answer, Ask, Event, PIECE, QUESTION, SELECTION},
    state::{Act, Change, ObjectId},
};
use std::{
    path::Path,
    sync::{Arc, Weak, mpsc},
};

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
    /// A PDF's page being read, before its question goes.
    reading: Option<Reading>,
    /// The window was told Cellix answered this itself.
    local: bool,
}

struct Reading {
    question: String,
    news: mpsc::Receiver<Result<PageRead, String>>,
    /// What the region's picture is called, where one was asked for.
    crop: Option<String>,
}

/// A page's words, and its region's picture as a PNG.
struct PageRead {
    words: String,
    picture: Option<Vec<u8>>,
}

/// How wide a page is drawn for the picture of a region on it.
const DRAWN: f32 = 1600.0;
/// The most pixels it's drawn in, however tall the page.
const MOST_PIXELS: f32 = 16_000_000.0;

fn read_page(path: &Path, page: usize, region: Option<[f32; 4]>) -> Result<PageRead, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("The PDF can't be read: {e}"))?;
    let paper = cellix_doc::pdf::Document::open(bytes)?;
    let (w, h) = (paper.size(page - 1)).ok_or("That page is no longer in the PDF")?;
    let words = paper.text_reader().map_or_else(String::new, |reader| {
        let words = reader.page(page - 1);
        let words: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
        words.join(" ")
    });
    let picture = region.and_then(|bounds| {
        let wide = DRAWN.min((MOST_PIXELS * w.max(1.0) / h.max(1.0)).sqrt());
        let drawn = paper.render(page - 1, wide.max(1.0) as u32)?;
        crate::pdfview::crop_png(drawn.width, drawn.height, &drawn.rgba, bounds)
    });
    Ok(PageRead { words, picture })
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
        // Output's question is on its program.
        let index = if app.state_session(file).is_some() {
            Err("Select the words again")
        } else {
            let index = app.state_index(file).ok_or("That file was closed")?;
            app.state_in_view(index)?;
            Ok(index)
        };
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
                let changed = "The selection changed. Select the words again";
                match &mut t.side.about {
                    About::Page {
                        editor, file: path, ..
                    } => {
                        let index = index?;
                        let buffer = &app.editors[index].buffer;
                        if buffer.revision() != t.revision
                            || buffer.path().is_none_or(|p| app.relative(p) != *path)
                        {
                            return Err(changed.into());
                        }
                        *editor = index;
                    }
                    About::Pdf { .. } | About::Output { .. } => {}
                }
                let id = app.record_answer(&t.side).ok_or(changed)?;
                self.turn = None;
                return answer(Event::Comment(id));
            }
            Ask::Keep { turn } => {
                let t = self
                    .turn
                    .as_ref()
                    .filter(|t| {
                        t.serial == *turn
                            && t.file == file
                            && t.done
                            && t.side.phase == Phase::Answered
                    })
                    .ok_or("That answer is no longer open")?;
                let said = app.keep_answer(&t.side)?;
                self.turn = None;
                return answer(Event::Kept(bounded(&said)));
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
            Ask::Start { question, .. }
            | Ask::Page { question, .. }
            | Ask::Output { question, .. }
            | Ask::Follow { question, .. } => question,
        };
        if question.len() > QUESTION {
            return Err("Shorten the question to 8 KiB or less".into());
        }
        if (self.turn.as_ref()).is_some_and(|t| t.side.running.is_some() || t.reading.is_some()) {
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
                let index = index?;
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
            Ask::Page {
                page,
                quote,
                region,
                ..
            } => {
                let path = app
                    .state_preview_path(file)
                    .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pdf")))
                    .ok_or("There's no page in view to ask about")?
                    .to_path_buf();
                let bad = region.is_some_and(|r| !cellix_wire::preview::within_page(r));
                if *page == 0 || bad || quote.len() as u64 > SELECTION {
                    return Err("Select the place on the page again".into());
                }
                let page = *page as usize;
                let name = app.relative(&path);
                let (claim, _) = app.side_runs.claim(&name, true);
                // What the question is on is said once the page's words are read.
                let mut side = app.side_for(
                    About::Pdf {
                        file: name,
                        page,
                        text: String::new(),
                        region: *region,
                    },
                    quote.clone(),
                );
                side.claim = Some(claim);
                let Some(cli) = side.cli else {
                    return answer(Event::Agent {
                        cli: app.side_cli(),
                        copy: false,
                    });
                };
                // Away from the loop: a long PDF takes a while to open.
                let (send, news) = mpsc::channel();
                let pictured = region.filter(|_| cli.accepts_images());
                let crop = pictured.map(|r| {
                    let stem = path.file_stem().and_then(|s| s.to_str());
                    let at = r.map(|f| format!("{:.0}", f * 1000.0)).join("-");
                    format!("{}-p{page}-{at}.png", stem.unwrap_or("document"))
                });
                std::thread::spawn(move || {
                    let _ = send.send(read_page(&path, page, pictured));
                });
                self.turn = Some(Turn {
                    file,
                    serial,
                    revision,
                    side,
                    sent: String::new(),
                    doing: String::new(),
                    done: false,
                    reading: Some(Reading {
                        question: question.clone(),
                        news,
                        crop,
                    }),
                    local: false,
                });
                return answer(Event::Started(cli));
            }
            Ask::Output { output, .. } => {
                let (about, quote) = app.state_output(file, output)?;
                app.side_for(about, quote)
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
                    && app.editors[index?].buffer.revision() != revision
                {
                    return Err("The selection changed. Select the words again".into());
                }
                let mut side = self.turn.take().unwrap().side;
                if let About::Page { editor, .. } = &mut side.about {
                    *editor = index?;
                }
                side
            }
            Ask::Agent
            | Ask::Integrations
            | Ask::Comment { .. }
            | Ask::Keep { .. }
            | Ask::Open { .. } => {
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
            reading: None,
            local: false,
        });
        answer(Event::Started(cli))
    }

    pub fn poll(&mut self, app: &mut App) -> bool {
        let Some(t) = self.turn.as_mut() else {
            return false;
        };
        if app.state_buffer(t.file).is_none() && app.state_session(t.file).is_none() {
            self.turn = None;
            return true;
        }
        if let Some(reading) = &t.reading {
            let read = match reading.news.try_recv() {
                Err(mpsc::TryRecvError::Empty) => return false,
                Err(_) => Err("The page can't be read. Ask again".to_string()),
                Ok(read) => read,
            };
            let reading = t.reading.take().unwrap();
            let read = match read {
                Ok(read) => read,
                Err(why) => {
                    t.side.phase = Phase::Failed(why);
                    return true;
                }
            };
            let picture = read.picture.as_ref().zip(reading.crop.as_ref());
            t.side.crop = picture.and_then(|(png, name)| app.keep_crop(name, png));
            if let About::Pdf {
                file,
                page,
                text,
                region,
            } = &mut t.side.about
            {
                let name = file.rsplit('/').next().unwrap_or(file);
                let about = (&t.side.quote, region.is_some(), &read.words);
                t.side.quote = page_quote(name, *page, about.0, about.1, about.2);
                *text = read.words;
            }
            app.start_answer(&mut t.side, &reading.question, true);
            if reading.crop.is_some() && t.side.crop.is_none() {
                t.side.doing = "Without the region's picture, which couldn't be made".into();
            }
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
        self.turn.as_ref().is_some_and(|t| {
            !t.done && t.reading.is_none() && (t.sent != t.side.answer || t.side.running.is_none())
        })
    }

    /// Keep a single cursor into the latest answer. An unacknowledged
    /// batch consumes no extra queue of per-token events.
    pub fn change(&mut self) -> Option<Change> {
        let t = self
            .turn
            .as_mut()
            .filter(|t| !t.done && t.reading.is_none())?;
        let event = if t.side.cli.is_none() && !t.local {
            t.local = true;
            Event::Local
        } else if t.sent != t.side.answer {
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

impl App {
    /// What a question on output selected in program `id` is about, and its quote.
    fn state_output(
        &self,
        id: ObjectId,
        output: &cellix_wire::ask::Output,
    ) -> Result<(About, String), String> {
        let session = self.state_session(id).ok_or("That program has closed")?;
        let text = output.text.trim().to_string();
        if text.is_empty() {
            return Err("Select the words to ask about".into());
        }
        if text.len() as u64 > SELECTION {
            return Err("Select at most 1 MiB to ask about".into());
        }
        let places = (self.places_named(&text).iter())
            .map(|(file, line)| format!("{file}:{line}"))
            .collect();
        let quote = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let about = About::Output {
            tab: session.name.clone(),
            command: (session.command_of(output.epoch, output.line)).unwrap_or_default(),
            places,
            text,
            rows: (0, 0),
            column: 0,
        };
        Ok((about, quote))
    }

    /// Keeps a comment made on output selected in program `id` in a state window, as
    /// `comment_on_output` starts one here.
    pub(crate) fn state_comment_output(
        &mut self,
        id: ObjectId,
        output: &cellix_wire::ask::Output,
        text: String,
        kind: String,
    ) -> Result<(), String> {
        if text.trim().is_empty() || text.len() > 1 << 20 {
            return Err("Use a nonempty comment under 1 MiB".into());
        }
        if !kind.is_empty() && !super::threads::KINDS.contains(&kind.as_str()) {
            return Err("Choose a comment category".into());
        }
        let (about, _) = self.state_output(id, output)?;
        let About::Output {
            tab,
            command,
            places,
            text: whole,
            ..
        } = about
        else {
            return Err("Select the words again".into());
        };
        let first = whole.lines().next().unwrap_or_default().trim().to_string();
        let mut draft = super::Draft::on_file(String::new(), 0, first);
        if whole.contains('\n') {
            draft.selection = whole;
        }
        draft.about = Some(cellix_review::About::Output {
            tab,
            command,
            places,
        });
        draft.kind = kind;
        draft.text.set(text);
        self.write_draft(draft, None, None);
        Ok(())
    }
}
