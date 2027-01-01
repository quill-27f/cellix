//! A page's menu belongs to the pane, text and selection that opened it.
//! Its table conversion and project picker can stay up through another edit.
use std::rc::Rc;

use cellix_core::cells::CellForm;
use cellix_input::Command;
use cellix_render::{Measure, Rect};
use cellix_wire::state::{Action, Button, ObjectId, Question};

use super::super::link_menu::LinkPick;
use super::{Out, Replica, Window, places};
use crate::document::Insert;
use crate::menu::Menu;
use crate::page_menu::{self, Pick};

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pane: usize,
    id: ObjectId,
    revision: u64,
    text: Rc<str>,
    selection: (super::Place, super::Place),
    pick: Chosen,
}

/// A row of the menu, or what the spell check put over them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chosen {
    Page(Pick),
    /// What could be there instead, by its place among those.
    Fix(usize),
    /// Adds the word there to the dictionary.
    Learn,
}

impl Target {
    pub fn keys(&self) -> Option<&'static str> {
        match self.pick {
            Chosen::Page(Pick::Run(command)) => crate::commands::keys_of(command),
            _ => None,
        }
    }
}

/// A press identifies a source byte. Neither the file name nor the
/// browser address comes from the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    pane: usize,
    id: ObjectId,
    revision: u64,
    at: u64,
    kind: crate::links::Kind,
    predicted: bool,
}

impl Window {
    pub(in crate::state::window) fn link_at_page(&self, x: f32, y: u16) -> Option<Follow> {
        if self.over().is_some() {
            return None;
        }
        let pane = self
            .layout()
            .panes
            .iter()
            .position(|a| a.contains(x as u16, y))?;
        let id = self.panes[pane].doc?;
        let open = self.page.open.get(&(pane, id))?;
        let at = open.page.place_at(open.area, (x, y));
        let kind = open.page.link_kind(at)?;
        Some(Follow {
            pane,
            id,
            revision: open.doc.head.revision,
            at,
            kind,
            predicted: self.pending() != 0,
        })
    }

    pub(in crate::state::window) fn follow_page_link(
        &mut self,
        replica: &Replica,
        link: Follow,
        copy: bool,
    ) -> Vec<Out> {
        let Follow {
            pane,
            id,
            revision,
            at,
            ..
        } = link;
        if replica.minor < cellix_wire::state::WRAP_SINCE {
            self.said = Some("Update Cellix to follow links from this page".into());
            return Vec::new();
        }
        if link.predicted
            || self.pending() != 0
            || !self.page_presented(pane, id)
            || !self.as_page(replica, id)
            || self.panes.get(pane).and_then(|p| p.doc) != Some(id)
            || replica.doc(id).is_none_or(|d| d.head.revision != revision)
        {
            self.said = Some("The page changed. Press the link again".into());
            return Vec::new();
        }
        self.focus = pane;
        self.side.focused = false;
        self.act_on(replica, id, Action::PageLink { at, copy })
    }

    pub(in crate::state::window) fn page_presented(&self, pane: usize, id: ObjectId) -> bool {
        self.page
            .painting
            .iter()
            .any(|p| p.pane == pane && p.id == id && self.page.visible.contains(p))
    }

