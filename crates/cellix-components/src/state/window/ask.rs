//! A side question belongs to its window, including its draft and the hits
//! on the last card actually presented. Only the host talks to the agent.
use super::{Applied, Out, Replica, Window};
use crate::{
    ask::{self, Card, Hit, Model, Phase, Surface},
    field::TextBox,
    look::Look,
    markdown,
};
use cellix_input::Command;
use cellix_render::{Grid, Measure};
use cellix_wire::{
    Input, Key, MouseKind,
    ask::{self as wire, Ask, Cli, Event},
    state::{Action, ObjectId, Reply},
};

pub(super) struct Question {
    file: ObjectId,
    revision: u64,
    path: String,
    preview: bool,
    choice: Option<bool>,
    comment: Option<u64>,
    submitting: String,
    range: (u64, u64),
    quote: String,
    agent: u64,
    cli: Option<Cli>,
    turn: Option<u64>,
    pending: Option<u64>,
    phase: Phase,
    field: Option<TextBox>,
    dragging: bool,
    asked: String,
    answer: String,
    doing: String,
    sign_in: bool,
    top: usize,
    generation: u64,
    pub drawn: Option<(u64, Card)>,
    pub visible: Option<(u64, Card)>,
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Question")
            .field("turn", &self.turn)
            .finish_non_exhaustive()
    }
}

impl Question {
    pub fn present(&mut self) {
        self.visible.clone_from(&self.drawn);
    }
    fn model<'a>(&'a self, preview: &'a dyn Fn(f32) -> Vec<ask::Row>) -> Model<'a> {
        Model {
            phase: &self.phase,
            quote: &self.quote,
            asked: &self.asked,
            cli: self.cli,
            field: self.field.as_ref(),
            answer: &self.answer,
            doing: &self.doing,
            top: self.top,
            choice: self.choice,
            pdf: None,
            preview: self.preview.then_some(preview),
            state: true,
            sign_in: self.sign_in,
        }
    }
    fn receive(&mut self, msg: &wire::Answer) {
        let turn = Some(msg.turn);
        if let Event::Agent { cli: result, copy } = msg.event {
            if self.pending == turn
                || (self.agent == msg.turn && self.turn.is_none() && self.pending.is_none())
            {
                self.pending = None;
                self.choice = copy.then_some(false);
                match result {
                    Ok(cli) => self.cli = Some(cli),
                    Err(missing) => {
                        self.phase = Phase::Missing(missing);
                        self.preview = false;
                        self.dragging = false;
                        self.field = None;
                        self.generation += 1;
                    }
                }
            }
            return;
        }
        if self.pending == turn
            && let Event::Started(cli) = msg.event
        {
            self.pending = None;
            self.turn = turn;
            self.asked = std::mem::take(&mut self.submitting);
            self.preview = false;
            self.cli = Some(cli);
            self.field = None;
            self.dragging = false;
            self.phase = Phase::Waiting;
            self.top = 0;
            self.answer.clear();
            self.doing.clear();
            self.sign_in = false;
            self.generation += 1;
            return;
        }
        if self.turn != turn || self.phase != Phase::Waiting {
            return;
        }
        match &msg.event {
            Event::Doing(words) if words.len() <= wire::PIECE => self.doing.clone_from(words),
            Event::Text { at, words } => {
                let at = *at as usize;
                if words.len() > wire::PIECE
                    || !self.answer.is_char_boundary(at)
                    || at + words.len() > wire::ANSWER
                {
                    self.phase = Phase::Failed("The answer could not be read".into());
                } else {
                    self.answer.truncate(at);
                    self.answer.push_str(words);
                }
            }
            Event::Done => self.phase = Phase::Answered,
            Event::Failed { why, sign_in } => {
                self.phase = Phase::Failed(
                    why[..why.floor_char_boundary(why.len().min(wire::PIECE))].to_owned(),
                );
                self.sign_in = *sign_in;
            }
            _ => return,
        }
        if self.phase != Phase::Waiting {
            self.generation += 1;
        }
    }
}

