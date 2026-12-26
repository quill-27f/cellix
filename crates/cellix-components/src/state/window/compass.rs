//! Compass in a state window (#115 step 5): a button at the status row's right end, the page
//! as this window's own tab over the panes, drawn from what the server sent (`Replica`'s
//! Compass) by the views the frame route draws it with. What a press changes of the page is
//! the window's; what it asks of the workspace goes to the server as `Act`s on `COMPASS`
//! (`compass::press`). Whether the page is open is said to the server too, as Desktop's Show
//! Compass says it, so Desktop's menu and the server's view stay in step with the window.

use std::path::PathBuf;

use cellix_input::{Key as InputKey, KeyEvent};
use cellix_render::{Bounds, Grid, Icon, Measure, Rect};
use cellix_wire::compass::{Press, Since};
use cellix_wire::state::{Action, COMPASS, REVIEW_SINCE};
use cellix_wire::{ClientMsg, Input, MouseKind, WireCommand};

use super::super::replica::Replica;
use super::{Hit, Layout, Out, Window};
use crate::compass::view::{self, Around, Hit as Pressed, Page, Side, View};
use crate::compass::{Source, press};
use crate::look::Look;
use crate::tabs;

/// Rows the wheel moves the page a step.
const WHEEL_ROWS: u16 = 3;

/// The window's Compass: the page while it's open and what it keeps of its own.
#[derive(Debug, Default)]
pub struct CompassPart {
    /// The page while it's open, over the panes: its project None for All projects.
    pub page: Option<Page>,
    /// What the frame route's sidebar keeps: whether Track tracks as research.
    pub side: Side,
    /// Where the page's controls were, as it was last drawn.
    hits: Vec<(Rect, Pressed)>,
    /// The page's area and how many rows it had, as it was last drawn.
    area: Rect,
    rows: u16,
    /// The plan compared from a moment that was asked for, so it's asked once.
    drift: Option<(PathBuf, Since)>,
    /// The projects whose figures were asked for (1.43), so each is asked once.
    pictured: Vec<PathBuf>,
    /// Whether the server's view has the page open, as this window last said it or was told:
    /// told before Compass came, the page opens when it does.
    shown: bool,
}

impl CompassPart {
    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// Whether the page is to be open, as this window last said it or was told.
    pub fn is_shown(&self) -> bool {
        self.shown
    }
}

/// The workspace's folder, as the server sent it with Compass.
fn here(compass: &crate::compass::Replica) -> PathBuf {
    (compass.shown.folders.first()).map_or_else(PathBuf::new, |(folder, _)| folder.clone())
}

/// When each tracked project was last looked at, as a page opened now counts from.
fn seen(compass: &dyn Source) -> std::collections::HashMap<PathBuf, Option<u64>> {
    (compass.tracked_folders().iter())
        .map(|t| (t.folder.clone(), compass.seen(&t.folder)))
        .collect()
}

/// The part of `rect` within `area`, if any.
fn within(rect: Rect, area: Rect) -> Option<Rect> {
    let (x, y) = (rect.x.max(area.x), rect.y.max(area.y));
    let (right, bottom) = (
        rect.right().min(area.right()),
        rect.bottom().min(area.bottom()),
    );
    (x < right && y < bottom).then(|| Rect::new(x, y, right - x, bottom - y))
}

/// A press's message for the server's Compass.
pub(super) fn act(window: &mut Window, press: Press) -> Out {
    window.serial += 1;
    window.send(COMPASS, 0, Action::Compass(press))
}

impl Window {
    /// Opens or closes the page as the server's view says it is, as Desktop's Show Compass
    /// leaves it: the client calls this when the summary it's sent changes. Nothing is sent.
    pub fn show_compass(&mut self, replica: &Replica, open: bool) {
        self.compass.shown = open;
        match (open, replica.compass.as_ref()) {
            (true, Some(compass)) if self.compass.page.is_none() => {
                self.compass.page = Some(Page::all(seen(compass)));
            }
            (false, _) => self.compass.page = None,
            _ => {}
        }
    }

    /// Keeps a picture, a path or a drop, which the server would put in the file, from behind
    /// a page of this window's, and says so. Says whether it did.
    pub fn keeps_paste(&mut self) -> bool {
        let kept = self.over().is_some();
        if kept {
            self.said = Some("The file is behind a page, so nothing was pasted".into());
        }
        kept
    }

