//! What a file's language server knows, for a state window (1.107): what the symbol under the
//! caret or the resting pointer is, where it's used, what fixes a problem there, and a new name
//! for it. The server asks; its answer comes back under the ask's serial, and counts while the
//! window still wants it.

use std::time::{Duration, Instant};

use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect, Style};
use cellix_wire::state::{Action, LanguageAnswer, LanguageAsk, ObjectId, Signature};
use cellix_wire::{Input, Key, MouseKind};

use super::link_menu::LinkPick;
use super::{Applied, Hit, Out, Place, Replica, Window};
use crate::menu::{Item, Menu};

/// How long the pointer rests on a word before its server is asked, as VS Code's hover.
const REST: Duration = Duration::from_millis(600);
/// The most columns and lines a hover takes.
const HOVER_WIDTH: usize = 72;
const HOVER_LINES: usize = 12;

type Cell = (u16, u16);

#[derive(Debug, Default)]
pub(super) struct Language {
    /// A command's ask, still out.
    asked: Option<Asked>,
    /// What a hover was asked about, where, and whether the person asked by command.
    about: Option<(Asked, Cell, bool)>,
    shown: Option<(String, Cell)>,
    /// The cell of code the pointer rests on, since when, and whether it has been asked about.
    rest: Option<(Cell, Instant, bool)>,
    /// The fixes that came, until they're drawn as a menu at the caret.
    offer: Option<(u64, ObjectId, Vec<String>)>,
    /// The call being typed: its file, the place its bracket was typed, the newest ask about
    /// it, and what the server says it is.
    call: Option<Call>,
    /// Show Context Menu was asked for, which the next draw opens at the caret.
    menu: bool,
}

#[derive(Debug)]
struct Call {
    id: ObjectId,
    from: Place,
    serial: u64,
    shown: Option<Signature>,
}

#[derive(Debug)]
struct Asked {
    serial: u64,
    id: ObjectId,
    revision: u64,
    from: Place,
}

/// Whether `command` is one of these.
pub(super) fn command(command: Command) -> bool {
    matches!(
        command,
        Command::GoToReferences
            | Command::QuickFix
            | Command::ShowHover
            | Command::RenameSymbol
            | Command::ShowContextMenu
    )
}

impl Language {
    /// When the pointer will have rested long enough.
    pub fn wake(&self) -> Option<Instant> {
        self.rest
            .filter(|(.., asked)| !asked)
            .map(|(_, since, _)| since + REST)
    }

    /// Whether the server refused an ask the person never made, which says nothing.
    pub fn refused(&mut self, serial: u64) -> bool {
        if self.asked.as_ref().is_some_and(|a| a.serial == serial) {
            self.asked = None;
        }
        let about = self.about.take_if(|(asked, ..)| asked.serial == serial);
        about.is_some_and(|(.., by_command)| !by_command)
    }
}

impl Window {
    pub(super) fn language_command(&mut self, replica: &Replica, command: Command) -> Vec<Out> {
        match command {
            Command::GoToReferences => self.ask_language(replica, LanguageAsk::References),
            Command::QuickFix => self.ask_language(replica, LanguageAsk::Fixes),
            Command::RenameSymbol => {
                if self.file().is_some() {
                    self.prompt = Some((super::go_to_line::Prompt::Symbol, Default::default()));
                }
                Vec::new()
            }
            Command::ShowContextMenu => {
                self.language.menu = true;
                Vec::new()
            }
            _ => {
                let Some(cell) = self.caret_at() else {
                    return Vec::new();
                };
                let from = self.panes[self.focus].view().caret;
                let Some((out, asked)) =
                    self.language_ask(replica, self.focus, from, LanguageAsk::Hover)
                else {
                    return self.wait_for_file();
                };
                self.language.about = Some((asked, cell, true));
                out
            }
        }
    }

