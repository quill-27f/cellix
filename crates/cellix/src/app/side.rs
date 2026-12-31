//! Ask, on screen: a side question about what's selected, on a page, in code or in a
//! terminal's output, and its answer on a card under the words, as a comment's glance card
//! stands. A question isn't a comment. It's answered by the agent's own command line run once
//! in the background (`crate::ask`), never typed into the agent working in the side pane, and
//! its answer is never counted, sent or handed over with the comments. It goes when dismissed,
//! unless Make a Comment turns it into one.
//!
//! The card begins as a field, "Ask about 'the words'…", with the quick questions under it
//! (Explain, Define, Simplify): Enter with nothing typed explains, Esc closes. Asked, it shows
//! the question at its head and the answer as it streams in, with a spinner while it works,
//! and then Copy, Follow Up, Make a Comment and Dismiss.

use super::*;
use crate::ask::{self, Cli, News};

pub(super) use cellix_components::ask::*;
/// What a question is about.
#[derive(Clone, Debug)]
pub(super) enum About {
    /// Words in a file: its tab, the selection as letters from the start, its path in the
    /// project.
    Page {
        editor: usize,
        range: (usize, usize),
        file: String,
    },
    /// Output selected in a terminal tab: the tab, the command that printed it, the places in
    /// the project it names, the output, and the screen rows and column it was on.
    Output {
        tab: String,
        command: String,
        places: Vec<String>,
        text: String,
        rows: (u16, u16),
        column: u16,
    },
    /// A PDF's page in front: its path in the project, the page counting from one, and the
    /// page's words from its text layer. A scan's page has no words, and no agent can read
    /// them; the answer says so instead of asking one.
    Pdf {
        file: String,
        page: usize,
        text: String,
        /// The box of the region asked about, as fractions of the page, when the question is
        /// about a figure or a scanned place rather than words. An agent that reads pictures
        /// is sent its crop; the others, the page's words.
        region: Option<[f32; 4]>,
    },
}

/// The side question under way.
pub(super) struct Side {
    // A weak entry in the App releases this file even when a window goes away.
    pub claim: Option<std::sync::Arc<()>>,
    pub separate: bool,
    pub sign_in: bool,
    pub about: About,
    /// The words selected, on one line.
    pub quote: String,
    /// What's typed and the caret, while a field is open: the question, or a follow-up.
    pub field: Option<TextBox>,
    /// The question asked, as the card's head says it.
    pub asked: String,
    /// What it was asked, whole, to try again with.
    pub prompt: String,
    pub answer: String,
    /// What it's doing while no words have come.
    pub doing: String,
    pub phase: Phase,
    pub cli: Option<Cli>,
    /// The side conversation, once its command line says which.
    pub session: Option<String>,
    /// Asked in a copy of the working Claude Code agent's conversation (layer 4).
    pub copy: bool,
    /// That agent's session, where there's one to copy.
    pub main: Option<String>,
    pub running: Option<ask::Running>,
    /// How many rows of the answer are scrolled past.
    pub top: usize,
    /// Whether the card shows what the question sends, exactly, before it's sent.
    pub preview: bool,
    /// The picture of the region asked about, cropped from the rendered page and kept in the
    /// project, for an agent that reads pictures.
    pub crop: Option<PathBuf>,
    /// A resumed conversation that failed before saying anything is tried once afresh.
    pub fresh: Option<ask::Question>,
    /// The document's version this question sent, kept with its conversation.
    pub version: u64,
}

impl App {
    /// The PATH the command lines are looked for on and run with. A test names its own, and
    /// without one finds nothing, so no test ever runs a real agent.
    pub(super) fn side_path(&self) -> std::ffi::OsString {
        if cfg!(test) {
            return self.side_path.clone().unwrap_or_default();
        }
        self.side_path
            .clone()
            .or_else(|| std::env::var_os("PATH"))
            .unwrap_or_default()
    }

    /// Which command line answers here, or what's missing.
    pub(super) fn side_cli(&self) -> Result<Cli, Option<Cli>> {
        let path = self.side_path();
        let pane = self
            .dock
            .agent_session()
            .and_then(|session| Cli::from_agent(&session.name));
        let setting = self.settings.ask_agent.as_deref();
        let disabled = &self.settings.disabled_agents;
        ask::choose(setting, pane, |cli| {
            ask::find(cli.program(), &path).is_some()
                && !disabled.iter().any(|d| d == cli.program())
        })
    }

    /// The command line that answers here, and the command that runs it: the agent whose
    /// treatment the arguments take, and a runner's own command where the Default agent is
    /// one of the person's. What's missing is said as `side_cli` says it.
    pub(super) fn side_runner(&self) -> Result<(Cli, String), Option<Cli>> {
        let path = self.side_path();
        if let Some(set) = self.settings.ask_agent.as_deref()
            && let Some(agent) = self.settings.agents.iter().find(|a| a.name == set)
            && !self
                .settings
                .disabled_agents
                .iter()
                .any(|d| d == &agent.name)
            && let Some(cli) = Cli::from_setting(&agent.like)
            && crate::ask::find(&agent.command, &path).is_some()
        {
            return Ok((cli, agent.command.clone()));
        }
        let cli = self.side_cli()?;
        Ok((cli, cli.program().to_string()))
    }