impl Window {
    pub(super) fn take_answers(&mut self, replica: &Replica, applied: &Applied) {
        if let Some(q) = &mut self.ask {
            if applied.snapshot || !replica.shell.tabs.iter().any(|t| t.id == q.file) {
                self.ask = None;
                return;
            }
            for answer in &applied.answers {
                if let Event::Comment(id) = answer.event
                    && q.comment == Some(answer.turn)
                {
                    self.ask = None;
                    self.reveal_answer_comment(id);
                    self.said = Some(
                        "Made a comment of the question and its answer. Reply to send it on".into(),
                    );
                    return;
                }
                q.receive(answer)
            }
        }
    }

    pub(super) fn ask_reply(&mut self, reply: &Reply) {
        if let Some(q) = &mut self.ask
            && (q.pending == Some(reply.serial) || q.comment == Some(reply.serial))
            && reply.correction.is_some()
        {
            q.pending = None;
            q.comment = None;
            self.said = reply.correction.clone();
        }
    }

    pub(super) fn open_ask(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(file) = self.file() else {
            return vec![];
        };
        if replica.minor < wire::SINCE
            || self.preview_tab(file)
            || self.side.focused
            || self.pending() > 0
        {
            self.said = Some(
                if self.pending() > 0 {
                    "Wait for the edits to reach the workspace, then ask again"
                } else {
                    "Select words in a file to ask about"
                }
                .into(),
            );
            return vec![];
        }
        let Some(doc) = replica.doc(file) else {
            return vec![];
        };
        let pane = &self.panes[self.focus];
        let range = if pane.selection().is_some() {
            pane.range(doc)
        } else {
            let line = pane.view().caret.0;
            doc.line(line).and_then(|s| {
                doc.byte_at(line, 0)
                    .map(|from| (from, from + s.len() as u64))
            })
        };
        let Some((from, to)) = range else {
            self.said = Some("Still reading the selection".into());
            return vec![];
        };
        if to.saturating_sub(from) > wire::SELECTION {
            self.said = Some("Select at most 1 MiB to ask about".into());
            return vec![];
        }
        let Some(quote) = doc.text(from, to).filter(|s| !s.trim().is_empty()) else {
            self.said = Some("Select the words to ask about".into());
            return vec![];
        };
        let mut out = self.dismiss_ask(replica);
        out.extend(self.act_on(replica, file, Action::Ask(Ask::Agent)));
        self.ask = Some(Box::new(Question {
            file,
            revision: doc.head.revision,
            path: replica
                .shell
                .tabs
                .iter()
                .find(|t| t.id == file)
                .map(|t| t.path.clone())
                .unwrap_or_default(),
            preview: false,
            choice: None,
            comment: None,
            submitting: String::new(),
            range: (from, to),
            quote,
            agent: self.serial,
            cli: None,
            turn: None,
            pending: None,
            phase: Phase::Asking,
            field: Some(TextBox::default()),
            dragging: false,
            asked: String::new(),
            answer: String::new(),
            doing: String::new(),
            sign_in: false,
            top: 0,
            generation: 0,
            drawn: None,
            visible: None,
        }));
        out
    }

    fn surface<'a>(&'a self, look: Look<'a>) -> Surface<'a> {
        Surface {
            measure: look.measure,
            theme: look.theme,
            markdown: self.comments.markdown.unwrap_or(&markdown::Plain),
            pointer: self.hover.map(|_| self.pointer),
            sheets: None,
        }
    }

    pub(super) fn draw_ask(&mut self, grid: &mut Grid, look: Look<'_>) {
        let Some(q) = self.ask.as_ref().filter(|q| Some(q.file) == self.file()) else {
            return;
        };
        let pane = &self.panes[self.focus];
        let area = pane.area();
        let (a, b) = q.range;
        let (first, last) =
            if let Some(page) = self.page_shown().filter(|_| self.on_page(self.focus)) {
                (page.ask_cell(area, a, false), page.ask_cell(area, b, true))
            } else {
                let mut selected = pane
                    .ink
                    .iter()
                    .zip(area.y..area.bottom())
                    .filter_map(|(r, y)| r.selected.map(|(x, _)| (pane.on_screen(x), y)));
                let first = selected
                    .next()
                    .or_else(|| pane.caret_cell().map(|(x, y)| (f32::from(x), y)));
                (first, selected.next_back().or(first))
            };
        let (x, top) = first.unwrap_or((f32::from(area.x + 2), area.y));
        let end = last.map_or(top, |p| p.1).max(top);
        let surface = self.surface(look);
        let preview = |width| ask::page_preview(&q.path, &q.quote, width, look.measure);
        let model = q.model(&preview);
        let card = surface
            .layout(&model, (area, top, end, x))
            .or_else(|| surface.layout(&model, (area, area.y, area.y, x)));
        if let Some(card) = card {
            surface.draw(grid, &card, &model);
            let generation = q.generation;
            self.ask.as_mut().unwrap().drawn = Some((generation, card));
        }
    }