    /// Asks about the caret of the pane in use.
    pub(super) fn ask_language(&mut self, replica: &Replica, ask: LanguageAsk) -> Vec<Out> {
        if self.file().is_none() {
            return Vec::new();
        }
        let from = self.panes[self.focus].view().caret;
        let Some((out, asked)) = self.language_ask(replica, self.focus, from, ask) else {
            return self.wait_for_file();
        };
        self.language.asked = Some(asked);
        out
    }

    fn wait_for_file(&mut self) -> Vec<Out> {
        self.said = Some("Waiting for the file. Try again in a moment".into());
        Vec::new()
    }

    /// None while the window's own edits are on their way, or the line isn't here yet.
    fn language_ask(
        &mut self,
        replica: &Replica,
        pane: usize,
        from: Place,
        ask: LanguageAsk,
    ) -> Option<(Vec<Out>, Asked)> {
        let id = self.panes[pane].doc?;
        let doc = replica.doc(id).filter(|d| d.known && self.pending() == 0)?;
        let (revision, at) = (doc.head.revision, doc.byte_at(from.0, from.1)?);
        let out = self.act_on(replica, id, Action::Language { at, ask });
        let serial = self.serial;
        let asked = Asked {
            serial,
            id,
            revision,
            from,
        };
        Some((out, asked))
    }

    /// Signature help follows typing, as on frames: `(` and `,` ask about the call, `)`, Esc and
    /// a press put it away, and anything else while it shows asks again, so the parameter being
    /// typed stays right and it goes once the caret leaves the call.
    pub(super) fn follow_call(&mut self, replica: &Replica, input: &Input) -> Vec<Out> {
        let typed = match input {
            Input::Text(text) => text.chars().last(),
            Input::Key { key, mods, .. } => match key {
                Key::Char(c) if !mods.ctrl && !mods.cmd && !mods.alt => Some(*c),
                Key::Esc => Some(')'),
                _ => None,
            },
            Input::Mouse { kind, .. } => match kind {
                MouseKind::Move | MouseKind::Up => return Vec::new(),
                _ => Some(')'),
            },
        };
        let served = self.file().filter(|id| {
            let tab = replica.shell.tabs.iter().find(|t| t.id == *id);
            replica.minor >= cellix_wire::state::LANGUAGE_SINCE
                && tab.and_then(|t| t.facts.as_ref()).is_some_and(|f| f.served)
        });
        let id = match typed {
            Some('(' | ',') => served,
            Some(')') => None,
            _ => served.filter(|id| self.language.call.as_ref().is_some_and(|c| c.id == *id)),
        };
        let caret = self.panes[self.focus].view().caret;
        let at = id.and_then(|id| self.shown(replica, id)?.byte_at(caret.0, caret.1));
        let (Some(id), Some(at)) = (id, at) else {
            self.language.call = None;
            return Vec::new();
        };
        let ask = LanguageAsk::Signature;
        let out = self.act_on(replica, id, Action::Language { at, ask });
        let serial = self.serial;
        match self.language.call.as_mut().filter(|c| c.id == id) {
            Some(call) => call.serial = serial,
            None => {
                self.language.call = Some(Call {
                    id,
                    from: caret,
                    serial,
                    shown: None,
                });
            }
        }
        out
    }

    /// The call being typed, over its line.
    pub(super) fn draw_call(&self, grid: &mut Grid, measure: &dyn Measure) {
        let Some(call) = self.language.call.as_ref() else {
            return;
        };
        let Some(signature) = (call.shown.as_ref()).filter(|_| self.file() == Some(call.id)) else {
            return;
        };
        let pane = &self.panes[self.focus];
        let (Some((_, y)), Some((x, _))) = (pane.caret_cell(), pane.cell_of(call.from)) else {
            return;
        };
        let look = (measure, &self.theme);
        crate::signature::draw(grid, signature, (f32::from(x), y), self.size, look);
    }

    /// Where the caret is drawn, on a page or in its source.
    fn caret_at(&self) -> Option<Cell> {
        self.file()?;
        if self.on_page(self.focus) {
            self.page_caret()
        } else {
            self.panes[self.focus].caret_cell()
        }
    }