    /// The Claude Code session working here that a question can be asked in a copy of: the
    /// agent in the side pane, or inside Claude Code the one this pane is in, once its hooks
    /// have said its session.
    fn copyable_session(&self) -> Option<String> {
        let index = (0..self.dock.sessions.len())
            .filter(|i| self.dock.sessions[*i].agent())
            .find(|i| self.dock.sessions[*i].name == "Claude Code");
        if let Some((agent, id, _)) = index.and_then(|i| self.agent_word(i))
            && agent == "Claude Code"
            && !id.is_empty()
        {
            return Some(id);
        }
        if self.view.in_pane {
            return (self.agents.running.iter().rev())
                .find(|e| e.agent == "Claude Code" && !e.session.is_empty())
                .map(|e| e.session.clone());
        }
        None
    }

    /// Opens the Ask field under what's selected in the file in front, or the caret's line.
    pub(super) fn ask_about_selection(&mut self) {
        let Some(editor) = self.editors.get(self.active()) else {
            return;
        };
        let Some(path) = editor.buffer.path().map(Path::to_path_buf) else {
            self.say("Save the file first, so the agent can read it");
            return;
        };
        let primary = editor.selections.primary();
        let range = if primary.is_empty() {
            let rope = editor.buffer.rope();
            let line = rope.char_to_line(primary.head);
            let start = rope.line_to_char(line);
            let end = start + editor.line_text(line).chars().count();
            (start, end)
        } else {
            (primary.start(), primary.end())
        };
        let text = editor.buffer.text();
        let quote: String = text.chars().skip(range.0).take(range.1 - range.0).collect();
        let quote = quote.split_whitespace().collect::<Vec<_>>().join(" ");
        if quote.is_empty() {
            self.say("Select the words to ask about");
            return;
        }
        let about = About::Page {
            editor: self.active(),
            range,
            file: self.relative(&path),
        };
        self.open_side(about, quote);
    }

    /// Opens the Ask field under what's selected in the terminal tab in front.
    pub(super) fn ask_about_output(&mut self) {
        let Some(screen) = self.dock_screen() else {
            return;
        };
        let Some(session) = self.dock.session_mut() else {
            return;
        };
        let Some((text, from, to)) = session.selection() else {
            return;
        };
        let command = session.selection_command().unwrap_or_default();
        let tab = session.name.clone();
        session.clear_selection();
        let whole = text.trim().to_string();
        let places = self
            .places_named(&whole)
            .iter()
            .map(|(file, line)| format!("{file}:{line}"))
            .collect();
        let quote = whole.split_whitespace().collect::<Vec<_>>().join(" ");
        let about = About::Output {
            tab,
            command,
            places,
            text: whole,
            rows: (screen.y + from.1, screen.y + to.1),
            column: screen.x + from.0,
        };
        self.open_side(about, quote);
    }

    /// Opens Ask on a PDF's page in front — or on a passage picked there, with its words and
    /// its page. The page's words are what the agent is given. A page with none, as a scan
    /// is, is answered here without one, saying what's missing.
    pub(super) fn ask_about_pdf(
        &mut self,
        of: Option<&Path>,
        page: Option<usize>,
        about_words: Option<String>,
        region: Option<[f32; 4]>,
    ) {
        let at = match of {
            Some(path) => self.pdf_where_for(path).map(|(at, _)| at),
            None => self.pdf_where(),
        };
        let Some(at) = at else {
            self.say("There's no page in front");
            return;
        };
        let Some(view) = self.pdf_view_at(at) else {
            return;
        };
        if view.is_image() {
            self.say("An image has no page to ask about");
            return;
        }
        let page = page.unwrap_or_else(|| view.page_in_view()).max(1);
        let path = view.path.clone();
        if !view.text_ready(page.saturating_sub(1)) {
            // The page's words are being read: the card opens as soon as they're in, so a
            // page not read yet is never answered as though it had no text layer.
            if let Some(view) = self.pdf_view_at_mut(at) {
                view.want_text(page.saturating_sub(1));
            }
            self.pending_page_ask = Some((path, page, about_words, region));
            return;
        }
        let words = view.text(page.saturating_sub(1));
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let short: String = words
            .split_whitespace()
            .take(6)
            .collect::<Vec<_>>()
            .join(" ");
        let quote = if region.is_some() {
            format!("a region on page {page}")
        } else {
            about_words
                .filter(|quote| !quote.trim().is_empty())
                .unwrap_or_else(|| {
                    if short.is_empty() {
                        format!("Page {page} of {name}")
                    } else {
                        format!("{short}…")
                    }
                })
        };
        let about = About::Pdf {
            file: self.relative(&path),
            page,
            text: words,
            region,
        };
        self.open_side(about, quote);
    }

    fn open_side(&mut self, about: About, quote: String) {
        self.side = Some(self.side_for(about, quote));
        self.view.glance = None;
    }