    fn dismiss_ask(&mut self, replica: &Replica) -> Vec<Out> {
        let Some(q) = self.ask.take() else {
            return vec![];
        };
        if let Some(turn) = q.pending.or(q.turn) {
            return self.act_on(replica, q.file, Action::CancelAsk { turn });
        }
        vec![]
    }

    fn ask_submit(&mut self, words: String) -> Vec<Out> {
        let Some(q) = self.ask.as_mut() else {
            return vec![];
        };
        if q.pending.is_some() {
            return vec![];
        }
        if words.len() > wire::QUESTION {
            self.said = Some("Shorten the question to 8 KiB or less".into());
            return vec![];
        }
        let question = if words.trim().is_empty() {
            wire::QUICK[0].0.to_owned()
        } else {
            words.trim().to_owned()
        };
        let (from, to) = q.range;
        let ask = match q.turn {
            Some(turn) if q.phase == Phase::Answered => Ask::Follow {
                turn,
                question: question.clone(),
            },
            _ => Ask::Start {
                copy_of: (q.choice == Some(true)).then_some(q.agent),
                from,
                to,
                question: question.clone(),
            },
        };
        self.serial += 1;
        q.pending = Some(self.serial);
        q.submitting = question;
        let (file, revision) = (q.file, q.revision);
        vec![self.send(file, revision, Action::Ask(ask))]
    }

    fn ask_button(&mut self, replica: &Replica, label: &str) -> Vec<Out> {
        let q = self.ask.as_mut().unwrap();
        let file = q.file;
        if q.comment.is_some() || (q.pending.is_some() && label != ask::DISMISS) {
            return vec![];
        }
        match label {
            ask::PREVIEW | ask::BACK => {
                q.preview = label == ask::PREVIEW;
                q.top = 0;
                q.generation += 1;
            }
            ask::MAKE_COMMENT => {
                if let Some(turn) = q.turn {
                    q.comment = Some(self.serial + 1);
                    return self.act_on(replica, file, Action::Ask(Ask::Comment { turn }));
                }
            }
            ask::DISMISS => return self.dismiss_ask(replica),
            ask::STOP => {
                let turn = q.turn.take().unwrap();
                q.generation += 1;
                q.phase = Phase::Failed("Stopped".into());
                return self.act_on(replica, file, Action::CancelAsk { turn });
            }
            ask::COPY => {
                self.said = Some("Copied the answer".into());
                return vec![Out::Clipboard(q.answer.clone())];
            }
            ask::FOLLOW_UP => {
                q.field = Some(TextBox::default());
                q.generation += 1;
            }
            ask::CANCEL => {
                q.field = None;
                q.generation += 1;
            }
            ask::TRY_AGAIN => {
                let words = q.asked.clone();
                return self.ask_submit(words);
            }
            ask::ASK => {
                let words = q.field.as_ref().unwrap().text().to_string();
                return self.ask_submit(words);
            }
            ask::SET_UP => {
                let mut out = self.dismiss_ask(replica);
                out.extend(self.act_on(replica, file, Action::Ask(Ask::Integrations)));
                return out;
            }
            quick if wire::QUICK.iter().any(|(l, _)| *l == quick) => {
                return self.ask_submit(quick.into());
            }
            _ => {}
        }
        vec![]
    }

    pub(super) fn ask_paste(&mut self, text: &str) -> bool {
        let file = self.file();
        let Some(q) = self
            .ask
            .as_mut()
            .filter(|q| Some(q.file) == file && q.field.is_some())
        else {
            return false;
        };
        if !q.preview && q.pending.is_none() {
            q.field.as_mut().unwrap().insert(text)
        }
        true
    }

