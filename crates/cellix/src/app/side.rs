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

/// The most columns of words the card has: wider than a comment's glance card, which shows a
/// few rows of a comment, since an answer can run to a paragraph or two.
const WIDE: u16 = 56;
/// The fewest columns of words, under which there's no card.
const NARROWEST: u16 = 24;
/// Columns from the card's edge to its words, as every card's.
const INSET: u16 = 2;
/// The most rows of answer shown at once; past it the wheel scrolls them.
const ANSWER_ROWS: usize = 14;
/// What the buttons say.
pub(super) const ASK: &str = "Ask";
pub(super) const COPY: &str = "Copy";
pub(super) const FOLLOW_UP: &str = "Follow Up";
pub(super) const MAKE_COMMENT: &str = "Make a Comment";
pub(super) const DISMISS: &str = "Dismiss";
pub(super) const TRY_AGAIN: &str = "Try Again";
pub(super) const SET_UP: &str = "Open Integrations";
pub(super) const CANCEL: &str = "Cancel";
/// Keeps the question and its answer in the document's own Notes entry.
pub(super) const KEEP: &str = "Keep in Notes";
/// The choice that asks in a copy of the working agent's conversation.
pub(super) const WITH_AGENT: &str = "With the agent's conversation";
/// The button that shows exactly what Ask will send before it sends it.
pub(super) const PREVIEW: &str = "Preview";
pub(super) const BACK: &str = "Back";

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

/// Where the card is in its life.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// The field, waiting for a question.
    Asking,
    /// Asked; the answer is coming.
    Waiting,
    Answered,
    /// No answer, and why, in words.
    Failed(String),
    /// Nothing installed to ask: the one the setting names, or none.
    Missing(Option<Cli>),
}

/// The side question under way.
pub(super) struct Side {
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

/// How many lines of a long question Ask's field shows; past them it keeps the caret's in view.
const FIELD_ROWS: usize = 5;

/// What the card holds, row by row between its edges.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    /// The question, or what the card asks for, bold; at its end, quietly, who answers.
    Head(String, String),
    /// A line of a field: its words, or its hint while empty, the caret's place in them, what's
    /// selected of them, and where the line starts in the field's text. A field longer than its
    /// box is several, each a line of its words wrapped as a comment's are, under one box.
    Field(String, bool, Option<usize>, Option<(usize, usize)>, usize),
    /// The choice of the agent's conversation, and whether it's chosen.
    Choice(bool),
    /// A row of what's wrong, or of what Ask will send.
    Words(String),
    /// A row of the answer, laid out as a page lays out its Markdown (`card_page`): a table
    /// in its columns, a heading, a list, code. It's a row of the answer as written, its marks
    /// and all, where `Words` showed the marks of a table as rows of pipes.
    Page(Box<crate::rendered::Row>),
    /// What it's doing, quietly, while nothing's come.
    Doing(String),
    /// The pages the question was sent, and the pages the answer cites among them — what a
    /// claim rests on. A supplied page alone is context, not evidence.
    Evidence { sent: Vec<usize>, cited: Vec<usize> },
    /// The page a local answer is about, where no agent saw anything: a real place, and
    /// nothing said to have been sent.
    Here(Vec<usize>),
    /// Pages the answer names that were never sent with the question: references the card
    /// can't back with the material the answer was given.
    Unsupported(Vec<usize>),
}

/// Why a page stands under an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Why {
    /// Sent with the question: the context the answer had.
    Sent,
    /// Cited by the answer among what was sent: evidence for a claim.
    Cited,
    /// The page a local answer is about.
    Here,
}

/// The card as it stands.
pub(super) struct Card {
    pub area: Rect,
    rows: Vec<Row>,
    /// The buttons, each as (label, cells, column), on their rows.
    buttons: Vec<Vec<(&'static str, String, u16)>>,
    /// The pages shown under an answer, where each is drawn and why it's there.
    evidence: Vec<(usize, Rect, Why)>,
    /// Which button on the last row is the one to press, filled.
    filled: Option<&'static str>,
}

impl Card {
    /// The pages shown under an answer, as drawn: each with where a press opens it and why.
    #[cfg(test)]
    pub(super) fn evidence(&self) -> &[(usize, Rect, Why)] {
        &self.evidence
    }

    /// Which button is the card's primary one, for a test: the filled one wherever it
    /// stands.
    #[cfg(test)]
    pub(super) fn filled(&self) -> Option<&'static str> {
        self.filled
    }

    /// The row of the card's first button row.
    fn button_row(&self) -> u16 {
        self.area
            .bottom()
            .saturating_sub(1 + self.buttons.len() as u16)
    }
}

/// The answer's words as they're laid out on the card: what a place in a row of it counts from.
fn answer_words(side: &Side) -> &str {
    side.answer.trim()
}