    pub(super) fn side_for(&self, about: About, quote: String) -> Side {
        let (phase, cli) = match self.side_cli() {
            Ok(cli) => (Phase::Asking, Some(cli)),
            Err(missing) => (Phase::Missing(missing), None),
        };
        let main = cli
            .filter(|cli| cli.copies())
            .and_then(|_| self.copyable_session());
        let field = (phase == Phase::Asking).then(TextBox::default);
        Side {
            claim: None,
            separate: false,
            sign_in: false,
            about,
            quote,
            field,
            asked: String::new(),
            prompt: String::new(),
            answer: String::new(),
            doing: String::new(),
            phase,
            cli,
            session: None,
            copy: false,
            main,
            running: None,
            top: 0,
            preview: false,
            crop: None,
            fresh: None,
            version: 0,
        }
    }

    /// Asks the card's question: what was typed, or a quick one by its label.
    fn side_ask(&mut self, typed: &str) {
        // A region an agent can see is cropped from the rendered page before the question
        // goes, so the prompt carries the picture's path.
        self.ensure_crop(false);
        if let Some(mut side) = self.side.take() {
            self.start_answer(&mut side, typed, false);
            self.side = Some(side);
        }
    }

    pub(super) fn start_answer(&mut self, side: &mut Side, typed: &str, state: bool) {
        side.sign_in = false;
        let follow = side.phase != Phase::Asking;
        let quick = ask::QUICK.iter().find(|(label, _)| *label == typed);
        let (label, question) = match quick {
            Some((label, question)) => (label.to_string(), question.to_string()),
            None if typed.trim().is_empty() => {
                (ask::QUICK[0].0.to_string(), ask::QUICK[0].1.to_string())
            }
            None => (typed.trim().to_string(), typed.trim().to_string()),
        };
        let question_words = question.clone();
        // A page with no text layer has nothing an agent could read. The answer says what's
        // missing, and nothing on the page is moved or dropped.
        let scanned = matches!(&side.about, About::Pdf { text, .. } if text.trim().is_empty())
            && side.crop.is_none();
        if scanned {
            {
                side.asked = label;
                side.answer = "This page is a picture with no text layer, so there are no words \
                               to ask about. What's noted on the page is kept where it was \
                               marked."
                    .to_string();
                side.doing.clear();
                side.phase = Phase::Answered;
                side.field = None;
                side.running = None;
                side.top = 0;
                // Cellix answered here; no agent saw the question, so none is named.
                side.cli = None;
            }
            return;
        }
        let Some(cli) = side.cli else {
            return;
        };
        if let About::Page { file, .. } = &side.about {
            let (claim, busy) = self.side_runs.claim(file, state);
            side.claim = Some(claim);
            if busy {
                side.separate = true;
                side.session = None;
            }
        }
        let root = self.workspace.root().to_path_buf();
        let (prompt, resume, fork, version) = if follow {
            // On the same card: the conversation it's in, whatever the document did since.
            match side.session.clone() {
                Some(id) => (
                    ask::follow_up_prompt(&question),
                    Some(id),
                    false,
                    side.version,
                ),
                None => {
                    let (prompt, version) = self.side_first(side, &question, false);
                    (prompt, None, false, version)
                }
            }
        } else if side.copy && side.main.is_some() {
            let (prompt, version) = self.side_first(side, &question, true);
            (prompt, side.main.clone(), true, version)
        } else {
            self.side_question(side, cli, &question)
        };
        let question = ask::Question {
            cli,
            root,
            prompt,
            resume,
            fork,
        };
        // A resumed conversation that's gone (cleared by its command line, say) is tried
        // once afresh, with the whole document.
        let fresh =
            (question.resume.is_some() && !question.fork && !follow).then(|| ask::Question {
                prompt: self.side_first(side, &question_words, false).0,
                resume: None,
                ..question.clone()
            });
        let running = self.side_start(&question);
        {
            side.asked = label;
            side.prompt = question.prompt.clone();
            side.answer.clear();
            side.doing.clear();
            side.field = None;
            side.phase = Phase::Waiting;
            side.top = 0;
            side.running = Some(running);
            side.fresh = fresh;
            side.version = version;
            if question.fork {
                // The copy is its own conversation: follow-ups go on in it, not in the
                // agent's.
                side.session = None;
            }
        }
    }