    /// Any key or press puts what a hover said away, and so does the pointer leaving its cell,
    /// which begins another rest where it's on code a language server runs for.
    pub(super) fn follow_rest(&mut self, replica: &Replica, input: &Input, now: Instant) {
        let Input::Mouse {
            kind: MouseKind::Move,
            x,
            y,
            ..
        } = input
        else {
            if !matches!(
                input,
                Input::Mouse {
                    kind: MouseKind::Up,
                    ..
                }
            ) {
                self.language.shown = None;
                self.language.about = None;
                self.language.rest = None;
                self.language.offer = None;
            }
            return;
        };
        let cell = (x.max(0.0) as u16, y.max(0.0) as u16);
        if self.language.rest.is_some_and(|(at, ..)| at == cell) {
            return;
        }
        self.language.shown.take_if(|(_, at)| *at != cell);
        self.language.about.take_if(|(_, at, _)| *at != cell);
        self.language.rest = (self.code_under(replica, cell)).map(|_| (cell, now, false));
    }

    /// The pane and place of the letter of code at a cell, where a language server runs for it
    /// and nothing stands over it.
    fn code_under(&self, replica: &Replica, (x, y): Cell) -> Option<(usize, Place)> {
        if replica.minor < cellix_wire::state::LANGUAGE_SINCE
            || self.over().is_some()
            || self.menu.is_some()
            || self.prompt.is_some()
            || self.palette.is_open()
        {
            return None;
        }
        let (_, hit) = self.hits.iter().find(|(r, _)| r.contains(x, y))?;
        let Hit::Text { pane, .. } = *hit else {
            return None;
        };
        if self.on_page(pane) {
            return None;
        }
        let id = self.panes[pane].doc?;
        let tab = replica.shell.tabs.iter().find(|t| t.id == id)?;
        if !tab.facts.as_ref().is_some_and(|f| f.served) {
            return None;
        }
        let place = self.panes[pane].place_near(f32::from(x), y)?;
        let letter = replica.doc(id)?.line(place.0)?.chars().nth(place.1)?;
        (!letter.is_whitespace()).then_some((pane, place))
    }

    /// Asks what the code under the pointer is, once it has rested there.
    pub fn rested(&mut self, replica: &Replica, now: Instant) -> Vec<Out> {
        if self.language.wake().is_none_or(|at| now < at) {
            return Vec::new();
        }
        let Some((cell, _, asked)) = &mut self.language.rest else {
            return Vec::new();
        };
        *asked = true;
        let cell = *cell;
        let Some((pane, place)) = self.code_under(replica, cell) else {
            return Vec::new();
        };
        let Some((out, asked)) = self.language_ask(replica, pane, place, LanguageAsk::Hover) else {
            return Vec::new();
        };
        self.language.about = Some((asked, cell, false));
        out
    }

    pub(super) fn take_language(&mut self, replica: &Replica, applied: &Applied) {
        if applied.snapshot {
            self.language = Language::default();
            return;
        }
        for (serial, result) in &applied.language {
            if let Some((asked, cell, by_command)) =
                (self.language.about).take_if(|(asked, ..)| asked.serial == *serial)
            {
                match result {
                    Ok(LanguageAnswer::Hover(text))
                        if !text.is_empty() && still(replica, &asked) =>
                    {
                        self.language.shown = Some((text.clone(), cell));
                    }
                    Err(why) if by_command => self.said = Some(why.clone()),
                    _ => {}
                }
                continue;
            }
            if let Ok(LanguageAnswer::Signature(found)) = result {
                // An older ask's answer is of the call as it was, and keeps what shows.
                if let Some(call) = self.language.call.take_if(|c| c.serial == *serial)
                    && found.is_some()
                {
                    self.language.call = Some(Call {
                        shown: found.clone(),
                        ..call
                    });
                }
                continue;
            }
            let Some(asked) = self.language.asked.take_if(|a| a.serial == *serial) else {
                continue;
            };
            match result {
                Err(why) => self.said = Some(why.clone()),
                Ok(LanguageAnswer::Renamed(words)) => self.said = Some(words.clone()),
                Ok(LanguageAnswer::References { hits, .. }) if hits.is_empty() => {
                    self.said = Some("No references found".into());
                }
                Ok(LanguageAnswer::References {
                    word,
                    hits,
                    limited,
                }) => {
                    if self.over().is_none() {
                        self.show_references(word.clone(), hits, *limited);
                    }
                }
                Ok(LanguageAnswer::Fixes(titles)) if titles.is_empty() => {
                    self.said = Some("No quick fixes here".into());
                }
                Ok(LanguageAnswer::Fixes(titles)) => {
                    // They come late, and by now the caret may be elsewhere, where Enter would
                    // take the first unseen.
                    if self.file() == Some(asked.id)
                        && self.panes[self.focus].view().caret == asked.from
                        && still(replica, &asked)
                    {
                        self.language.offer = Some((*serial, asked.id, titles.clone()));
                    }
                }
                Ok(_) => {}
            }
        }
    }

