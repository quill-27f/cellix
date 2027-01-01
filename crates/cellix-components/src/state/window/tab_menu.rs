//! The right-click menus of a file's tab and of a program's.

use cellix_input::Command;
use cellix_render::{Measure, Rect};
use cellix_wire::files::Open;
use cellix_wire::names::{Press, SINCE};
use cellix_wire::state::{Action, ObjectId, SHELL};

use super::agents::Hangs;
use super::go_to_line::Prompt;
use super::link_menu::LinkPick;
use super::{Hit, Out, Window};
use crate::field::TextBox;
use crate::menu::Item;
use crate::splits::{MOST, drop_label};
use crate::state::replica::Replica;

/// What a row of either menu does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    Close(ObjectId),
    Press(ObjectId, Press),
    Reveal(String),
    Rename(ObjectId),
    /// Its pane: the group it goes in, or the one cut, to its right or under it.
    Place(ObjectId, usize, Option<bool>),
}

impl Window {
    /// Opens the menu for a right click on a tab. A program's comes from the workspace, which
    /// knows what it can do; nothing is sent for a file's.
    pub(super) fn tab_menu(
        &mut self,
        replica: &Replica,
        (x, y): (f32, f32),
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if replica.minor < SINCE {
            return None;
        }
        let (x, y) = (x.max(0.0) as u16, y.max(0.0) as u16);
        let hangs = |at, tab| Hangs {
            at,
            lit: false,
            drop: false,
            tab,
            agent: None,
        };
        match self.hit(x, y)? {
            Hit::Program(id) | Hit::CloseProgram(id) => {
                let out = self.act_on(replica, id, Action::Name(Press::Menu));
                self.agents.asked = Some((self.serial, hangs((x, y + 2), Some(id))));
                Some(out)
            }
            // What's done with the review once it's written.
            Hit::Comments | Hit::CommentsClose => {
                let shown = replica.comments.as_ref();
                let any = shown.is_some_and(|shown| !shown.threads.is_empty());
                let row = |label, command| Item::new(label, LinkPick::Run(command)).when(any);
                let rows = vec![
                    row("Copy Review as Markdown", Command::CopyReview),
                    row("Save Review as Markdown…", Command::SaveReview),
                ];
                let tab = (self.hits.iter())
                    .find(|(at, hit)| *hit == Hit::Comments && at.y == y)
                    .map_or(x, |(at, _): &(Rect, Hit)| at.x);
                self.hang_menu(rows, hangs((tab, y + 1), None), measure);
                Some(Vec::new())
            }
            Hit::Tab(id) | Hit::Close(id) => {
                let rows = self.file_rows(replica, id)?;
                // Dropped from the tab's bottom edge, left-aligned to it.
                let tab = (self.hits.iter())
                    .find(|(at, hit)| *hit == Hit::Tab(id) && at.y == y)
                    .map_or(x, |(at, _): &(Rect, Hit)| at.x);
                self.hang_menu(rows, hangs((tab, y + 1), None), measure);
                Some(Vec::new())
            }
            _ => None,
        }
    }

    fn file_rows(&self, replica: &Replica, id: ObjectId) -> Option<Vec<Item<LinkPick>>> {
        let tabs = &replica.shell.tabs;
        let tab = tabs.iter().find(|tab| tab.id == id)?;
        let pick = LinkPick::Tab;
        let press = |press| pick(Pick::Press(id, press));
        let file = !tab.path.is_empty();
        let mut rows = vec![
            Item::new("Close", pick(Pick::Close(id))),
            Item::new("Close Others", press(Press::CloseOthers)).when(tabs.len() > 1),
            Item::new("Close All", press(Press::CloseAll)),
            Item::new("Copy Path", press(Press::Path { relative: false }))
                .after_rule()
                .when(file),
            Item::new("Copy Relative Path", press(Press::Path { relative: true })).when(file),
            Item::new("Document Notes", press(Press::Notes))
                .after_rule()
                .when(file),
            Item::new("Reveal in Sidebar", pick(Pick::Reveal(tab.path.clone()))).when(file),
        ];
        // What opens on the window's own computer is offered to a window that can.
        if replica.explorer.opens && file {
            let offer = |open| press(Press::Offer(open));
            rows.push(Item::new("Reveal in Finder", offer(Open::Reveal)).after_rule());
            rows.push(Item::new("Open with Default App", offer(Open::DefaultApp)));
            if super::tree_menu::is_page(&tab.path) {
                rows.push(Item::new("Open in Browser", offer(Open::Browser)));
            }
        }
        Some(rows)
    }

    /// The workspace's rows of a program's menu, with the window's own among them.
    pub(super) fn program_rows(
        &self,
        replica: &Replica,
        id: ObjectId,
        mut rows: Vec<Item<LinkPick>>,
    ) -> Vec<Item<LinkPick>> {
        let pick = LinkPick::Tab;
        // Its name comes after its transcript, which one on another machine has none of.
        let at = usize::from(
            rows.first()
                .is_some_and(|row| row.label == "Open Transcript"),
        );
        rows.insert(at, Item::new("Rename…", pick(Pick::Rename(id))));
        // Its panes' rows go above the group that moves it to another machine, or back.
        let machine = (rows.iter())
            .position(|row| {
                row.label == "Move to Machine"
                    || row.label == "Move to This Machine"
                    || row.label.starts_with("Review Changes from ")
            })
            .unwrap_or(rows.len());
        let machine = rows.split_off(machine);
        let splits = &self.side.splits;
        let (cuts, g) = (splits.cuts.len(), splits.group(&id.to_string()));
        for right in [true, false] {
            let place = pick(Pick::Place(id, g, Some(right)));
            rows.push(Item::new(drop_label(Some(right)), place).when(cuts < MOST));
        }
        if cuts > 0 {
            let others = (0..=cuts).filter(|n| *n != g);
            let split = |n| Item::new(format!("Split {}", n + 1), pick(Pick::Place(id, n, None)));
            rows.push(Item::submenu("Move to Split", others.map(split).collect()));
            rows.push(Item::new("Zoom Split", LinkPick::Run(Command::ZoomSplit)));
        }
        let closes = (replica.shell.programs.iter()).any(|program| program.id == id);
        let close = Item::new("Close Tab", pick(Pick::Close(id))).when(closes);
        let grouped = !machine.is_empty();
        rows.extend(machine);
        rows.push(if grouped { close.after_rule() } else { close });
        rows
    }

    pub(super) fn pick_tab(&mut self, replica: &mut Replica, pick: Pick) -> Vec<Out> {
        match pick {
            Pick::Close(id) => self.act_on(replica, id, Action::Close),
            Pick::Press(id, press) => {
                let to = if press == Press::CloseAll { SHELL } else { id };
                self.act_on(replica, to, Action::Name(press))
            }
            Pick::Reveal(path) => {
                self.show_files();
                self.lay_out();
                self.tree.reveal(path);
                self.watch(replica)
            }
            Pick::Rename(id) => {
                let program = (replica.shell.programs.iter()).find(|p| p.id == id);
                if let Some(program) = program {
                    self.prompt = Some((Prompt::Tab(id), TextBox::new(program.label.clone())));
                }
                Vec::new()
            }
            Pick::Place(id, g, side) => {
                self.place_program(replica, id, g, side);
                self.lay_out();
                self.watch(replica)
            }
        }
    }
}