/// The web addresses in an answer, as the letters they take of its words: a link's words and
/// a bare address both show as a link, and a press on either opens it.
fn answer_links(words: &str) -> Vec<(usize, usize)> {
    crate::card_page::char_spans(words, &threads::web_spans(words))
}

/// The pages an answer cites as "p. 3" or "page 3", in the order it names them, once each.
fn cited_pages(answer: &str) -> Vec<usize> {
    let mut pages: Vec<usize> = Vec::new();
    let words: Vec<&str> = answer.split_whitespace().collect();
    let mut take = |token: &str| {
        let digits = token.trim_matches(|c: char| !c.is_ascii_digit());
        if let Ok(page) = digits.parse::<usize>()
            && page > 0
            && !pages.contains(&page)
        {
            pages.push(page);
        }
    };
    for pair in words.windows(2) {
        let word = pair[0].to_ascii_lowercase();
        if matches!(word.as_str(), "p." | "p" | "page" | "(p.") {
            take(pair[1]);
        }
    }
    for word in &words {
        let lower = word.to_ascii_lowercase();
        if let Some(rest) = lower
            .strip_prefix("p.")
            .or_else(|| lower.strip_prefix("(p."))
            && !rest.is_empty()
        {
            take(rest);
        }
    }
    pages
}