    /// The fixes that came, as a menu at the caret with the first ready for Enter.
    pub(super) fn fixes_menu(&mut self, measure: &dyn Measure, clear: bool) {
        let Some((serial, id, titles)) = self.language.offer.take() else {
            return;
        };
        if !clear || self.menu.is_some() || self.palette.is_open() || self.over().is_some() {
            return;
        }
        let Some((x, y)) = self.caret_at() else {
            return;
        };
        let items = (0..)
            .zip(titles)
            .map(|(index, title)| Item::new(title, LinkPick::Fix { id, serial, index }))
            .collect();
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new((x, y + 1), items, measure, screen);
        menu.selected = Some(0);
        self.menu = Some(menu);
    }

    /// Show Context Menu: what a right click at the caret opens.
    pub(super) fn caret_menu(&mut self, replica: &Replica, measure: &dyn Measure, clear: bool) {
        if !std::mem::take(&mut self.language.menu)
            || !clear
            || self.menu.is_some()
            || self.palette.is_open()
        {
            return;
        }
        let Some((x, y)) = self.caret_at() else {
            return;
        };
        let at = (f32::from(x), f32::from(y));
        if !self.page_menu(replica, at, measure) {
            self.code_menu(replica, at, measure);
        }
    }

    /// What the server said, on a panel beside the place it's about, as the frame route's.
    pub(super) fn draw_hover(&self, grid: &mut Grid) {
        let Some((text, at)) = self.language.shown.as_ref().filter(|_| self.menu.is_none()) else {
            return;
        };
        let theme = &self.theme;
        let lines = hover_lines(text);
        let area = hover_area(&lines, *at, self.size);
        crate::palette::raised(grid, area, theme);
        for (n, line) in lines.iter().enumerate() {
            let style = Style {
                fg: if n == 0 {
                    theme.text.fg
                } else {
                    theme.popup_dim
                },
                bg: theme.popup,
                ..theme.bar
            };
            grid.label(area.x + 1, area.y + n as u16, line, style, area.right());
        }
    }
}

/// Whether the document is as it was when this was asked.
fn still(replica: &Replica, asked: &Asked) -> bool {
    replica
        .doc(asked.id)
        .is_some_and(|d| d.head.revision == asked.revision)
}

fn hover_lines(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in text.lines() {
        let chars: Vec<char> = line.chars().collect();
        if chars.is_empty() {
            lines.push(String::new());
        }
        lines.extend(chars.chunks(HOVER_WIDTH).map(|c| c.iter().collect()));
    }
    lines.truncate(HOVER_LINES);
    lines
}

/// Under the line it's about, or over it when that runs off the bottom.
fn hover_area(lines: &[String], (x, y): Cell, (width, height): (u16, u16)) -> Rect {
    let wide = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16 + 2;
    let high = lines.len() as u16;
    let left = x.min(width.saturating_sub(wide + 1));
    let top = if y + 2 + high < height {
        y + 2
    } else {
        y.saturating_sub(high + 1)
    };
    Rect::new(left, top, wide, high)
}