    /// Crops the region a question is about from the rendered page, for an agent that reads
    /// pictures, and keeps it in the project. `show` opens the exact crop in the side pane so
    /// the person sees what will be sent, before anything is. Nothing is sent here.
    fn ensure_crop(&mut self, show: bool) {
        let Some(side) = self.side.as_ref() else {
            return;
        };
        let About::Pdf {
            file,
            page,
            region: Some(bounds),
            ..
        } = &side.about
        else {
            return;
        };
        if !side.cli.is_some_and(Cli::accepts_images) {
            return;
        }
        if let Some(crop) = side.crop.clone() {
            if show {
                self.show_pdf(&crop);
            }
            return;
        }
        let (file, page, bounds) = (file.clone(), *page, *bounds);
        let root = self.workspace.root().to_path_buf();
        let path = root.join(&file);
        let png = {
            let view = self
                .editors
                .iter()
                .find_map(|editor| editor.pdf.as_deref())
                .filter(|view| view.path == path)
                .or_else(|| self.dock.pdf.as_ref().filter(|view| view.path == path));
            let Some(view) = view else {
                self.say("The page isn't in front to crop; the page's words are sent instead");
                return;
            };
            match view.crop_png(page.saturating_sub(1), bounds) {
                Some(png) => png,
                None => {
                    self.say("This page can't be cropped yet; the page's words are sent instead");
                    return;
                }
            }
        };
        let folder = root.join(".cellix/ask");
        if std::fs::create_dir_all(&folder).is_err() {
            self.say("The region's picture couldn't be saved; the page's words are sent");
            return;
        }
        let _ = std::fs::write(folder.join(".gitignore"), "*\n");
        let stem = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("document");
        let crop = folder.join(format!("{stem}-p{page}.png"));
        if std::fs::write(&crop, png).is_err() {
            self.say("The region's picture couldn't be saved; the page's words are sent");
            return;
        }
        if let Some(side) = self.side.as_mut() {
            side.crop = Some(crop.clone());
        }
        if show {
            self.show_pdf(&crop);
        }
    }

    /// The question a quick one's label stands for, or the label itself.
    fn side_question_words(&self, label: &str) -> String {
        ask::QUICK
            .iter()
            .find(|(quick, _)| *quick == label)
            .map_or_else(|| label.to_string(), |(_, words)| words.to_string())
    }

    /// The first thing a conversation about this is told, and the document's version in it.
    fn side_first(&self, side: &Side, question: &str, copy: bool) -> (String, u64) {
        match &side.about {
            About::Page {
                editor,
                range,
                file,
            } => {
                let Some(editor) = self.editors.get(*editor) else {
                    return (String::new(), 0);
                };
                let text = editor.buffer.text();
                let path = editor.buffer.path();
                let doc = ask::Doc {
                    path: file,
                    folder: path.and_then(Path::parent),
                    text: &text,
                    dialect: path.and_then(crate::rendered::Dialect::of),
                    selection: *range,
                };
                (ask::first_prompt(&doc, question, copy), ask::version(&text))
            }
            About::Output {
                tab,
                command,
                places,
                text,
                ..
            } => (ask::output_prompt(tab, command, places, text, question), 0),
            About::Pdf {
                file, page, text, ..
            } => {
                let picture = side.crop.as_ref().map(|crop| self.relative(crop));
                (
                    ask::pdf_prompt(file, *page, &side.quote, text, picture.as_deref(), question),
                    0,
                )
            }
        }
    }

    /// What a new question on the card's words is told, and the document's version: in the
    /// document's own side conversation where there is one with this command line, the
    /// document again only where it changed since (layer 3).
    fn side_question(
        &self,
        side: &Side,
        cli: Cli,
        question: &str,
    ) -> (String, Option<String>, bool, u64) {
        let About::Page {
            editor,
            range,
            file,
        } = &side.about
        else {
            let (prompt, version) = self.side_first(side, question, false);
            return (prompt, None, false, version);
        };
        let kept = self
            .side_kept
            .get(file)
            .filter(|kept| !side.separate && kept.cli == cli);
        let (prompt, version) = self.side_first(side, question, false);
        let Some(kept) = kept else {
            return (prompt, None, false, version);
        };
        let Some(editor) = self.editors.get(*editor) else {
            return (prompt, None, false, version);
        };
        let text = editor.buffer.text();
        let path = editor.buffer.path();
        let doc = ask::Doc {
            path: file,
            folder: path.and_then(Path::parent),
            text: &text,
            dialect: path.and_then(crate::rendered::Dialect::of),
            selection: *range,
        };
        let prompt = if kept.version == version {
            ask::next_prompt(&doc, question)
        } else {
            format!(
                "The document has changed since the last question; here it is as it reads \
                 now.\n\n{prompt}"
            )
        };
        (prompt, Some(kept.session.clone()), false, version)
    }

    /// Starts the command line on a question.
    fn side_start(&self, question: &ask::Question) -> ask::Running {
        let path = self.side_path();
        let program = ask::find(question.cli.program(), &path)
            .unwrap_or_else(|| PathBuf::from(question.cli.program()));
        ask::start(&program, question, &path, self.side_limit)
    }

    /// Takes in what the command line said since. True when the card changed.
    pub(super) fn poll_side(&mut self) -> bool {
        if !self.side.as_ref().is_some_and(|s| s.running.is_some()) {
            return false;
        }
        let mut side = self.side.take().unwrap();
        let changed = self.poll_answer(&mut side, false);
        self.side = Some(side);
        changed
    }