/// What a page under an answer says: the supplied context, the answer's evidence for a claim
/// among what was sent, or the place a local answer is about.
fn evidence_label(page: usize, why: Why) -> String {
    match why {
        Why::Sent => format!("Sent p. {page}"),
        Why::Cited => format!("Cited p. {page}"),
        Why::Here => format!("On p. {page}"),
    }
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
        let (phase, cli) = match self.side_cli() {
            Ok(cli) => (Phase::Asking, Some(cli)),
            Err(missing) => (Phase::Missing(missing), None),
        };
        let main = cli
            .filter(|cli| cli.copies())
            .and_then(|_| self.copyable_session());
        let field = (phase == Phase::Asking).then(TextBox::default);
        self.side = Some(Side {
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
        });
        self.view.glance = None;
    }

    /// Asks the card's question: what was typed, or a quick one by its label.
    fn side_ask(&mut self, typed: &str) {
        // A region an agent can see is cropped from the rendered page before the question
        // goes, so the prompt carries the picture's path.
        self.ensure_crop(false);
        let Some(side) = self.side.as_ref() else {
            return;
        };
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
            if let Some(side) = self.side.as_mut() {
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
                    let (prompt, version) = self.side_first(&question, false);
                    (prompt, None, false, version)
                }
            }
        } else if side.copy && side.main.is_some() {
            let (prompt, version) = self.side_first(&question, true);
            (prompt, side.main.clone(), true, version)
        } else {
            self.side_question(cli, &question)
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
                prompt: self.side_first(&question_words, false).0,
                resume: None,
                ..question.clone()
            });
        let running = self.side_start(&question);
        if let Some(side) = self.side.as_mut() {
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
    fn side_first(&self, question: &str, copy: bool) -> (String, u64) {
        let Some(side) = self.side.as_ref() else {
            return (String::new(), 0);
        };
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
    fn side_question(&self, cli: Cli, question: &str) -> (String, Option<String>, bool, u64) {
        let Some(side) = self.side.as_ref() else {
            return (String::new(), None, false, 0);
        };
        let About::Page {
            editor,
            range,
            file,
        } = &side.about
        else {
            let (prompt, version) = self.side_first(question, false);
            return (prompt, None, false, version);
        };
        let kept = self.side_kept.get(file).filter(|kept| kept.cli == cli);
        let (prompt, version) = self.side_first(question, false);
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
        let Some(side) = self.side.as_mut() else {
            return false;
        };
        let Some(running) = side.running.as_ref() else {
            return false;
        };
        let news: Vec<News> = running.news.try_iter().collect();
        if news.is_empty() {
            return false;
        }
        let mut keep = None;
        let mut again = None;
        for item in news {
            match item {
                News::Session(id) => {
                    side.session = Some(id.clone());
                    if !side.copy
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
            if let Some(About::Page { file, .. }) = self.side.as_ref().map(|s| s.about.clone()) {
                self.side_kept.remove(&file);
            }
            let running = self.side_start(&fresh);
            if let Some(side) = self.side.as_mut() {
                side.prompt = fresh.prompt.clone();
                side.session = None;
                side.running = Some(running);
            }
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
        let area = card.area;
        // The field's lines, each with its row, its words and where they start.
        let lines: Vec<(u16, &str, usize)> = card
            .rows
            .iter()
            .enumerate()
            .filter_map(|(n, r)| match r {
                Row::Field(words, hint, _, _, start) => {
                    let words = if *hint { "" } else { words.as_str() };
                    Some((area.y + 1 + n as u16, words, *start))
                }
                _ => None,
            })
            .collect();
        let (top, bottom) = (lines.first()?.0, lines.last()?.0);
        let x = area.x + INSET;
        let right = area.right().saturating_sub(INSET);
        let on = (top..=bottom).contains(&mouse.y) && mouse.x + 1 >= x && mouse.x < right;
        if !clamp && !on {
            return None;
        }
        let row = mouse.y.clamp(top, bottom);
        let (_, text, line_start) = *lines.iter().find(|(y, _, _)| *y == row)?;
        let lead = self.card_lead(area);
        let inset = measures::columns(Self::card_room(), &*self.view.measure);
        let start = match inset {
            Some(inset) => {
                let left = f32::from(area.x) + lead + inset;
                let pad = measures::columns(COMMAND_PADDING, &*self.view.measure);
                left + pad.unwrap_or(0.0)
            }
            None => f32::from(x),
        };
        let mut edge = if self.view.measure.in_cells() {
            start.floor()
        } else {
            start
        };
        let advances = self.view.measure.advances(text, Font::default());
        let mut letters = 0;
        for advance in advances.iter() {
            if mouse.fine_x < edge + advance / 2.0 {
                break;
            }
            edge += advance;
            letters += 1;
        }
        // Past a wrapped line's last letter is the next line's start, which is the same place.
        Some(
            line_start
                + text
                    .char_indices()
                    .nth(letters)
                    .map_or(text.len(), |(at, _)| at),
        )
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
        let at = mouse.at();
        // A page the answer cites, which opens in the reader behind the card.
        if let Some((page, _, _)) = card
            .evidence
            .iter()
            .find(|(_, rect, _)| rect.contains(mouse.x, mouse.y))
        {
            self.open_pdf_page(*page);
            return;
        }
        let pressed = card.buttons.iter().enumerate().find_map(|(n, row)| {
            let y = card.button_row() + n as u16;
            row.iter().find_map(|(label, cells, x)| {
                let width = cells.chars().count() as u16;
                on_large_button((*x, y), width, at).then_some(*label)
            })
        });
        if let Some(label) = pressed {
            self.side_button(label);
            return;
        }
        // The choice of the agent's conversation, anywhere on its row.
        let top = card.area.y + 1;
        let row = mouse.y.checked_sub(top).map(usize::from);
        // A link in the answer, which opens as a page's does.
        if let Some(Row::Page(laid)) = row.and_then(|r| card.rows.get(r))
            && let Some(side) = self.side.as_ref()
        {
            let words = answer_words(side);
            let links = answer_links(words);
            let x = mouse.fine_x - f32::from(card.area.x + INSET);
            let at = crate::card_page::glyph_at(laid, x).and_then(|g| g.at);
            let address = at.and_then(|at| {
                let link = links
                    .iter()
                    .find(|(s, e)| *s <= at && at < *e)
                    .or_else(|| {
                        let spans = threads::web_spans(words);
                        let (s, e) = crate::card_page::link_span(words, at, &spans)?;
                        let found = crate::card_page::char_spans(words, &[(s, e)]);
                        links.iter().find(|span| Some(*span) == found.first())
                    })?;
                Some(
                    words
                        .chars()
                        .skip(link.0)
                        .take(link.1 - link.0)
                        .collect::<String>(),
                )
            });
            if let Some(address) = address {
                self.open_linked(super::links::Linked::Web(address));
                return;
            }
        }
        if let Some(Row::Choice(_)) = row.and_then(|r| card.rows.get(r))
            && let Some(side) = self.side.as_mut()
        {
            side.copy = !side.copy;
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
        let id = cellix_review::threads::next_id(&self.threads);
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
        if !matches!(self.view.overlay, Overlay::None) || self.settings_page.is_some() {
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
        let room = area.w.saturating_sub(2 + INSET * 2);
        let words = WIDE.min(room);
        if words < NARROWEST {
            return None;
        }
        let wide = words + INSET * 2;
        let width = f32::from(words);
        let mut rows = self.side_rows(side, width);
        let buttons = self.side_labels(side);
        // The buttons on as few rows as they fit on, each row ending at the card's right.
        let mut lines: Vec<Vec<&'static str>> = vec![Vec::new()];
        let mut used = 0;
        for label in buttons {
            let cells = measures::button_cells(label, &*self.view.measure)
                .chars()
                .count() as u16;
            // Showing what'll be sent and sending it stand clear of the quick questions by
            // a wider gap, not a row of their own: a row grew the card into the words below
            // a long question.
            let gap = if label == PREVIEW && used > 0 {
                BUTTON_GAP * 3
            } else if used == 0 {
                0
            } else {
                BUTTON_GAP
            };
            let more = if used == 0 { cells } else { cells + gap };
            if used > 0 && used + more > words {
                lines.push(Vec::new());
                used = 0;
            }
            used += if used == 0 { cells } else { cells + gap };
            if let Some(line) = lines.last_mut() {
                line.push(label);
            }
        }
        // Edges, rows, a gap where a row has no room, and the buttons.
        let fixed = 2 + self.card_gap() + lines.len() as u16;
        let wanted = rows.len() as u16 + fixed;
        let under = area.bottom().saturating_sub(last + 1);
        let over = first.saturating_sub(area.y);
        let (top, tall) = if wanted <= under {
            (last + 1, wanted)
        } else if wanted <= over {
            (first - wanted, wanted)
        } else if under >= over {
            (last + 1, under)
        } else {
            (area.y, over)
        };
        if tall < fixed + 1 {
            return None;
        }
        // Too tall for the room: the answer's rows scroll, the head and the field stay.
        let fits = usize::from(tall - fixed);
        if rows.len() > fits {
            let head = rows
                .iter()
                .take_while(|r| matches!(r, Row::Head(..)))
                .count();
            let tail = rows
                .iter()
                .rev()
                .take_while(|r| matches!(r, Row::Field(..)))
                .count();
            let body = rows.len() - head - tail;
            let shown = fits.saturating_sub(head + tail).max(1);
            let skip = side.top.min(body.saturating_sub(shown));
            let mut kept: Vec<Row> = rows[..head].to_vec();
            kept.extend(
                rows[head + skip..head + skip + shown.min(body)]
                    .iter()
                    .cloned(),
            );
            kept.extend(rows[rows.len() - tail..].iter().cloned());
            rows = kept;
        }
        let tall = rows.len() as u16 + fixed;
        let left = if matches!(side.about, About::Pdf { .. }) {
            // Over the reader, the card keeps a column of ground from either side of the pane.
            area.x + area.w.saturating_sub(wide + 1) / 2
        } else {
            (starts - f32::from(INSET)).round().max(0.0) as u16
        };
        let left = left
            .min(area.right().saturating_sub(wide + 1))
            .max(area.x + 1);
        let card_area = Rect::new(left, top, wide, tall);
        let first_buttons = card_area.bottom().saturating_sub(1 + lines.len() as u16);
        let placed = lines
            .iter()
            .enumerate()
            .map(|(n, labels)| {
                let row = Rect::new(card_area.x, first_buttons + n as u16, card_area.w, 1);
                let cells = self.card_buttons_right(row, labels);
                labels
                    .iter()
                    .zip(cells)
                    .map(|(label, (cells, x))| (*label, cells, x))
                    .collect()
            })
            .collect();
        let filled = match side.phase {
            Phase::Asking => Some(ASK),
            _ if side.field.is_some() => Some(ASK),
            Phase::Missing(_) => Some(SET_UP),
            // Keeping a document's answer is what the card is for.
            Phase::Answered if matches!(&side.about, About::Pdf { .. }) => Some(KEEP),
            _ => None,
        };
        // Where the sent and cited pages are drawn, and what a press on each opens.
        let evidence = rows
            .iter()
            .enumerate()
            .find_map(|(n, row)| match row {
                Row::Evidence { sent, cited } => Some((
                    n as u16,
                    sent.iter()
                        .map(|page| (*page, Why::Sent))
                        .chain(cited.iter().map(|page| (*page, Why::Cited)))
                        .collect::<Vec<_>>(),
                )),
                Row::Here(pages) => Some((
                    n as u16,
                    pages.iter().map(|page| (*page, Why::Here)).collect(),
                )),
                _ => None,
            })
            .map(|(n, pages)| {
                let y = card_area.y + 1 + n;
                let mut x = card_area.x + INSET;
                let mut placed = Vec::new();
                for (page, why) in pages {
                    let label = evidence_label(page, why);
                    // Its letters' room at the least, so no reference loses its number.
                    let wide = (self.view.measure.width(&label, Font::default()).ceil() as u16)
                        .max(label.chars().count() as u16)
                        .max(1);
                    if x + wide > card_area.right().saturating_sub(INSET) {
                        break;
                    }
                    placed.push((page, Rect::new(x, y, wide, 1), why));
                    x += wide + 1;
                }
                placed
            })
            .unwrap_or_default();
        Some(Card {
            area: card_area,
            rows,
            buttons: placed,
            evidence,
            filled,
        })
    }

    /// The card's buttons, in order, the one to press last.
    fn side_labels(&self, side: &Side) -> Vec<&'static str> {
        if side.preview {
            return vec![BACK, ASK];
        }
        let quick = ask::QUICK.iter().map(|(label, _)| *label);
        match &side.phase {
            Phase::Asking => quick.chain([PREVIEW, ASK]).collect(),
            _ if side.field.is_some() => vec![CANCEL, ASK],
            Phase::Waiting => vec![DISMISS],
            Phase::Answered => {
                // Cellix answered here only when no agent was run: a scan answered from its
                // picture still has the agent that saw it.
                let local = side.cli.is_none()
                    && matches!(&side.about, About::Pdf { text, .. } if text.trim().is_empty());
                let mut labels = vec![COPY];
                // A local answer has no conversation to follow up in.
                if !local {
                    labels.push(FOLLOW_UP);
                }
                labels.push(MAKE_COMMENT);
                // A question about a document can be kept in its own Notes, outside it.
                if matches!(&side.about, About::Pdf { .. }) {
                    labels.push(KEEP);
                }
                labels.push(DISMISS);
                labels
            }
            Phase::Failed(_) => vec![DISMISS, TRY_AGAIN],
            Phase::Missing(_) => vec![DISMISS, SET_UP],
        }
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

    /// A field's rows: its words wrapped to its box, as a comment's are in theirs, at most
    /// `FIELD_ROWS` of them, the ones round the caret when there are more. Its words went on
    /// one row, past the box's right edge, where they couldn't be seen.
    fn field_rows(&self, field: &TextBox, hint: &str, width: f32) -> Vec<Row> {
        if field.is_empty() {
            return vec![Row::Field(hint.to_string(), true, Some(0), None, 0)];
        }
        let text = field.text();
        // Inside the box: its padding each side where there are pictures, and room at the
        // right for the caret and Vim's mode.
        let pad = measures::columns(COMMAND_PADDING, &*self.view.measure).unwrap_or(0.0);
        let mode = field.mode_word().map_or(0.0, |word| {
            self.view.measure.width(word, Font::default()) + 1.0
        });
        let inside = (width - pad * 2.0 - mode - 1.0).max(4.0);
        let spans = crate::threads::wrap_spans(text, inside, &*self.view.measure);
        let (caret, selected) = (field.caret(), field.selection());
        // At one line's end and the next one's start, it's at the start of the next.
        let on = spans
            .iter()
            .rposition(|(start, end)| *start <= caret && caret <= *end)
            .unwrap_or(0);
        let first = on
            .saturating_sub(FIELD_ROWS - 1)
            .min(spans.len().saturating_sub(FIELD_ROWS));
        spans
            .iter()
            .enumerate()
            .skip(first)
            .take(FIELD_ROWS)
            .map(|(index, &(start, end))| {
                let at = (index == on).then(|| caret - start);
                let in_line = selected
                    .map(|(a, b)| (a.clamp(start, end) - start, b.clamp(start, end) - start))
                    .filter(|(a, b)| a < b);
                Row::Field(text[start..end].to_string(), false, at, in_line, start)
            })
            .collect()
    }

    /// What the card says, row by row, its words set to `width` columns.
    fn side_rows(&self, side: &Side, width: f32) -> Vec<Row> {
        let measure = &*self.view.measure;
        let local = side.cli.is_none()
            && matches!(&side.about, About::Pdf { text, .. } if text.trim().is_empty());
        let who = if local && matches!(side.phase, Phase::Answered) {
            // Cellix answered here; no agent saw the question.
            "Cellix".to_string()
        } else {
            side.cli.map_or("", Cli::name).to_string()
        };
        let shown_quote = {
            let words: Vec<&str> = side.quote.split_whitespace().collect();
            let mut shown = words.iter().take(6).copied().collect::<Vec<_>>().join(" ");
            if words.len() > 6 {
                shown.push('…');
            }
            shown
        };
        if side.preview {
            return self.preview_rows(side, width);
        }
        let mut rows = Vec::new();
        // A PDF's question names the file and page it is about, which may not be the tab in
        // front: the document's Notes can stand there while the page is read.
        if let About::Pdf { file, page, .. } = &side.about {
            rows.push(Row::Doing(format!("on {file}, page {page}")));
        }
        match &side.phase {
            Phase::Asking => {
                rows.push(Row::Head(format!("Ask {who}"), String::new()));
                let field = side.field.clone().unwrap_or_default();
                let hint = format!("Ask about ‘{shown_quote}’…");
                rows.extend(self.field_rows(&field, &hint, width));
                if side.main.is_some() {
                    rows.push(Row::Choice(side.copy));
                }
            }
            Phase::Missing(named) => {
                rows.push(Row::Head("Ask needs an agent".to_string(), String::new()));
                let why = match named {
                    Some(cli) => format!(
                        "The Default agent is {}, which isn't installed here. Install it, or \
                         pick another in Settings › Integrations.",
                        cli.name()
                    ),
                    None => "Ask runs Claude Code, Codex or Gemini CLI once in the background, \
                             and none of them is installed here."
                        .to_string(),
                };
                for line in threads::wrap(&why, width, measure) {
                    rows.push(Row::Words(line));
                }
            }
            phase => {
                rows.push(Row::Head(side.asked.clone(), who));
                let body = match phase {
                    Phase::Failed(why) => why.clone(),
                    _ => side.answer.clone(),
                };
                if body.trim().is_empty() {
                    let doing = if side.doing.is_empty() {
                        "Thinking…".to_string()
                    } else {
                        format!("{}…", side.doing)
                    };
                    rows.push(Row::Doing(doing));
                } else if matches!(phase, Phase::Failed(_)) {
                    let lines = threads::wrap(body.trim(), width, measure);
                    let most = lines.len().min(ANSWER_ROWS.max(1));
                    let skip = side.top.min(lines.len().saturating_sub(most));
                    for line in lines.into_iter().skip(skip).take(most) {
                        rows.push(Row::Words(line));
                    }
                } else {
                    // The answer as a page shows Markdown, at the card's width.
                    let laid = crate::card_page::lay_out(answer_words(side), width, 100, measure);
                    let most = laid.len().min(ANSWER_ROWS.max(1));
                    let skip = side.top.min(laid.len().saturating_sub(most));
                    for row in laid.into_iter().skip(skip).take(most) {
                        rows.push(Row::Page(Box::new(row)));
                    }
                    // A table's or code's box ending the answer keeps a row of air over the
                    // buttons, as its words would: its foot stood 12 px over them. On cells
                    // there's no box, and the card's own gap is the air.
                    if let Some(Row::Page(last)) = rows.last()
                        && (last.table.is_some() || last.shaded)
                        && !measure.in_cells()
                    {
                        rows.push(Row::Doing(String::new()));
                    }
                }
                // What the question was sent, and what the answer cites among it. A page the
                // answer names that wasn't sent is said to be just that, not shown as
                // evidence; a supplied page is context even when nothing is cited.
                if matches!(phase, Phase::Answered)
                    && let About::Pdf { page, .. } = &side.about
                    && local
                {
                    // Nothing was sent to anyone: the page here is a place, not evidence.
                    rows.push(Row::Here(vec![*page]));
                } else if matches!(phase, Phase::Answered)
                    && let About::Pdf { page, .. } = &side.about
                {
                    let sent = vec![*page];
                    let named = cited_pages(&side.answer);
                    let cited: Vec<usize> = named
                        .iter()
                        .copied()
                        .filter(|named| sent.contains(named))
                        .collect();
                    let unsupported: Vec<usize> = named
                        .iter()
                        .copied()
                        .filter(|named| !sent.contains(named))
                        .collect();
                    rows.push(Row::Evidence { sent, cited });
                    if !unsupported.is_empty() {
                        rows.push(Row::Unsupported(unsupported));
                    }
                }
                if let Some(field) = &side.field {
                    rows.extend(self.field_rows(field, "Ask a follow-up…", width));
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
        let theme = &self.view.theme;
        let area = card.area;
        // Words last, whatever's over its buttons: its panel and words stand the same as the
        // field gives way to the answer, where a field's card stood 7 px higher.
        let last = measures::DialogLast::Words;
        // Into its first column as a corner card's is (`card_lead`), so its words, two columns
        // into its cells, are 24 px in from its line, as its field and its buttons are.
        let lead = self.card_lead(area);
        self.draw_card_led(grid, area, (lead, last, 0.0));
        // What stands inside it, its field and a chip, `card_room` from its line, where there
        // are pictures: a column into its cells, its field stood 20 px from it (q1-ask-field).
        let inset = measures::columns(Self::card_room(), &*self.view.measure);
        let inside = inset.map(|inset| {
            let left = f32::from(area.x) + lead + inset;
            (left, f32::from(area.right()) - inset - left)
        });
        let words_from = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style { bold: true, ..base };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let x = area.x + INSET;
        let right = area.right().saturating_sub(INSET);
        let mut caret = None;
        // What the answer's words stand on, as a page's: a table's box and lines, code's ground.
        let paged: Vec<(&crate::rendered::Row, f32)> = (card.rows.iter().enumerate())
            .filter_map(|(n, row)| match row {
                Row::Page(laid) => Some((&**laid, f32::from(area.y + 1 + n as u16))),
                _ => None,
            })
            .collect();
        let look = (&*self.view.measure, theme);
        let place = (f32::from(x), f32::from(right), theme.popup);
        crate::card_page::draw_blocks(grid, &paged, place, look);
        let words = answer_words(side);
        let links = answer_links(words);
        let linked = |g: &crate::rendered::Glyph| {
            g.tone == crate::rendered::Tone::Link
                || g.at
                    .is_some_and(|at| links.iter().any(|(s, e)| *s <= at && at < *e))
        };
        for (n, row) in card.rows.iter().enumerate() {
            let y = area.y + 1 + n as u16;
            match row {
                Row::Page(laid) => {
                    let place = crate::card_page::Look {
                        x: f32::from(x),
                        y,
                        right: f32::from(right),
                        ground: theme.popup,
                        words: theme.text.fg,
                        selected: None,
                        linked: &linked,
                    };
                    crate::card_page::draw_row(grid, laid, &place, look);
                }
                Row::Head(text, who) => {
                    let running = side.running.is_some();
                    let who_wide = if who.is_empty() {
                        0
                    } else {
                        let font = Font::default();
                        let wide = self.view.measure.width(who, font).ceil() as u16;
                        wide + if running { 3 } else { 1 }
                    };
                    let end = right.saturating_sub(who_wide);
                    grid.label(x, y, text, strong, end);
                    if !who.is_empty() {
                        // Where its field and its buttons end, where there are pictures: two
                        // columns in, it ended 37 px inside the card's line where they end 25
                        // in (the release review of 0.12.0, q4-ask-follow-up).
                        let ends = inside.map_or(f32::from(right), |(left, wide)| left + wide);
                        grid.label_right_at(ends, right, y, who, dim, 100);
                        if running {
                            let font = Font::default();
                            let at = ends - self.view.measure.width(who, font) - 2.0;
                            grid.spinner(at, y, measures::WAIT_SPIN, theme.accent, base);
                        }
                    }
                }
                Row::Field(text, hint, at, selected, _) => {
                    // The field's lines stand under one box, drawn with its first.
                    let first = n == 0 || !matches!(card.rows[n - 1], Row::Field(..));
                    let lines = card.rows[n..]
                        .iter()
                        .take_while(|r| matches!(r, Row::Field(..)))
                        .count() as u16;
                    let last_line =
                        n + 1 == card.rows.len() || !matches!(card.rows[n + 1], Row::Field(..));
                    let wide_box = area.w.saturating_sub(INSET * 2 - 2);
                    let boxed = Rect::new(x - 1, y, wide_box, 1);
                    let well = Style {
                        fg: theme.text.fg,
                        bg: theme.popup_input(),
                        ..base
                    };
                    grid.fill(boxed, well);
                    // What's typed `COMMAND_PADDING` into it, as in a card's box for a command.
                    let start = match inside {
                        Some((left, wide)) => {
                            if first {
                                let air = cellix_render::FIELD_AIR;
                                let all = Rect::new(x - 1, y, wide_box, lines);
                                let ground = Bounds::inset(all, 0.0, 0.0);
                                grid.panel(ground, 0, Some(theme.popup), None);
                                // One line's box is shorter than its row, so it's drawn on the
                                // words' line's scale in the middle of the row; a taller one
                                // on the row's. Its edges stand where one line's would: at the
                                // row's scale they stood 2 px higher and 4 px nearer the last
                                // line's letters, and 4 px nearer the buttons (ui-expert).
                                let edge = match self.view.measure.cell_pixels() {
                                    Some((_, row)) if lines > 1 => {
                                        let row = row.max(1) as f32;
                                        let line = row / self.view.measure.row_air().max(1.0);
                                        let one = (
                                            cellix_render::units(air),
                                            cellix_render::units(1.0 - air * 2.0),
                                        );
                                        cellix_render::stood(one.0, one.1, row, line).0 / row
                                    }
                                    _ => air,
                                };
                                let tall = f32::from(lines) - edge * 2.0;
                                let bounds = Bounds::cells(left, f32::from(y) + edge, wide, tall);
                                let (fill, line) = (theme.popup_input(), theme.focus);
                                grid.panel(bounds, 22, Some(fill), Some(line));
                            }
                            let pad = measures::columns(COMMAND_PADDING, &*self.view.measure);
                            left + pad.unwrap_or(0.0)
                        }
                        None => {
                            if first {
                                let all = Rect::new(x - 1, y, wide_box, lines);
                                grid.field(all, theme.popup, theme.popup_input(), theme.focus);
                            }
                            f32::from(x)
                        }
                    };
                    let style = if *hint {
                        Style {
                            fg: theme.popup_dim,
                            ..well
                        }
                    } else {
                        well
                    };
                    let cell = start.floor() as u16;
                    // What's selected, as the file shows its selection.
                    let mark = |grid: &mut Grid, drawn| {
                        if let Some(range) = *selected {
                            let pair = (&*self.view.measure, theme);
                            let place = (start, cell, y);
                            let ground = theme.popup_input();
                            crate::palette::box_selection(
                                grid,
                                place,
                                text,
                                range,
                                (100, right, crate::palette::BOX_SELECTION_INSET),
                                ground,
                                pair,
                                drawn,
                            );
                        }
                    };
                    mark(grid, false);
                    grid.label_at(start, cell, y, text, style, right, 100);
                    mark(grid, true);
                    // Vim's mode at the field's right, on its last line, as the status bar
                    // says the file's.
                    if let Some(word) = side
                        .field
                        .as_ref()
                        .and_then(TextBox::mode_word)
                        .filter(|_| last_line)
                    {
                        let quiet = Style {
                            fg: theme.popup_dim,
                            ..well
                        };
                        let ends = inside.map_or(f32::from(right), |(left, wide)| left + wide);
                        grid.label_right_at(ends - 1.0, right, y, word, quiet, 80);
                    }
                    if let Some(at) = at {
                        let before = if *hint {
                            ""
                        } else {
                            &text[..(*at).min(text.len())]
                        };
                        let wide = self.view.measure.width(before, Font::default());
                        // Just before the hint, which starts where what's typed will, and just
                        // after the letter it follows, as the palette's field has it.
                        let past = if before.is_empty() { -0.15 } else { 0.05 };
                        caret = Some((start + wide + past, y));
                    }
                }
                Row::Choice(on) => {
                    // A chip, as a kind's is: outlined and quiet, in the accent's colours
                    // once chosen.
                    let font = Font::default();
                    let wide = self.view.measure.width(WITH_AGENT, font);
                    // On the field's edge, where there are pictures.
                    let start = inside.map_or(f32::from(x) - 0.2, |(left, _)| left);
                    let bounds = Bounds::cells(start, f32::from(y) + 0.12, wide + 1.4, 0.76);
                    if *on {
                        grid.panel(bounds, 34, Some(theme.tint), Some(theme.accent));
                    } else {
                        grid.panel(bounds, 34, None, Some(theme.popup_border));
                    }
                    let style = if *on { base } else { dim };
                    let at = start + 0.7;
                    grid.label_at(at, at.floor() as u16, y, WITH_AGENT, style, right, 100);
                }
                Row::Words(text) => {
                    let style = if matches!(side.phase, Phase::Failed(_) | Phase::Missing(_)) {
                        dim
                    } else {
                        base
                    };
                    grid.label(x, y, text, style, right);
                }
                Row::Doing(text) => {
                    grid.label(x, y, text, dim, right);
                }
                Row::Evidence { .. } | Row::Here(_) => {}
                Row::Unsupported(pages) => {
                    let cites = pages
                        .iter()
                        .map(|page| format!("p. {page}"))
                        .collect::<Vec<_>>()
                        .join(", ");
                    let said = format!("Cites {cites} — not in the page sent");
                    let quiet = Style {
                        fg: theme.warning(),
                        ..base
                    };
                    grid.label(x, y, &said, quiet, right);
                }
            }
        }
        // What was sent, quietly, and what the answer cites of it, in the accent: each a
        // press away from its page.
        for (page, rect, why) in &card.evidence {
            let style = Style {
                fg: if *why == Why::Sent {
                    theme.popup_dim
                } else {
                    theme.accent
                },
                underline: true,
                ..base
            };
            let label = evidence_label(*page, *why);
            grid.label(rect.x, rect.y, &label, style, rect.right());
            if let Some(Paint::Text { underline, .. }) = grid.paint.last_mut() {
                *underline = true;
            }
        }
        let lift = self.card_lift(last, 0.0);
        grid.lift_since(words_from, lift);
        if let Some((cx, cy)) = caret {
            grid.set_caret(cx, cy, 0.62);
            // The caret takes the colour of the cell it's in, which before a hint is the hint's:
            // it's the words' colour, as in every box (the ui-expert's review of q1-ask-field).
            if !self.view.measure.in_cells() {
                let cell = Rect::new(cx.max(0.0) as u16, cy, 1, 1);
                grid.set_style(cell, |style| Style {
                    fg: theme.text.fg,
                    ..style
                });
            }
            // Raised with the words it's among.
            if let Some(caret) = &mut grid.caret {
                caret.y -= cellix_render::units(lift);
            }
        }
        for (n, row) in card.buttons.iter().enumerate() {
            let y = card.button_row() + n as u16;
            let labels: Vec<&str> = row.iter().map(|(label, ..)| *label).collect();
            let placed: Vec<(String, u16)> = row
                .iter()
                .map(|(_, cells, x)| (cells.clone(), *x))
                .collect();
            let filled = card
                .filled
                .and_then(|label| labels.iter().position(|l| *l == label));
            self.draw_card_buttons(grid, (y, 0.0), &placed, (&labels, filled));
        }
    }
}