    pub(super) fn ask_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        let file = self.file();
        let q = self
            .ask
            .as_ref()
            .filter(|q| Some(q.file) == file && self.over().is_none())?;
        if let Input::Mouse {
            kind, x, y, steps, ..
        } = input
        {
            let (generation, card) = q.visible.as_ref()?;
            let surface = self.surface(Look {
                measure,
                theme: &self.theme,
            });
            if q.dragging && matches!(kind, MouseKind::Drag | MouseKind::Up) {
                let at = surface.field_place(card, (*x, *y), true);
                let q = self.ask.as_mut()?;
                q.dragging = *kind == MouseKind::Drag;
                if q.dragging
                    && q.pending.is_none()
                    && let (Some(field), Some(at)) = (&mut q.field, at)
                {
                    field.extend_to(at)
                }
                return Some(vec![]);
            }
            if !card.area.contains(*x as u16, *y as u16) {
                if *kind == MouseKind::Left && q.phase == Phase::Asking {
                    return Some(self.dismiss_ask(replica));
                }
                return None;
            }
            if *generation != q.generation {
                return Some(vec![]);
            }
            let hit = card.hit(&surface, (*x, *y), &q.answer);
            let q = self.ask.as_mut().unwrap();
            return Some(match kind {
                MouseKind::ScrollUp => {
                    q.top = q.top.saturating_sub(*steps as usize);
                    vec![]
                }
                MouseKind::ScrollDown => {
                    q.top = q.top.saturating_add(*steps as usize);
                    vec![]
                }
                MouseKind::Left => match hit {
                    Some(Hit::Choice) if q.pending.is_none() => {
                        if let Some(on) = &mut q.choice {
                            *on = !*on
                        }
                        vec![]
                    }
                    Some(Hit::Button(label)) => self.ask_button(replica, label),
                    Some(Hit::Field(at)) if q.pending.is_none() => {
                        q.dragging = true;
                        if let Some(f) = &mut q.field {
                            f.set_caret(at)
                        }
                        vec![]
                    }
                    Some(Hit::Link(address)) if q.phase == Phase::Answered => {
                        let file = q.file;
                        let turn = q.turn?;
                        self.act_on(replica, file, Action::Ask(Ask::Open { turn, address }))
                    }
                    _ => vec![],
                },
                _ => vec![],
            });
        }
        if q.preview {
            let q = self.ask.as_mut()?;
            if let Input::Key { key, .. } = input {
                match key {
                    Key::Esc | Key::Enter => return Some(self.ask_button(replica, ask::BACK)),
                    Key::Up => q.top = q.top.saturating_sub(1),
                    Key::Down => q.top = q.top.saturating_add(1),
                    Key::PageUp => q.top = q.top.saturating_sub(ask::ANSWER_ROWS),
                    Key::PageDown => q.top = q.top.saturating_add(ask::ANSWER_ROWS),
                    _ => {}
                }
            }
            return Some(vec![]);
        }
        if matches!(input, Input::Key { key: Key::Esc, .. }) {
            if q.field.is_some() && q.phase == Phase::Answered {
                return Some(self.ask_button(replica, ask::CANCEL));
            }
            return Some(self.dismiss_ask(replica));
        }
        q.field.as_ref()?;
        if q.pending.is_some() {
            return Some(vec![]);
        }
        match input {
            Input::Text(text) => {
                self.ask_paste(text);
            }
            Input::Key {
                key: Key::Enter,
                repeat: false,
                ..
            } => return Some(self.ask_button(replica, ask::ASK)),
            Input::Key { key, mods, .. } => {
                let event = cellix_wire::key_event(*key, *mods);
                let command = self.bindings.command(event);
                let f = self.ask.as_mut()?.field.as_mut()?;
                if let Some(cmd @ (Command::Copy | Command::Cut)) = command {
                    let words = f.selected().map(str::to_string);
                    if cmd == Command::Cut {
                        f.delete_selection();
                    }
                    return Some(words.into_iter().map(Out::Clipboard).collect());
                }
                f.key_as(event, command);
            }
            _ => {}
        }
        Some(vec![])
    }
}