    pub(in crate::state::window) fn page_menu(
        &mut self,
        replica: &Replica,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> bool {
        let at = (x.max(0.) as u16, y.max(0.) as u16);
        let Some(pane) = self
            .layout()
            .panes
            .iter()
            .position(|area| area.contains(at.0, at.1))
        else {
            return false;
        };
        if self.over().is_some() || !self.on_page(pane) {
            return false;
        }
        let Some(id) = self.panes[pane].doc else {
            return false;
        };
        let open = &self.page.open[&(pane, id)];
        let Some(doc) = self.shown(replica, id) else {
            return true;
        };
        let Some(text) = doc.text(0, doc.head.bytes) else {
            return true;
        };
        if !self.page_presented(pane, id)
            || doc.head.revision != open.doc.head.revision
            || open.doc.text(0, open.doc.head.bytes).as_deref() != Some(&text)
        {
            self.said = Some("The page changed. Open the menu again".into());
            return true;
        }
        let link = self.link_at_page(x, at.1);
        let byte = open.page.place_at(open.area, (x, at.1));
        if !open.page.holds(byte)
            && let Some(place) = doc.position_of(byte)
        {
            self.panes[pane].place(place, false);
        }
        self.focus = pane;
        self.side.focused = false;
        self.clear_carets();
        if !self.lay_page(replica, pane, id, &doc) {
            return true;
        }
        let open = &self.page.open[&(pane, id)];
        let text: Rc<str> = text.into();
        let choice = |pick| {
            LinkPick::Page(Target {
                pane,
                id,
                revision: doc.head.revision,
                text: text.clone(),
                selection: open.at,
                pick,
            })
        };
        let docked = self.size.0 < page_menu::DOCK_WIDTH;
        let mut items = match open.page.flagged() {
            Some(found) => {
                page_menu::spelling(&found, |i| choice(Chosen::Fix(i)), choice(Chosen::Learn))
            }
            None => Vec::new(),
        };
        items.extend(page_menu::items(open.page.menu_about(), docked, |pick| {
            choice(Chosen::Page(pick))
        }));
        let (items, at) = if let Some(link) = link {
            let leading = page_menu::link(
                link.kind,
                LinkPick::PageLink(link, false),
                LinkPick::PageLink(link, true),
            );
            (
                page_menu::before(leading, items),
                (at.0, at.1.saturating_add(1)),
            )
        } else {
            (items, at)
        };
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new(at, items, measure, screen);
        if menu.top() == 1 {
            menu.hang(measure, screen);
        }
        self.page.menu_seen = false;
        self.menu = Some(menu);
        true
    }

    pub(in crate::state::window) fn check_page(
        &mut self,
        replica: &Replica,
        target: &Target,
    ) -> bool {
        if self.focus == target.pane
            && self.page_in_use(replica) == Some(target.id)
            && places(&self.panes[self.focus].view()) == target.selection
            && let Some(doc) = self.shown(replica, target.id)
            && doc.head.revision == target.revision
            && doc.text(0, doc.head.bytes).as_deref() == Some(&*target.text)
        {
            return true;
        }
        let why = if target.pick == Chosen::Page(Pick::Run(Command::AddComment)) {
            "The selection changed. Open the menu again"
        } else {
            "The page changed. Open the menu again"
        };
        self.said = Some(why.into());
        false
    }

    pub(in crate::state::window) fn pick_page(
        &mut self,
        replica: &Replica,
        target: Target,
        measure: &dyn Measure,
        confirmed: bool,
    ) -> Vec<Out> {
        if !self.check_page(replica, &target) {
            return Vec::new();
        }
        let pick = match target.pick {
            Chosen::Page(pick) => pick,
            Chosen::Fix(index) => return self.page_insert(replica, Insert::Fix(index)),
            Chosen::Learn => {
                let Some(found) = self.page_shown().and_then(|p| p.flagged()) else {
                    return Vec::new();
                };
                return self.act_on(replica, target.id, Action::Learn(found.word));
            }
        };
        let insert = match pick {
            Pick::Run(Command::Cut | Command::Copy) => {
                let Some(copy) = self.copy(replica) else {
                    return Vec::new();
                };
                let mut out = vec![copy];
                if pick == Pick::Run(Command::Cut) {
                    out.extend(self.type_text(replica, "", false));
                }
                return out;
            }
            Pick::Run(Command::Paste) => {
                return self.paste_held(replica);
            }
            Pick::Run(Command::MentionSelection) => {
                return self.mention_selection(replica, target.id);
            }
            Pick::Run(Command::AddComment) => return self.add_comment(replica),
            Pick::Run(Command::Format(format)) => {
                return self.page_format(replica, format).unwrap_or_default();
            }
            Pick::Run(command) => {
                if let Some(out) = self.notebook_command(replica, command, false) {
                    return out;
                }
                return crate::commands::id_of(command)
                    .map(|name| self.act(replica, Action::Command(name.into())))
                    .unwrap_or_default();
            }
            Pick::Tool(tool) => {
                return self.page_tool(replica, tool, self.pointer.0 as u16, measure);
            }
            Pick::Table(edit) => Insert::TableEdit(edit),
            Pick::Cells(edit) => {
                if !confirmed
                    && self
                        .page_shown()
                        .and_then(|p| p.menu_about().block)
                        .is_some_and(|b| b.form == CellForm::Markdown)
                {
                    let buttons = [page_menu::HTML_YES, "Cancel"].map(|label| Button {
                        label: label.into(),
                        destructive: false,
                        waits: false,
                    });
                    self.asking = Default::default();
                    self.page.confirm = Some((
                        Question {
                            id: 0,
                            title: page_menu::HTML_TITLE.into(),
                            detail: page_menu::HTML_DETAIL.into(),
                            buttons: buttons.into(),
                            default: Some(0),
                            cancel: Some(1),
                        },
                        target,
                    ));
                    return Vec::new();
                }
                Insert::Cells(edit)
            }
            Pick::AddCodeCell => Insert::Cell { code: true },
            Pick::ImageWidth(width) => Insert::ImageWidth(width),
            Pick::RemoveImage => Insert::RemoveImage,
            Pick::ReplaceImage => {
                let out = self.browse_project_pictures(0);
                self.picture_for = Some(target.id);
                self.page.replacing = Some(target);
                return out;
            }
        };
        self.page_insert(replica, insert)
    }
}