    /// The status row's button: opens All projects, or closes the page, and says so to the
    /// server's view.
    pub(super) fn press_compass_button(&mut self, replica: &Replica) -> Vec<Out> {
        if self.compass.is_open() {
            return self.close_compass(replica);
        }
        if replica.compass.is_none() {
            return Vec::new();
        }
        self.show_compass(replica, true);
        vec![Out::Send(ClientMsg::Command(WireCommand::ShowCompass(
            true,
        )))]
    }

    /// Closes the page, as its tab's × does, and says so to the server's view.
    ///
    /// Desktop's Show Compass sends the same command from outside the window, which goes on
    /// showing the page till it's told: only this says that the page has gone here (1.49).
    pub(super) fn close_compass(&mut self, replica: &Replica) -> Vec<Out> {
        self.compass.shown = false;
        if self.compass.page.take().is_none() {
            return Vec::new();
        }
        let hidden = ClientMsg::Command(WireCommand::ShowCompass(false));
        let mut out = vec![Out::Send(hidden)];
        if replica.minor >= REVIEW_SINCE {
            out.extend(self.act_on(replica, COMPASS, Action::Close));
        }
        out
    }

    /// The page's area: where the panes are, side by side.
    pub fn compass_area(layout: &Layout) -> Option<Rect> {
        let first = layout.panes.first()?;
        let last = layout.panes.last()?;
        Some(Rect::new(
            first.x,
            first.y,
            last.right().saturating_sub(first.x),
            first.h,
        ))
    }

    /// Draws the page's tab on the tab row and the page over the panes, while it's open.
    /// False when it isn't, for the panes to draw.
    pub(super) fn draw_compass(
        &mut self,
        look: Look,
        replica: &Replica,
        layout: &Layout,
        grid: &mut Grid,
    ) -> bool {
        // Give's words and mark, as the server's own window says them (1.40): "Give to…"
        // before, where its ▾ was all there was.
        if let (Some(page), Some(compass)) = (&mut self.compass.page, replica.compass.as_ref()) {
            let default = (compass.shown.give.as_ref()).and_then(|g| g.default.as_ref());
            page.brief.give = default.map(|giver| {
                let icon = giver
                    .icon
                    .map(|icon| (icon, crate::icons::icon_colour(icon, look.theme)));
                (giver.label.clone(), icon)
            });
        }
        let (Some(page), Some(compass)) = (&self.compass.page, replica.compass.as_ref()) else {
            return false;
        };
        let Some(area) = Self::compass_area(layout) else {
            return false;
        };
        // Its tab, alone on the row, as the frame route shows its page's.
        let row = layout.tabs;
        grid.fill(row, look.theme.tab);
        grid.hairline(
            Bounds::cells(
                f32::from(row.x),
                f32::from(row.y) + 1.0,
                f32::from(row.w),
                0.0,
            ),
            look.theme.border,
        );
        let title = page.title();
        let tab = tabs::Tab {
            name: &title,
            mark: tabs::Mark::Program(Icon::Compass),
            dirty: false,
            front: true,
            key: tabs::key(0, "Compass"),
        };
        let widths = [tabs::width(look.measure, &tab)];
        let strip = tabs::strip(look.measure, row, &widths, 0, None);
        tabs::draw(grid, look, row, &[tab], &strip, self.hover);
        for &(_, x, w) in &strip.tabs {
            let close = (x + w).saturating_sub(3).max(x);
            (self.hits).push((Rect::new(close, row.y, x + w - close, 1), Hit::CompassClose));
            (self.hits).push((Rect::new(x, row.y, w, 1), Hit::CompassTab));
        }
        let (spots, rows) = Self::lay_compass(Some(grid), area, compass, page, look, self.hover);
        self.compass.area = area;
        self.compass.rows = rows;
        self.compass.hits = spots;
        for (i, (rect, _)) in self.compass.hits.iter().enumerate() {
            // Within the page, whose rows scrolled out of it aren't pressed.
            if let Some(rect) = within(*rect, area) {
                self.hits.push((rect, Hit::Compass(i)));
            }
        }
        true
    }

    /// Lays the page out in `area`, drawing it where there's a grid: All projects, or a
    /// project's page.
    fn lay_compass(
        grid: Option<&mut Grid>,
        area: Rect,
        compass: &crate::compass::Replica,
        page: &Page,
        look: Look,
        hover: Option<(u16, u16)>,
    ) -> (Vec<(Rect, Pressed)>, u16) {
        let here = here(compass);
        let theme = look.theme;
        if page.project.is_some() {
            let state = (compass as &dyn Source, page, here.as_path(), false);
            return view::page(grid, area, state, (hover, theme, look.measure));
        }
        let mut grid = grid;
        if let Some(grid) = grid.as_deref_mut() {
            grid.fill(area, theme.text);
        }
        // A row of air over the title, as a project's page has.
        let (x, right) = view::column(area);
        let column = Rect::new(x, area.y + 1, right - x, area.h.saturating_sub(1));
        let around = Around {
            here: &here,
            known: 0,
            untracked: &[],
        };
        view::all(
            grid,
            column,
            (compass, page, &around),
            (hover, theme, look.measure),
        )
    }

