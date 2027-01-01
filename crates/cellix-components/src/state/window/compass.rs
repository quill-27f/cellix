//! Compass in a state window (#115 step 5): a button at the status row's right end, the page
//! as this window's own tab over the panes, drawn from what the server sent (`Replica`'s
//! Compass) by the views the frame route draws it with. What a press changes of the page is
//! the window's; what it asks of the workspace goes to the server as `Act`s on `COMPASS`
//! (`compass::press`). Whether the page is open is said to the server too, as Desktop's Show
//! Compass says it, so Desktop's menu and the server's view stay in step with the window.

use std::path::PathBuf;

use cellix_input::{Command, Key as InputKey, KeyEvent};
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

const TOO_LARGE: &str = "Too much Compass data to show";

/// The window's Compass: the page while it's open and what it keeps of its own.
#[derive(Debug, Default)]
pub struct CompassPart {
    /// The page while it's open, over the panes: its project None for All projects.
    pub page: Option<Page>,
    /// Page rows per notch from the terminal's display. Desktop keeps three.
    pub wheel_lines: Option<u8>,
    /// What the frame route's sidebar keeps: whether Track tracks as research.
    pub side: Side,
    pub(super) sidebar: bool,
    submitting: Option<(u64, PathBuf, String)>,
    asked: Option<(u64, PathBuf, Vec<cellix_wire::compass::Event>)>,
    chart: Option<cellix_wire::compass::RunWatch>,
    reveal_chart: bool,
    side_hits: Vec<(Rect, Pressed)>,
    pub(super) revision: u64,
    drawn: u64,
    visible: u64,
    visible_side: Vec<(Rect, Pressed)>,
    visible_page: Vec<(Rect, Pressed)>,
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
    pub(super) fn begin(&mut self) {
        self.drawn = self.revision;
        self.side_hits.clear();
        self.hits.clear();
    }
    pub(super) fn received(&mut self, replica: &Replica, snapshot: bool) {
        if let Some(page) = &mut self.page {
            // A new reading can arrive while a person considers Record all.
            // Keep the question only for these exact notes on this link.
            if snapshot
                || !self.asked.as_ref().is_some_and(|(_, root, asked)| {
                    page.review
                        && page.project.as_ref() == Some(root)
                        && replica
                            .compass
                            .as_ref()
                            .and_then(|c| c.project(root))
                            .is_some_and(|p| {
                                view::review_notes(p)
                                    .into_iter()
                                    .map(|i| &p.events[i])
                                    .eq(asked)
                            })
                })
            {
                self.asked = None;
                page.asking = None;
            }
            if page.review
                && let Some(p) = page
                    .project
                    .as_deref()
                    .and_then(|root| replica.compass.as_ref()?.project(root))
            {
                let pending = view::review_notes(p);
                if !page.selected.is_some_and(|row| pending.contains(&row)) {
                    page.selected = pending.first().copied();
                }
            }
        }

        self.revision = if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE {
            replica.compass.as_ref().map_or(0, |c| c.revision)
        } else {
            0
        };
        if replica.compass.is_none() {
            self.sidebar = false;
        }
    }
    pub(super) fn reply(&mut self, reply: &cellix_wire::state::Reply) {
        if self
            .submitting
            .as_ref()
            .is_some_and(|(serial, ..)| *serial == reply.serial)
            && let Some((_, root, words)) = self.submitting.take()
            && let Some(page) = &mut self.page
            && page.project.as_ref() == Some(&root)
            && page.brief.question.text() == words
        {
            if reply.outcome == cellix_wire::state::Outcome::Done {
                page.brief.question.clear();
                page.brief.typing = false;
            } else {
                page.brief.typing = true;
            }
        }
        if self.asked.as_ref().is_some_and(|q| q.0 == reply.serial)
            && reply.outcome != cellix_wire::state::Outcome::Done
        {
            self.asked = None;
            if let Some(page) = &mut self.page {
                page.asking = None;
            }
        }
    }