    pub(super) fn poll_answer(&mut self, side: &mut Side, state: bool) -> bool {
        let Some(running) = side.running.as_ref() else {
            return false;
        };
        let mut news = running.news.try_iter().peekable();
        if news.peek().is_none() {
            return false;
        }
        let mut keep = None;
        let mut again = None;
        let news: Vec<_> = news.take(256).collect();
        for item in news {
            if state {
                use cellix_wire::ask::ANSWER;
                let exceeds = match &item {
                    News::Text(t) => side.answer.len().saturating_add(t.len()) > ANSWER,
                    News::Said(t) | News::Done(t) => t.len() > ANSWER,
                    _ => false,
                };
                if exceeds {
                    side.phase = Phase::Failed(
                        "The answer is longer than 256 KiB. Ask a narrower question".into(),
                    );
                    side.running = None;
                    break;
                }
            }
            match item {
                News::Session(id) => {
                    side.session = Some(id.clone());
                    if !side.copy
                        && !side.separate
                        && let (About::Page { file, .. }, Some(cli)) = (&side.about, side.cli)
                    {
                        keep = Some((file.clone(), cli, id, side.version));
                    }
                }
                News::Fresh => side.answer.clear(),
                News::Text(words) => {
                    side.answer.push_str(&words);
                    side.doing.clear();
                }
                News::Said(words) => {
                    side.answer = words;
                    side.doing.clear();
                }
                News::Doing(what) => side.doing = what,
                News::Done(words) => {
                    if !words.trim().is_empty() {
                        side.answer = words;
                    }
                    side.phase = Phase::Answered;
                    side.running = None;
                    break;
                }
                News::Failed(failure) => {
                    // A conversation its command line no longer has fails in its own words;
                    // one that timed out or isn't signed in would only fail again.
                    let gone = matches!(failure, ask::Failure::Said(_));
                    if side.answer.is_empty()
                        && gone
                        && let Some(fresh) = side.fresh.take()
                    {
                        again = Some(fresh);
                    } else {
                        let cli = side.cli.unwrap_or(Cli::Claude);
                        side.sign_in = matches!(failure, ask::Failure::NotSignedIn);
                        side.phase = Phase::Failed(failure.words(cli));
                    }
                    side.running = None;
                    break;
                }
            }
        }
        if let Some((file, cli, session, version)) = keep {
            self.side_kept.insert(
                file,
                ask::Kept {
                    cli,
                    session,
                    version,
                },
            );
            ask::save(self.workspace.root(), &self.side_kept);
        }
        if let Some(fresh) = again {
            // Its conversation is gone: forgotten, and the question asked afresh.
            if let About::Page { file, .. } = &side.about {
                self.side_kept.remove(file);
            }
            let running = self.side_start(&fresh);
            {
                side.prompt = fresh.prompt.clone();
                side.session = None;
                side.running = Some(running);
            }
        }
        if side.running.is_none() {
            side.claim = None;
        }
        true
    }

    /// Whether Ask's card is about `range` in the tab `editor`, so the buttons that would ask
    /// about it again give way to the card.
    pub(super) fn side_is_about(&self, editor: usize, range: (usize, usize)) -> bool {
        let about = self.side.as_ref().map(|side| &side.about);
        matches!(about, Some(About::Page { editor: e, range: r, .. }) if *e == editor && *r == range)
    }

    /// Whether Ask's field has the keyboard: the question's, or a follow-up's.
    pub(super) fn side_field_open(&self) -> bool {
        self.side.as_ref().is_some_and(|side| side.field.is_some())
    }

    /// The byte of the field's words a press or a drag at `mouse` stands at: on the field's
    /// row and across it, or with `clamp`, anywhere. Its words start where `draw_side` sets
    /// them.
    pub(super) fn side_field_place(&self, mouse: MouseEvent, clamp: bool) -> Option<usize> {
        let card = self.side_card()?;
        self.side.as_ref()?.field.as_ref()?;

        self.ask_surface().field_place(&card, mouse.at(), clamp)
    }

    /// Keys while the card is up: a field's when one is open, Esc anyway. True when taken.
    pub(super) fn side_key(&mut self, key: KeyEvent) -> bool {
        let Some(side) = self.side.as_mut() else {
            return false;
        };
        // What will be sent, exactly, before anything is: the arrows and page keys read it,
        // and Esc or Enter puts the question back.
        if side.preview {
            match key.key {
                Key::Esc | Key::Enter => side.preview = false,
                Key::Up => side.top = side.top.saturating_sub(1),
                Key::Down => side.top = side.top.saturating_add(1),
                Key::PageUp => side.top = side.top.saturating_sub(ANSWER_ROWS),
                Key::PageDown => side.top = side.top.saturating_add(ANSWER_ROWS),
                _ => {}
            }
            return true;
        }
        if side.field.is_some() {
            match key.key {
                Key::Enter => {
                    let typed = side.field.as_ref().map(|field| field.text().to_string());
                    self.side_ask(&typed.unwrap_or_default());
                }
                Key::Esc => {
                    if side.phase == Phase::Asking {
                        self.side = None;
                    } else {
                        side.field = None;
                    }
                }
                _ => {
                    let command = self.workflow.keys.command(key);
                    let Some(field) = self.side.as_mut().and_then(|s| s.field.as_mut()) else {
                        return false;
                    };
                    // The field has the keyboard: what isn't its own does nothing, so no
                    // letter lands in the file under it, but a command's keys still work.
                    let taken = field.key_as(key, command);
                    let command = key.mods.ctrl || key.mods.alt;
                    return taken || !command;
                }
            }
            return true;
        }
        // Esc dismisses it, unless the keyboard is a terminal's in the side pane.
        if key.key == Key::Esc && !self.dock.focused {
            self.side = None;
            return true;
        }
        false
    }