    /// A press on the page's control `i`, as it was last drawn: what changes the page is done
    /// here, what asks the workspace is sent, and what this route doesn't do yet is said.
    pub(super) fn press_compass(
        &mut self,
        replica: &Replica,
        i: usize,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(compass) = replica.compass.as_ref() else {
            return Vec::new();
        };
        let Some((_, hit)) = self.compass.hits.get(i).cloned() else {
            return Vec::new();
        };
        let here = here(compass);
        let then = press::take(
            hit,
            (&here, compass),
            &mut self.compass.page,
            &mut self.compass.side,
        );
        if then.say.is_some() {
            self.said = then.say;
        }
        if then.reveal {
            self.reveal_compass(compass, measure);
        }
        if let Some((root, preview, id)) = then.give_menu {
            self.open_give_menu(replica, (root, preview, id), measure);
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut opens = false;
        for press in then.send {
            if matches!(press, Press::Open { .. }) {
                // A server before 1.38 can't open it here, or say which document it is.
                if replica.minor < cellix_wire::compass::OPEN_SINCE {
                    self.said = Some(
                        "Opening a project's file isn't in this window with this server yet: \
                         open it in Cellix on the server's machine"
                            .into(),
                    );
                    continue;
                }
                opens = true;
            }
            out.push(act(self, press));
        }
        // The file comes to the front where the page stood, as the tree's file does.
        if opens {
            out.extend(self.close_compass(replica));
            return out;
        }
        out.extend(self.compass_wants(replica));
        out
    }

    /// Give's ▾ in the page: the menu of everyone else under the pointer (1.40), as the
    /// server's own window offers them, each with their mark and whether their tab is free.
    /// A server before 1.40 doesn't say who, and the window says so.
    fn open_give_menu(
        &mut self,
        replica: &Replica,
        (root, preview, id): (PathBuf, bool, String),
        measure: &dyn Measure,
    ) {
        let givers = (replica.compass.as_ref())
            .and_then(|c| c.shown.give.as_ref())
            .filter(|_| replica.minor >= cellix_wire::compass::GIVE_SINCE);
        let Some(givers) = givers else {
            self.said = Some(
                "Giving to someone else isn't in this window with this server yet: open \
                 Compass in Cellix on the server's machine"
                    .into(),
            );
            return;
        };
        let mut items = Vec::new();
        for (heading, rows) in &givers.groups {
            items.push(crate::menu::Item::heading(crate::give::heading(heading)));
            for giver in rows {
                let pick = super::LinkPick::Give {
                    root: root.clone(),
                    preview,
                    id: id.clone(),
                    to: giver.to.clone(),
                };
                let mut item = crate::menu::Item::new(giver.label.clone(), pick);
                if let Some(icon) = giver.icon {
                    item = item.icon(icon, crate::icons::icon_colour(icon, &self.theme));
                }
                if let Some(note) = giver.note.as_deref().and_then(crate::give::note) {
                    item = item.note(note);
                }
                items.push(item);
            }
        }
        if items.is_empty() {
            self.said = Some("No agent is set up on the server's machine to give it to".into());
            return;
        }
        let (x, y) = self.pointer;
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let at = (x.max(0.0) as u16, y.max(0.0) as u16 + 1);
        self.menu = Some(crate::menu::Menu::new(at, items, measure, screen));
    }

    /// Scrolls the page so what it opened is in view, as the frame route reveals it.
    fn reveal_compass(&mut self, compass: &crate::compass::Replica, measure: &dyn Measure) {
        let area = self.compass.area;
        let Some(page) = &mut self.compass.page else {
            return;
        };
        let here = here(compass);
        let state = (compass as &dyn Source, &*page, here.as_path(), false);
        if let Some(rows) = view::opened(area, state, (&self.theme, measure)) {
            page.top = view::reveal(page.top, area.h, rows);
        }
    }

    /// What the page wants of the server that it hasn't asked: the plan compared from the
    /// moment it shows, as the frame route asks when its Plan view shows; and a research
    /// paper's figures, once, as its Research view shows them (1.43).
    pub(super) fn compass_wants(&mut self, replica: &Replica) -> Vec<Out> {
        if self.compass.shown && self.compass.page.is_none() {
            self.show_compass(replica, true);
        }
        if replica.compass.is_none() {
            // A server that comes back with Compass is asked again.
            self.compass.pictured.clear();
        }
        let (Some(page), Some(compass)) = (&self.compass.page, replica.compass.as_ref()) else {
            return Vec::new();
        };
        if let Some(root) = page.project.clone().filter(|_| page.view == View::Research) {
            let figures = (compass.project(&root))
                .and_then(|p| p.research.as_ref())
                .is_some_and(|r| r.figures.iter().any(|f| f.path.is_some()));
            if !figures
                || replica.minor < cellix_wire::compass::PICTURES_SINCE
                || self.compass.pictured.contains(&root)
            {
                return Vec::new();
            }
            self.compass.pictured.push(root.clone());
            return vec![act(self, Press::Pictures(root))];
        }
        let Some(root) = page.project.clone().filter(|_| page.view == View::Plan) else {
            return Vec::new();
        };
        let since = page.since;
        let asked = Some((root.clone(), since));
        if compass.drift(&root, since).is_some() || self.compass.drift == asked {
            return Vec::new();
        }
        self.compass.drift = asked;
        vec![act(self, Press::Drift(root, since))]
    }

    /// The wheel over the page, a step of rows, kept within it.
    pub(super) fn scroll_compass(&mut self, down: bool, steps: u8) {
        let most = self.compass.rows.saturating_sub(self.compass.area.h);
        let Some(page) = &mut self.compass.page else {
            return;
        };
        let by = WHEEL_ROWS * u16::from(steps.max(1));
        page.top = if down {
            (page.top + by).min(most)
        } else {
            page.top.saturating_sub(by)
        };
    }

    /// Compass's input: a press on its button, its tab or its page; and while the page is
    /// open, keys, as the frame route's page has them, which never edit the file under it
    /// (one with Ctrl or Cmd goes on to the window), and the wheel over the page, which
    /// scrolls it. Says what it took, or None for the window.
    pub(super) fn compass_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        {
            match self.hit(x.max(0.0) as u16, y.max(0.0) as u16) {
                Some(Hit::CompassButton) => return Some(self.press_compass_button(replica)),
                Some(Hit::CompassClose) => return Some(self.close_compass(replica)),
                Some(Hit::CompassTab) => return Some(Vec::new()),
                Some(Hit::Compass(i)) => {
                    // A menu it opens, as Give's, stands under the press.
                    self.pointer = (*x, *y);
                    return Some(self.press_compass(replica, i, measure));
                }
                _ => {}
            }
        }
        let page = self.compass.page.as_mut()?;
        match input {
            Input::Mouse {
                kind: kind @ (MouseKind::ScrollDown | MouseKind::ScrollUp),
                x,
                y,
                steps,
                ..
            } if self
                .compass
                .area
                .contains(x.max(0.0) as u16, y.max(0.0) as u16) =>
            {
                self.scroll_compass(*kind == MouseKind::ScrollDown, *steps);
                Some(Vec::new())
            }
            Input::Key { mods, .. } if mods.ctrl || mods.cmd => None,
            Input::Key { key, mods, .. } => {
                let key = cellix_wire::key_event(*key, *mods);
                Some(self.compass_key(replica, key, measure))
            }
            Input::Text(text) if page.brief.typing => {
                page.brief.question.insert(text);
                Some(Vec::new())
            }
            Input::Text(_) => Some(Vec::new()),
            Input::Mouse { .. } => None,
        }
    }

    /// A key on the page: the question's while it's written, Enter asking it and Escape
    /// leaving it; otherwise Escape closes the page.
    fn compass_key(&mut self, replica: &Replica, key: KeyEvent, measure: &dyn Measure) -> Vec<Out> {
        let Some(page) = self.compass.page.as_mut() else {
            return Vec::new();
        };
        if page.brief.typing {
            match key.key {
                InputKey::Enter => {
                    let Some(i) =
                        (self.compass.hits.iter()).position(|(_, h)| *h == Pressed::BriefAsk)
                    else {
                        return Vec::new();
                    };
                    return self.press_compass(replica, i, measure);
                }
                InputKey::Esc | InputKey::Tab | InputKey::BackTab => page.brief.typing = false,
                _ => {
                    page.brief.question.line_key(key);
                }
            }
            return Vec::new();
        }
        match key.key {
            InputKey::Esc => self.close_compass(replica),
            _ => Vec::new(),
        }
    }
}