    pub(super) fn present(&mut self) {
        self.visible = self.drawn;
        self.visible_side.clone_from(&self.side_hits);
        self.visible_page.clone_from(&self.hits);
    }
    pub(super) fn unseen(&mut self) {
        self.visible_side.clear();
        self.visible_page.clear();
    }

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
    window.send(COMPASS, window.compass.revision, Action::Compass(press))
}

pub(super) fn command(command: Command) -> bool {
    matches!(
        command,
        Command::ShowCompass
            | Command::CompassAllProjects
            | Command::CompassTrack
            | Command::CompassUntrack
            | Command::CompassCatchUp
            | Command::CompassAsk
            | Command::CompassWhyFile
    )
}

impl Window {
    pub(super) fn terminal_compass(&self, replica: &Replica) -> bool {
        self.foot.framed
            && replica.compass.is_some()
            && replica.minor >= cellix_wire::compass::SIDEBAR_SINCE
    }

    /// Keep the offer made on All projects. A preview is for the listed
    /// workspace itself. A tracked row may never fall back to a preview.
    pub fn open_project_compass(
        &mut self,
        replica: &mut Replica,
        root: &std::path::Path,
        preview: bool,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let Some(c) = replica.compass.as_ref() else {
            return Vec::new();
        };
        if c.shown.too_large {
            self.said = Some("Too much Compass data to open this project".into());
            return Vec::new();
        }
        let hit = if preview {
            if c.shown
                .folders
                .first()
                .is_none_or(|(folder, _)| folder != root)
            {
                self.said = Some("This workspace is no longer listed".into());
                return Vec::new();
            }
            Pressed::PreviewBrief(root.to_path_buf())
        } else if c.shown.tracked.iter().any(|t| t.folder == root) {
            Pressed::Open(root.to_path_buf(), View::Brief, None)
        } else {
            self.said = Some("This project is no longer tracked".into());
            return Vec::new();
        };
        let mut out = self.compass_sidebar(replica, false);
        out.extend(self.compass_hit(replica, hit, measure));
        out
    }

    pub(super) fn all_projects(&mut self, replica: &Replica) -> Vec<Out> {
        self.act_on(
            replica,
            cellix_wire::state::SHELL,
            Action::Command("compass_all_projects".into()),
        )
    }

    fn compass_sidebar(&mut self, replica: &mut Replica, toggle: bool) -> Vec<Out> {
        self.tree_hidden = toggle && self.compass.sidebar && !self.tree_hidden;
        self.compass.sidebar = true;
        self.source.shown = false;
        self.outline.shown = false;
        self.agent_context.shown = false;
        self.todos.shown = false;
        self.project.shown = false;
        self.project.panel.focus = None;
        self.project.target = None;
        self.side.focused = false;
        self.lay_out();
        let mut out = self.watch(replica);
        if toggle
            && !self.tree_hidden
            && replica
                .compass
                .as_ref()
                .is_some_and(|c| c.tracked(&here(c)).is_some() && !c.fresh())
        {
            out.push(act(self, Press::Refresh));
        }
        out
    }