    /// A press, the wheel or a move while the card is up. True when the card took it.
    pub(super) fn side_mouse(&mut self, mouse: MouseEvent) -> bool {
        let Some(card) = self.side_card() else {
            return false;
        };
        let inside = card.area.contains(mouse.x, mouse.y);
        match mouse.kind {
            MouseKind::ScrollUp | MouseKind::ScrollDown if inside => {
                if let Some(side) = self.side.as_mut() {
                    side.top = if mouse.kind == MouseKind::ScrollUp {
                        side.top.saturating_sub(1)
                    } else {
                        side.top + 1
                    };
                }
                true
            }
            MouseKind::Left if inside => {
                self.side_press(&card, mouse);
                true
            }
            // A press elsewhere closes the field, as it would a menu; an answer stays till
            // it's dismissed, so it can be read beside the words.
            MouseKind::Left => {
                if self.side.as_ref().is_some_and(|s| s.phase == Phase::Asking) {
                    self.side = None;
                }
                false
            }
            _ => inside,
        }
    }

    fn side_press(&mut self, card: &Card, mouse: MouseEvent) {
        use cellix_components::ask::Hit as Press;
        let Some(side) = self.side.as_ref() else {
            return;
        };
        match card.hit(&self.ask_surface(), mouse.at(), &side.answer) {
            Some(Press::Page(page)) => self.open_pdf_page(page),
            Some(Press::Button(label)) => self.side_button(label),
            Some(Press::Choice) => {
                if let Some(side) = self.side.as_mut() {
                    side.copy = !side.copy
                }
            }
            Some(Press::Link(address)) => self.open_linked(super::links::Linked::Web(address)),
            _ => {}
        }
    }

    /// Opens a page of the PDF in the Preview, as a press on an answer's page evidence does.
    fn open_pdf_page(&mut self, page: usize) {
        if let Some(view) = self.dock.pdf.as_mut() {
            view.show_page(page);
            self.dock.open = true;
            self.dock.front = Front::Pdf;
            self.dock.focused = false;
        }
    }

    fn side_button(&mut self, label: &str) {
        match label {
            ASK => {
                let typed = self
                    .side
                    .as_ref()
                    .and_then(|s| s.field.as_ref())
                    .map(|field| field.text().to_string())
                    .unwrap_or_default();
                self.side_ask(&typed);
            }
            PREVIEW => {
                self.ensure_crop(true);
                if let Some(side) = self.side.as_mut() {
                    side.preview = true;
                    side.top = 0;
                }
            }
            BACK => {
                if let Some(side) = self.side.as_mut() {
                    side.preview = false;
                }
            }
            COPY => {
                if let Some(side) = self.side.as_ref() {
                    let text = side.answer.clone();
                    self.copy_text(text, "Copied the answer");
                }
            }
            FOLLOW_UP => {
                if let Some(side) = self.side.as_mut() {
                    side.field = Some(TextBox::default());
                }
            }
            MAKE_COMMENT => self.side_make_comment(),
            KEEP => self.keep_in_notes(),
            TRY_AGAIN => {
                let asked = self.side.as_ref().map(|s| s.asked.clone());
                if let Some(side) = self.side.as_mut() {
                    side.phase = Phase::Asking;
                    side.session = None;
                }
                if let Some(asked) = asked {
                    self.side_ask(&asked);
                }
            }
            SET_UP => {
                self.side = None;
                self.menu_action(MenuAction::SetUpAgents);
            }
            CANCEL => {
                if let Some(side) = self.side.as_mut() {
                    side.field = None;
                }
            }
            DISMISS => self.side = None,
            quick => {
                if ask::QUICK.iter().any(|(label, _)| *label == quick) {
                    self.side_ask(quick);
                }
            }
        }
    }