    pub(super) fn compass_command(&mut self, replica: &mut Replica, command: Command) -> Vec<Out> {
        let Some(c) = &replica.compass else {
            return Vec::new();
        };
        let folder = here(c);
        if c.shown.too_large
            && !matches!(command, Command::ShowCompass | Command::CompassAllProjects)
        {
            self.said = Some(TOO_LARGE.into());
            return Vec::new();
        }
        match command {
            Command::ShowCompass => self.compass_sidebar(replica, true),
            Command::CompassTrack => {
                let mut out = self.compass_sidebar(replica, false);
                out.push(act(self, Press::Track { research: false }));
                out
            }
            Command::CompassUntrack => vec![act(self, Press::Untrack(folder))],
            Command::CompassAllProjects => self.all_projects(replica),
            Command::CompassCatchUp => {
                let mut out = self.compass_sidebar(replica, false);
                out.extend(self.act_on(
                    replica,
                    cellix_wire::state::SHELL,
                    Action::Command("compass_catch_up".into()),
                ));
                out
            }
            Command::CompassAsk | Command::CompassWhyFile => {
                let question = if command == Command::CompassWhyFile {
                    let Some(tab) = replica
                        .shell
                        .tabs
                        .iter()
                        .find(|t| Some(t.id) == self.active() && !t.path.is_empty())
                    else {
                        self.said = Some("Open a file to ask why it's like this".into());
                        return Vec::new();
                    };
                    let path = std::path::Path::new(&tab.path);
                    Some(format!(
                        "Why is {} like it is?",
                        path.strip_prefix(&folder).unwrap_or(path).display()
                    ))
                } else {
                    None
                };
                let Some(tracked) = c.tracked(&folder) else {
                    self.said = Some("Track this workspace in Compass to ask about it".into());
                    return Vec::new();
                };
                let mut out = Vec::new();
                if !self.compass.page.as_ref().is_some_and(|p| {
                    p.view == View::Brief && p.project.as_ref() == Some(&tracked.folder)
                }) {
                    if !self.compass.is_open() {
                        self.compass.shown = true;
                        out.push(Out::Send(ClientMsg::Command(WireCommand::ShowCompass(
                            true,
                        ))));
                    }
                    let opened = press::take(
                        Pressed::Open(tracked.folder.clone(), View::Brief, None),
                        (&folder, c),
                        &mut self.compass.page,
                        &mut self.compass.side,
                    );
                    self.lay_out();
                    out.extend(opened.send.into_iter().map(|p| act(self, p)));
                }
                if let Some(question) = question {
                    out.push(act(self, Press::Ask(question)));
                } else if let Some(page) = &mut self.compass.page {
                    page.top = 0;
                    page.brief.typing = true;
                }
                out
            }
            _ => Vec::new(),
        }
    }

    pub(super) fn draw_compass_side(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        replica: &Replica,
        look: Look,
    ) {
        let Some(c) = &replica.compass else { return };
        if c.shown.too_large {
            grid.fill(area, look.theme.sidebar);
            crate::sidebar::title(grid, area, "Compass", look.theme);
            grid.put_str(
                area.x + 1,
                area.y + 2,
                TOO_LARGE,
                look.theme.sidebar,
                area.right(),
            );
            return;
        }
        self.compass.side_hits = view::side(
            Some(grid),
            area,
            (c, &here(c), &self.compass.side),
            (self.hover, look.theme, look.measure),
        );
    }