    /// Turns the question and its answer into a review comment on the same words, for when
    /// it was feedback after all: the question is the comment, Clarity its kind, and the
    /// answer the first reply, by the agent that gave it. It's the reviewer's to send on.
    fn side_make_comment(&mut self) {
        let Some(side) = self.side.take() else {
            return;
        };
        let author = side.cli.map_or("Agent", Cli::name).to_string();
        let question = self.side_question_words(&side.asked);
        let reply = Reply::new(author, side.answer.trim().to_string());
        let id = self.next_thread_id();
        let (file, line, quote, selection, about) = match &side.about {
            About::Page {
                editor,
                range,
                file,
            } => {
                let Some(editor) = self.editors.get(*editor) else {
                    return;
                };
                let rope = editor.buffer.rope();
                let line = rope.char_to_line(range.0.min(rope.len_chars())) + 1;
                let whole: String = rope
                    .slice(range.0.min(rope.len_chars())..range.1.min(rope.len_chars()))
                    .to_string();
                let whole = whole.trim().to_string();
                let selection = if whole.contains('\n') {
                    whole.clone()
                } else {
                    String::new()
                };
                (file.clone(), line, whole, selection, None)
            }
            About::Output {
                tab,
                command,
                places,
                text,
                ..
            } => {
                let quote = text.lines().next().unwrap_or_default().trim().to_string();
                let selection = if text.contains('\n') {
                    text.clone()
                } else {
                    String::new()
                };
                let about = cellix_review::About::Output {
                    tab: tab.clone(),
                    command: command.clone(),
                    places: places.clone(),
                };
                (String::new(), 0, quote, selection, Some(about))
            }
            About::Pdf { file, page, .. } => {
                (file.clone(), *page, side.quote.clone(), String::new(), None)
            }
        };
        self.threads.push(Thread {
            id,
            file,
            line,
            quote,
            text: question,
            replies: vec![reply],
            resolved: false,
            // The answer is the last word: nothing waits for an agent until the reviewer
            // adds one.
            told: Some(1),
            asked: false,
            kind: "Clarity".to_string(),
            selection,
            about,
            at: cellix_review::threads::now(),
            ..Thread::default()
        });
        self.threads_seen = None;
        self.save_threads();
        self.dock.open = true;
        self.dock.show_comments();
        self.lit_thread = Some(id);
        self.show_lit_comment(id);
        self.say("Made a comment of the question and its answer. Reply to send it on");
    }

    /// Keeps the question and its answer in the document's own Notes entry, outside it, so
    /// they're there after the card goes and after a restart. Notes open in a tab are the
    /// truth, saved or not: the answer joins those words in the tab's buffer too, so the
    /// tab's own save writes them all. A Notes entry that can't be read is said so, and not
    /// written over.
    fn keep_in_notes(&mut self) {
        let Some(side) = self.side.as_ref() else {
            return;
        };
        let About::Pdf { file, page, .. } = &side.about else {
            self.say("Only a question about a document is kept in its Notes");
            return;
        };
        let (file, page) = (file.clone(), *page);
        let quote = side.quote.clone();
        let asked = self.side_question_words(&side.asked);
        // Its Markdown as written: the Notes are a Markdown page, which shows it as the card did.
        let answer = side.answer.trim().to_string();
        let root = self.workspace.root().to_path_buf();
        let document = root.join(&file);
        let note = crate::notes::file(&root, &document);
        // The note tab may hold words not yet saved; they're what the answer follows.
        let open = self
            .editors
            .iter()
            .position(|editor| editor.buffer.path() == Some(note.as_path()));
        let base = match open {
            Some(index) => self.editors[index].buffer.text(),
            None => {
                // A Notes entry that's there but can't be read is said so, and left as it
                // is; only one that's gone falls back to its last good copy.
                if note.exists() {
                    match std::fs::read_to_string(&note) {
                        Ok(text) => text,
                        Err(e) => {
                            self.say(format!(
                                "The document's Notes can't be read, so the answer wasn't \
                                 kept: {e}"
                            ));
                            return;
                        }
                    }
                } else {
                    std::fs::read_to_string(crate::notes::backup(&root, &document))
                        .unwrap_or_default()
                }
            }
        };
        let mut added = String::new();
        if !base.trim().is_empty() {
            added.push('\n');
            if !base.ends_with("\n\n") {
                added.push('\n');
            }
        }
        added.push_str(&format!(
            "## Page {page}: {asked}\n\n> {quote}\n\n{}\n",
            answer.trim()
        ));
        let text = format!("{base}{added}");
        if let Err(e) = crate::notes::save(&root, &document, &text) {
            self.say(format!("Could not keep the answer in Notes: {e}"));
            return;
        }
        if let Some(index) = open {
            // The answer is in the note tab's words too, after what was typed there, so the
            // tab's next save writes both rather than the words from before.
            let editor = &mut self.editors[index];
            let end = editor.buffer.rope().len_chars();
            editor
                .buffer
                .replace_range(&mut editor.selections, end, end, &added);
        }
        self.side = None;
        self.say(format!("Kept in {file}'s Document Notes"));
    }