    fn compass_side_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if !self.compass.sidebar || self.tree_hidden {
            return None;
        }
        let Input::Mouse {
            kind, x, y, steps, ..
        } = input
        else {
            return None;
        };
        let area = self.layout().tree?;
        let (x, y) = (x.max(0.0) as u16, y.max(0.0) as u16);
        if !area.contains(x, y) {
            return None;
        }
        let c = replica.compass.as_ref()?;
        match kind {
            MouseKind::ScrollDown | MouseKind::ScrollUp => {
                let rows = view::side_rows(area, c, &here(c), measure, &self.theme.on_frame());
                let most = rows.saturating_sub(area.h.saturating_sub(1));
                let down = *kind == MouseKind::ScrollDown;
                let by = self.wheel.batch(down, self.wheel_at, *steps) as u16;
                let top = &mut self.compass.side.top;
                *top = if down {
                    top.saturating_add(by).min(most)
                } else {
                    top.saturating_sub(by)
                };
                Some(Vec::new())
            }
            MouseKind::Left => {
                let at = |hits: &[(Rect, Pressed)]| {
                    hits.iter().rev().find(|(r, _)| r.contains(x, y)).cloned()
                };
                if let Some((rect, hit)) = at(&self.compass.visible_side)
                    && self.compass.visible == self.compass.revision
                    && at(&self.compass.side_hits).as_ref() == Some(&(rect, hit.clone()))
                {
                    self.pointer = (x as f32, y as f32);
                    return Some(self.compass_hit(replica, hit, measure));
                }
                Some(Vec::new())
            }
            _ => None,
        }
    }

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
        self.compass.asked = None;
        self.compass.chart = None;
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
        // The chart can be taller than the placeholder. Reveal it once
        // its samples arrive, never again on a live update or a wheel.
        if self.compass.reveal_chart
            && let Some(c) = replica.compass.as_ref()
            && let Some(page) = &self.compass.page
            && page.view == View::Runs
            && (page.runs.too_large
                || page
                    .runs
                    .run
                    .as_ref()
                    .is_none_or(|name| page.runs.history.contains_key(name)))
        {
            self.compass.reveal_chart = false;
            self.reveal_compass(c, look.measure);
        }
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
        let (Some(_), Some(compass)) = (&self.compass.page, replica.compass.as_ref()) else {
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
        let row = if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE && self.foot.framed {
            self.draw_sidebar_button(grid, look, row)
        } else {
            row
        };
        let page = self.compass.page.as_ref().unwrap();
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
        if compass.shown.too_large {
            grid.fill(area, look.theme.text);
            grid.put_str(
                area.x + 1,
                area.y + 1,
                TOO_LARGE,
                look.theme.text,
                area.right(),
            );
            return true;
        }
        let (spots, rows) = Self::lay_compass(
            Some(grid),
            area,
            compass,
            page,
            look,
            self.hover,
            (
                self.compass.side.research,
                self.compass_beside(compass, page),
            ),
        );
        self.compass.area = area;
        self.compass.rows = rows;
        self.compass.hits = spots;
        for (i, (rect, _)) in self.compass.hits.iter().enumerate().rev() {
            // Within the page, whose rows scrolled out of it aren't pressed.
            if let Some(rect) = within(*rect, area) {
                self.hits.push((rect, Hit::Compass(i)));
            }
        }
        true
    }

    fn compass_beside(&self, c: &crate::compass::Replica, page: &Page) -> bool {
        self.compass.sidebar
            && self.layout().tree.is_some()
            && page
                .project
                .as_ref()
                .is_some_and(|root| c.tracked(&here(c)).is_some_and(|t| &t.folder == root))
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
        (research, beside): (bool, bool),
    ) -> (Vec<(Rect, Pressed)>, u16) {
        let here = here(compass);
        let theme = look.theme;
        if page.project.is_some() {
            let state = (compass as &dyn Source, page, here.as_path(), beside);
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
            preview: Some(research),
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
        let Some((_, hit)) = self.compass.hits.get(i).cloned() else {
            return Vec::new();
        };
        if self.compass.revision != 0
            && (self.compass.visible != self.compass.revision
                || self.compass.visible_page.get(i) != self.compass.hits.get(i))
        {
            return Vec::new();
        }
        self.compass_hit(replica, hit, measure)
    }

    fn compass_hit(&mut self, replica: &Replica, hit: Pressed, measure: &dyn Measure) -> Vec<Out> {
        let Some(compass) = replica.compass.as_ref() else {
            return Vec::new();
        };
        if matches!(hit, Pressed::All | Pressed::Back) && self.terminal_compass(replica) {
            return self.all_projects(replica);
        }
        if !matches!(hit, Pressed::BriefQuestion | Pressed::BriefAsk)
            && let Some(page) = &mut self.compass.page
        {
            page.brief.typing = false;
        }
        if matches!(hit, Pressed::Open(..) | Pressed::PreviewBrief(_)) && self.compact() {
            self.sidebar_drawer = false;
        }
        if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE {
            match hit {
                Pressed::AskAll(yes) => {
                    if let Some(page) = self.compass.page.as_mut().filter(|p| p.review)
                        && let Some(root) = page.project.clone()
                    {
                        let Some(p) = compass.project(&root) else {
                            return Vec::new();
                        };
                        let notes = view::review_notes(p)
                            .into_iter()
                            .map(|i| p.events[i].clone())
                            .collect();
                        page.asking = Some(yes);
                        let ask = act(
                            self,
                            Press::AskAll {
                                root: root.clone(),
                                yes,
                            },
                        );
                        self.compass.asked = Some((self.serial, root, notes));
                        return vec![ask];
                    }
                    return Vec::new();
                }
                Pressed::AnswerAll(_) | Pressed::CancelAll => {
                    if let Some((asked, ..)) = self.compass.asked.take()
                        && let Some(page) = &mut self.compass.page
                        && let Some(yes) = page.asking.take()
                    {
                        let confirm = hit == Pressed::AnswerAll(yes);
                        return vec![act(self, Press::AnswerAll { asked, confirm })];
                    }
                    return Vec::new();
                }
                Pressed::CatchUpTab => return vec![act(self, Press::CatchUpTab)],
                _ => {}
            }
        }
        if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE {
            match hit {
                Pressed::Todo(_) | Pressed::PlanRun(_) => {
                    let Some(root) = self.compass.page.as_ref().and_then(|p| p.project.clone())
                    else {
                        return Vec::new();
                    };
                    let press = match hit {
                        Pressed::Todo(words) => Press::ProjectTodo(root, words),
                        Pressed::PlanRun(id) => Press::ProjectRun(root, id),
                        _ => unreachable!(),
                    };
                    return vec![act(self, press)];
                }
                Pressed::BriefGive(id) => {
                    let Some(root) = self
                        .compass
                        .page
                        .as_ref()
                        .filter(|p| !p.brief.preview)
                        .and_then(|p| p.project.clone())
                    else {
                        return Vec::new();
                    };
                    let Some(giver) = compass.shown.give.as_ref().and_then(|g| g.default.as_ref())
                    else {
                        self.open_give_menu(replica, (root, false, id), measure);
                        return Vec::new();
                    };
                    return vec![act(
                        self,
                        Press::Brief {
                            root,
                            preview: false,
                            press: cellix_wire::compass::BriefPress::GiveTo(id, giver.to.clone()),
                        },
                    )];
                }
                Pressed::BriefTodo(id) => {
                    if !self.compass.page.as_ref().is_some_and(|p| {
                        p.project.as_ref() == compass.tracked(&here(compass)).map(|t| &t.folder)
                    }) {
                        self.said = Some("Open that workspace to use its to-dos".into());
                        return Vec::new();
                    }
                    if let Some(target) = self.todos.linked_task(&format!("brief-{id}")) {
                        return self.begin_todo(replica, target);
                    }
                    self.said = Some("The to-do changed. Refresh the Brief".into());
                    return Vec::new();
                }
                Pressed::ManageHarness(root) => return vec![act(self, Press::ManageHarness(root))],
                Pressed::BriefSummarySettings => return vec![act(self, Press::SummarySettings)],
                _ => {}
            }
        }
        if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE
            && let Pressed::BriefAction(ref id, view::BriefAction::Discuss) = hit
        {
            if let Some(root) = self
                .compass
                .page
                .as_ref()
                .filter(|p| !p.brief.preview)
                .and_then(|p| p.project.clone())
                && let Some(rec) = compass
                    .brief(&root)
                    .and_then(|b| b.recommendations.iter().find(|r| r.id == *id))
            {
                if compass
                    .shown
                    .folders
                    .first()
                    .and_then(|(_, t)| t.as_ref())
                    .is_none_or(|t| t.folder != root)
                {
                    self.said = Some("Open that workspace to discuss its recommendations".into());
                    return Vec::new();
                }
                return self.discuss(replica, root, rec);
            }
            return Vec::new();
        }
        if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE && hit == Pressed::BriefAsk {
            if self.compass.submitting.is_some() {
                return Vec::new();
            }
            let Some(page) = self.compass.page.as_mut() else {
                return Vec::new();
            };
            let Some(root) = page.project.clone() else {
                return Vec::new();
            };
            if compass
                .tracked(&here(compass))
                .is_none_or(|t| t.folder != root)
            {
                self.said = Some("Open that workspace to ask about its project".into());
                return Vec::new();
            }
            let words = page.brief.question.text().to_owned();
            if words.trim().is_empty() {
                page.brief.typing = true;
                self.said = Some(
                    "Write a question first: where something stands, or why it was decided".into(),
                );
                return Vec::new();
            }
            let out = act(self, Press::Ask(words.clone()));
            self.compass.submitting = Some((self.serial, root, words));
            return vec![out];
        }
        let was_open = self.compass.is_open();
        let here = here(compass);
        let beside = self
            .compass
            .page
            .as_ref()
            .is_some_and(|p| self.compass_beside(compass, p));
        let then = press::take_beside(
            beside,
            hit,
            (&here, compass),
            &mut self.compass.page,
            &mut self.compass.side,
        );
        if then.say.is_some() {
            self.said = then.say;
        }
        if then.reveal {
            self.lay_out();
            self.reveal_compass(compass, measure);
        }
        if let Some((root, preview, id)) = then.give_menu {
            self.open_give_menu(replica, (root, preview, id), measure);
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut opens = false;
        if !was_open && self.compass.is_open() {
            self.compass.shown = true;
            out.push(Out::Send(ClientMsg::Command(WireCommand::ShowCompass(
                true,
            ))));
            self.lay_out();
        }
        for press in then.send {
            if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE
                && matches!(
                    press,
                    Press::Brief {
                        press: cellix_wire::compass::BriefPress::Evidence(_),
                        ..
                    }
                )
            {
                opens = true;
            }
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
        let items =
            crate::give::recipient_items(givers, &self.theme, |giver| super::LinkPick::Give {
                revision: self.compass.revision,
                root: root.clone(),
                preview,
                id: id.clone(),
                to: giver.to.clone(),
            });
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
        let Some(area) = Self::compass_area(&self.layout()) else {
            return;
        };
        let beside = self
            .compass
            .page
            .as_ref()
            .is_some_and(|p| self.compass_beside(compass, p));
        let Some(page) = &mut self.compass.page else {
            return;
        };
        let here = here(compass);
        let state = (compass as &dyn Source, &*page, here.as_path(), beside);
        if let Some(rows) = view::opened(area, state, (&self.theme, measure)) {
            page.top = view::reveal(page.top, area.h, rows);
        }
    }

    fn chart(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < cellix_wire::compass::SIDEBAR_SINCE {
            return Vec::new();
        }
        let watch = self
            .compass
            .page
            .as_mut()
            .filter(|p| p.view == View::Runs)
            .and_then(|page| {
                let c = replica.compass.as_ref()?;
                let root = page.project.as_ref()?;
                let research = c.project(root)?.research.as_ref()?;
                page.runs.follow(research);
                page.runs.too_large = c.shown.chart_too_large;
                page.runs.history.clear();
                for s in &c.shown.histories {
                    if &s.root == root
                        && (page.runs.run.as_ref() == Some(&s.folder)
                            || page.runs.pinned.as_ref() == Some(&s.folder))
                    {
                        page.runs
                            .history
                            .insert(s.folder.clone(), (Default::default(), s.history.clone()));
                    }
                }
                page.runs.choose_metric();
                Some(cellix_wire::compass::RunWatch {
                    root: root.clone(),
                    run: page.runs.run.clone(),
                    pinned: page.runs.pinned.clone(),
                })
            });
        if self.compass.chart == watch {
            return Vec::new();
        }
        self.compass.chart = watch.clone();
        self.compass.reveal_chart = watch.is_some();
        vec![act(self, Press::Chart(watch))]
    }

    pub(super) fn chart_command(
        &mut self,
        replica: &Replica,
        command: Command,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        use cellix_input::Direction;
        if !matches!(
            command,
            Command::Move(
                Direction::Left | Direction::Right | Direction::Top | Direction::Bottom,
                _
            ) | Command::Indent
                | Command::Outdent
        ) || replica.minor < cellix_wire::compass::SIDEBAR_SINCE
            || self.over() != Some(super::Over::Compass)
        {
            return None;
        }
        let page = self
            .compass
            .page
            .as_mut()
            .filter(|p| p.view == View::Runs)?;
        let c = replica.compass.as_ref()?;
        let research = c.project(page.project.as_deref()?)?.research.as_ref()?;
        page.runs.navigate(research, command);
        if matches!(command, Command::Indent | Command::Outdent) {
            self.reveal_compass(c, measure);
        }
        Some(self.chart(replica))
    }

    /// What the page wants of the server that it hasn't asked: the plan compared from the
    /// moment it shows, as the frame route asks when its Plan view shows; and a research
    /// paper's figures, once, as its Research view shows them (1.43).
    pub(super) fn compass_wants(&mut self, replica: &Replica) -> Vec<Out> {
        let mut out = self.chart(replica);
        out.extend(self.compass_content(replica));
        out
    }

    fn compass_content(&mut self, replica: &Replica) -> Vec<Out> {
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
        if compass.shown.too_large {
            return Vec::new();
        }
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

    fn compass_rows(&mut self, down: bool, by: u16) {
        let most = self
            .compass
            .rows
            .saturating_sub(self.compass.area.h.saturating_sub(1));
        let Some(page) = &mut self.compass.page else {
            return;
        };

        page.top = if down {
            page.top.saturating_add(by).min(most)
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
        if let Some(out) = self.compass_side_input(replica, input, measure) {
            return Some(out);
        }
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
                let lines = self.compass.wheel_lines.unwrap_or(3).max(1);
                let by = u16::from((*steps).max(1)) * u16::from(lines);
                if let Some((first, last)) = self.compass.hits.iter().find_map(|(r, h)| match h {
                    Pressed::RunList { first, last_start } if r.contains(*x as u16, *y as u16) => {
                        Some((*first, *last_start))
                    }
                    _ => None,
                }) {
                    let by = usize::from(by);
                    page.runs.top = Some(if *kind == MouseKind::ScrollDown {
                        first.saturating_add(by).min(last)
                    } else {
                        first.saturating_sub(by)
                    });
                    return Some(Vec::new());
                }
                self.compass_rows(*kind == MouseKind::ScrollDown, by);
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
        if let Some(command) = self.bindings.command(key)
            && let Some(out) = self.chart_command(replica, command, measure)
        {
            return out;
        }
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
        if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE && page.view == View::Brief {
            match key.key {
                InputKey::Tab | InputKey::BackTab => {
                    press::tab(
                        page,
                        self.compass.hits.iter().map(|(_, h)| h.clone()),
                        key.key == InputKey::BackTab || key.mods.shift,
                    );
                    return Vec::new();
                }
                InputKey::Enter | InputKey::Char(' ') => {
                    if let Some(i) = self
                        .compass
                        .hits
                        .iter()
                        .position(|(_, h)| Some(h) == page.brief.focus.as_ref())
                    {
                        return self.press_compass(replica, i, measure);
                    }
                    return Vec::new();
                }
                InputKey::Char('r') => {
                    return self.compass_hit(replica, Pressed::BriefRefresh, measure);
                }
                _ => {}
            }
        }
        match key.key {
            InputKey::Esc => self.close_compass(replica),
            InputKey::Down | InputKey::Up | InputKey::PageDown | InputKey::PageUp
                if replica.minor >= cellix_wire::compass::SIDEBAR_SINCE =>
            {
                let by = if matches!(key.key, InputKey::PageDown | InputKey::PageUp) {
                    self.compass.area.h.saturating_sub(2)
                } else {
                    1
                };
                self.compass_rows(matches!(key.key, InputKey::Down | InputKey::PageDown), by);
                Vec::new()
            }
            _ => Vec::new(),
        }
    }
}