    /// Where the card stands and what it holds, while its words are on screen.
    pub(super) fn side_card(&self) -> Option<Card> {
        let side = self.side.as_ref()?;
        if !self.nothing_over() || self.settings_page.is_some() {
            return None;
        }
        // The rows its words are on, the column they start at, and the area it stands in.
        let (area, first, last, starts) = match &side.about {
            About::Page { editor, range, .. } => {
                let pane = self.panes.iter().position(|i| i == editor)?;
                let area = self.pane_area(pane);
                let ed = self.editors.get(*editor)?;
                let (start, end) = *range;
                let first = ed.cell_of(area, start).map_or(area.y, |(_, row)| row);
                let last = ed
                    .cell_of(area, end.saturating_sub(1).max(start))
                    .map_or(area.bottom().saturating_sub(1), |(_, row)| row);
                let starts = ed
                    .cell_of(area, start)
                    .map_or(f32::from(area.x + INSET), |(x, _)| x);
                (area, first, last, starts)
            }
            About::Output { rows, column, .. } => {
                let area = self.dock_screen()?;
                (area, rows.0, rows.1, f32::from(*column))
            }
            // Over the reader, under its bar: the page in front is what's being asked about,
            // in its document tab or the side pane's preview.
            About::Pdf { .. } => {
                let area = self.pdf_where().and_then(|at| self.pdf_area_of(at))?;
                let column = f32::from(area.x + INSET);
                (area, area.y + 1, area.y + 1, column)
            }
        };

        let preview = |width| self.preview_rows(side, width);
        self.ask_surface()
            .layout(&side.model(&preview), (area, first, last, starts))
    }
    /// What the question will send, exactly: the file, page, quote and the whole material
    /// the prompt carries, read from the same `About` the prompt is built from. Shown before
    /// anything is sent; the arrows scroll it.
    fn preview_rows(&self, side: &Side, width: f32) -> Vec<Row> {
        let measure = &*self.view.measure;
        let mut rows = vec![Row::Head("What Ask will send".to_string(), String::new())];
        match &side.about {
            About::Pdf {
                file,
                page,
                text,
                region,
            } => {
                rows.push(Row::Words(format!("{file}, page {page}")));
                if region.is_some() {
                    if let Some(crop) = &side.crop {
                        let where_ = self.relative(crop);
                        for line in threads::wrap(
                            &format!(
                                "A region on the page, not a passage. Its picture, cropped from \
                                 the rendered page, is at {where_} and will be sent."
                            ),
                            width,
                            measure,
                        ) {
                            rows.push(Row::Words(line));
                        }
                    } else if side.cli.is_some_and(Cli::accepts_images) {
                        rows.push(Row::Words(
                            "A region on the page. Its picture will be sent.".to_string(),
                        ));
                    } else {
                        rows.push(Row::Words(
                            "Words only: the region's picture isn't sent.".to_string(),
                        ));
                    }
                } else if !side.quote.trim().is_empty() {
                    for line in
                        threads::wrap(&format!("Quoted words: {}", side.quote), width, measure)
                    {
                        rows.push(Row::Words(line));
                    }
                }
                if text.trim().is_empty() {
                    if side.crop.is_some() {
                        rows.push(Row::Words(
                            "This page has no text layer; its picture is sent.".to_string(),
                        ));
                    } else {
                        rows.push(Row::Words(
                            "This page has no text layer, so no words of it are sent; the answer \
                             says what's missing."
                                .to_string(),
                        ));
                    }
                } else {
                    rows.push(Row::Words(
                        "The whole page, as the agent gets it:".to_string(),
                    ));
                    for line in threads::wrap(text.trim(), width, measure) {
                        rows.push(Row::Words(line));
                    }
                }
            }
            About::Page { file, .. } => {
                rows.push(Row::Words(file.to_string()));
                if !side.quote.trim().is_empty() {
                    for line in threads::wrap(
                        &format!("The words the question is on: {}", side.quote),
                        width,
                        measure,
                    ) {
                        rows.push(Row::Words(line));
                    }
                }
                rows.push(Row::Words(
                    "The whole document is sent with the question.".to_string(),
                ));
            }
            About::Output { tab, text, .. } => {
                rows.push(Row::Words(format!("{tab}'s output")));
                for line in threads::wrap(text.trim(), width, measure) {
                    rows.push(Row::Words(line));
                }
            }
        }
        rows
    }

    /// The card, over the page and under any menu.
    pub(super) fn draw_side(&self, grid: &mut Grid) {
        let Some(card) = self.side_card() else {
            return;
        };
        let Some(side) = self.side.as_ref() else {
            return;
        };

        let preview = |width| self.preview_rows(side, width);
        self.ask_surface().draw(grid, &card, &side.model(&preview));
    }
    pub(super) fn ask_surface(&self) -> Surface<'_> {
        Surface {
            theme: &self.view.theme,
            measure: &*self.view.measure,
            markdown: &crate::card_page::Pages,
            pointer: self.view.hover.map(|_| self.view.pointer),
            sheets: Some(self),
        }
    }
}
impl Sheets for App {
    fn over_pane(&self, area: Rect) -> bool {
        self.dock_area() == Some(self.card_sheet(area))
    }
    fn edges(&self, grid: &mut Grid) {
        self.draw_sheets(grid);
        self.draw_sheet_edges(grid);
    }
}
impl Side {
    fn model<'a>(&'a self, preview: &'a dyn Fn(f32) -> Vec<Row>) -> Model<'a> {
        let pdf = match &self.about {
            About::Pdf {
                file, page, text, ..
            } => Some((file.as_str(), *page, text.trim().is_empty())),
            _ => None,
        };
        Model {
            phase: &self.phase,
            quote: &self.quote,
            asked: &self.asked,
            cli: self.cli,
            field: self.field.as_ref(),
            answer: &self.answer,
            doing: &self.doing,
            top: self.top,
            choice: self.main.as_ref().map(|_| self.copy),
            pdf,
            preview: self.preview.then_some(preview),
            state: false,
            sign_in: false,
        }
    }
}
