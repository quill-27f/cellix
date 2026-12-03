//! Compass in the window: the sidebar's view of this workspace, a project's page in the main
//! area (its map, decisions and plan then and now) with a tab of its own as Settings has, and
//! the item at the right of the bar at the foot that says what needs the person across every
//! tracked project and opens All projects, which is in the layer above every workspace
//! (`crate::above`), not in any one of them.

use super::*;
use crate::compass_view::{
    self as view, Hit as CompassHit, Page as CompassPage, View as CompassView,
};
use cellix_review::compass::{self as model, Kind as ProjectKind};

/// Below this many columns the bar's item is its mark and the count, without its words.
const COMPASS_WORDS_FROM: u16 = 100;

impl App {
    /// Shows Compass in the sidebar, as its view's icon or View: Show Compass does.
    pub(super) fn show_compass(&mut self) {
        self.search.focus = None;
        self.source.focused = false;
        self.review = None;
        self.sidebar_view = SidebarView::Compass;
        self.show_sidebar = true;
        self.drawer = self.view_drawer();
        if self.compass.tracked(self.workspace.root()).is_some() && !self.compass.fresh {
            self.compass.read();
        }
    }

    pub(super) fn draw_compass_side(&self, grid: &mut Grid, area: Rect, theme: &Theme) {
        let state = (&self.compass, self.workspace.root(), &self.compass_side);
        view::side(Some(grid), area, state, (self.hover, theme, &*self.measure));
    }

    /// What's where in the sidebar's view, as it was drawn.
    fn compass_side_spots(&self) -> Vec<(Rect, CompassHit)> {
        let Some(area) = self.sidebar_area() else {
            return Vec::new();
        };
        let theme = self.theme.on_frame();
        let state = (&self.compass, self.workspace.root(), &self.compass_side);
        view::side(None, area, state, (None, &theme, &*self.measure))
    }

    pub(super) fn click_compass_side(&mut self, x: u16, y: u16) {
        let hit = self
            .compass_side_spots()
            .into_iter()
            // What was drawn last is on top: a button in a row is its own.
            .rev()
            .find(|(rect, _)| rect.contains(x, y))
            .map(|(_, hit)| hit);
        if let Some(hit) = hit {
            self.use_compass_hit(hit);
        }
    }

    pub(super) fn scroll_compass_side(&mut self, delta: isize) {
        let Some(area) = self.sidebar_area() else {
            return;
        };
        let theme = self.theme.on_frame();
        let rows = view::side_rows(
            area,
            &self.compass,
            self.workspace.root(),
            &*self.measure,
            &theme,
        );
        let most = rows.saturating_sub(area.h.saturating_sub(1));
        let top = (self.compass_side.top as isize + delta).clamp(0, most as isize);
        self.compass_side.top = top as u16;
    }

    /// Tracks this workspace in Compass, as its repository's root.
    pub(super) fn track_workspace(&mut self, kind: ProjectKind) {
        let folder = self.workspace.root().to_path_buf();
        match self.compass.track(&folder, kind) {
            Ok(root) => {
                let name = view::folder_name(&root);
                let what = match kind {
                    ProjectKind::Product => "a product",
                    ProjectKind::Research => "research",
                };
                self.say(format!("Compass tracks {name} as {what}"));
            }
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    pub(super) fn untrack_workspace(&mut self) {
        let folder = self.workspace.root().to_path_buf();
        self.untrack_project(&folder);
    }

    fn untrack_project(&mut self, folder: &Path) {
        let name = self
            .compass
            .tracked(folder)
            .map(|t| view::folder_name(&t.folder));
        match self.compass.untrack(folder) {
            Ok(true) => {
                self.say(format!(
                    "Compass no longer tracks {}",
                    name.unwrap_or_default()
                ));
                // Its page goes with it: All projects isn't here to fall back to.
                if self.compass_page.as_ref().is_some_and(|page| {
                    page.project
                        .as_deref()
                        .is_none_or(|p| self.compass.tracked(p).is_none())
                }) {
                    self.compass_page = None;
                }
            }
            Ok(false) => self.say("Compass doesn't track this workspace"),
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    /// What All projects in the layer counts "since you last looked" from: when the person
    /// had last looked at each tracked project. Opening it is looking, so each is marked as
    /// looked at now, and the layer keeps the old times for as long as it stays up.
    pub(crate) fn compass_looked(&mut self) -> std::collections::HashMap<PathBuf, Option<u64>> {
        let seen = self
            .compass
            .tracking
            .tracked
            .iter()
            .map(|t| (t.folder.clone(), self.compass.tracking.seen(&t.folder)))
            .collect();
        let roots: Vec<PathBuf> = self
            .compass
            .tracking
            .tracked
            .iter()
            .map(|t| t.folder.clone())
            .collect();
        if let Err(e) = self.compass.look(&roots) {
            self.say(format!("Compass couldn't keep when you looked: {e}"));
        }
        if !self.compass.fresh && !self.compass.tracking.tracked.is_empty() {
            self.compass.read();
        }
        seen
    }

    /// What Compass has read, for the layer above the workspaces.
    pub(crate) fn compass(&self) -> &crate::compass::Compass {
        &self.compass
    }

    /// A project pressed in All projects, in its own workspace: Compass in the sidebar, and
    /// the project's map in front.
    pub(crate) fn open_project_compass(&mut self, root: PathBuf) {
        self.show_compass();
        self.open_compass_project(root, CompassView::Map, None);
    }

    /// Tracks a workspace other than this one, offered at the foot of All projects.
    pub(crate) fn track_folder(&mut self, folder: &Path) {
        match self.compass.track(folder, ProjectKind::Product) {
            Ok(root) => self.say(format!("Compass tracks {}", view::folder_name(&root))),
            Err(e) => self.say(format!("Compass couldn't keep what it tracks: {e}")),
        }
    }

    /// Opens a project's page, in a view, with an event picked or the one it opens on.
    fn open_compass_project(&mut self, root: PathBuf, which: CompassView, selected: Option<usize>) {
        if self.compass_page.is_none() {
            let seen = self
                .compass
                .tracking
                .tracked
                .iter()
                .map(|t| (t.folder.clone(), self.compass.tracking.seen(&t.folder)))
                .collect();
            self.compass_page = Some(CompassPage::all(seen));
        }
        self.settings_page = None;
        self.review = None;
        self.drawer = false;
        let picked = selected.or_else(|| self.compass.project(&root).and_then(view::default_event));
        if let Some(page) = &mut self.compass_page {
            page.project = Some(root.clone());
            page.view = which;
            page.selected = picked;
            page.more = false;
            page.managing = false;
            page.row = None;
            page.top = 0;
        }
        if let Err(e) = self.compass.look(std::slice::from_ref(&root)) {
            self.say(format!("Compass couldn't keep when you looked: {e}"));
        }
    }

    pub(crate) fn use_compass_hit(&mut self, hit: CompassHit) {
        match hit {
            CompassHit::Track => {
                let kind = if self.compass_side.research {
                    ProjectKind::Research
                } else {
                    ProjectKind::Product
                };
                self.track_workspace(kind);
            }
            CompassHit::TrackResearch => self.track_workspace(ProjectKind::Research),
            CompassHit::Research => self.compass_side.research = !self.compass_side.research,
            CompassHit::All => self.ask_above(crate::above::Tab::Projects),
            CompassHit::TrackFolder(folder) => self.track_folder(&folder),
            CompassHit::Open(root, which, selected) => {
                self.open_compass_project(root, which, selected);
            }
            CompassHit::Confirm(root, id) => self.answer_note(&root, &id, true),
            CompassHit::Dismiss(root, id) => self.answer_note(&root, &id, false),
            CompassHit::Manage => {
                if let Some(page) = &mut self.compass_page {
                    page.managing = !page.managing;
                }
            }
            CompassHit::Untrack(root) => self.untrack_project(&root),
            CompassHit::SwitchKind(root) => {
                let kind = match self.compass.tracked(&root).map(|t| t.kind) {
                    Some(ProjectKind::Product) => ProjectKind::Research,
                    _ => ProjectKind::Product,
                };
                if let Err(e) = self.compass.set_kind(&root, kind) {
                    self.say(format!("Compass couldn't keep what it tracks: {e}"));
                }
            }
            // All projects is above the workspaces: the project's page stays as it was.
            CompassHit::Back => self.ask_above(crate::above::Tab::Projects),
            CompassHit::View(which) => {
                let root = self.compass_page.as_ref().and_then(|p| p.project.clone());
                let picked = root
                    .as_deref()
                    .and_then(|r| self.compass.project(r))
                    .and_then(view::default_event);
                if let Some(page) = &mut self.compass_page {
                    if page.view != which && page.selected.is_none() {
                        page.selected = picked;
                    }
                    page.view = which;
                    page.top = 0;
                }
            }
            CompassHit::Event(index) => {
                if let Some(page) = &mut self.compass_page {
                    page.selected = Some(index);
                    page.more = false;
                }
            }
            CompassHit::More => {
                if let Some(page) = &mut self.compass_page {
                    page.more = !page.more;
                }
            }
            CompassHit::Since(since) => {
                if let Some(page) = &mut self.compass_page {
                    page.since = since;
                }
            }
            CompassHit::Row(index) => {
                if let Some(page) = &mut self.compass_page {
                    page.row = (page.row != Some(index)).then_some(index);
                }
            }
            CompassHit::OpenAt(file, line) => self.open_in_project(&file, line),
            CompassHit::Todo(words) => self.compass_todo(&words),
        }
    }

    /// The project the page shows, else this workspace's.
    fn compass_root(&self) -> PathBuf {
        self.compass_page
            .as_ref()
            .and_then(|page| page.project.clone())
            .or_else(|| {
                self.compass
                    .tracked(self.workspace.root())
                    .map(|t| t.folder.clone())
            })
            .unwrap_or_else(|| self.workspace.root().to_path_buf())
    }

    /// Opens a file of the project's in a tab, at a line where one's given: a section of the
    /// paper at its heading, a run's results, a figure.
    fn open_in_project(&mut self, file: &str, line: Option<usize>) {
        let path = self.compass_root().join(file);
        if let Err(e) = self.open(&path) {
            self.say(format!("Couldn't open {file}: {e}"));
            return;
        }
        if let Some(line) = line {
            self.go_to(crate::palette::Place { line, column: None });
        }
    }

    /// Makes a to-do in the project that names what it's about. The link goes one way: the
    /// to-do is the person's from then on, and nothing keeps the two in step.
    fn compass_todo(&mut self, words: &str) {
        let root = self.compass_root();
        let you = cellix_review::compass::YOU;
        match cellix_review::todos::add(&root, words, you, you, None, "") {
            Ok(_) => self.say(format!("Added a to-do: {words}")),
            Err(e) => self.say(format!("Couldn't add the to-do: {e}")),
        }
    }

    /// The paper's figures the page shows, asked for small enough for it, where there are
    /// pixels to draw them with.
    fn want_pictures(&mut self, root: &Path) {
        let Some(cell) = self
            .measure
            .cell_pixels()
            .filter(|_| !self.measure.in_cells())
        else {
            return;
        };
        let paths: Vec<PathBuf> = self
            .compass
            .project(root)
            .and_then(|p| p.research.as_ref())
            .map(|research| {
                (research.figures.iter())
                    .filter_map(|f| f.path.as_ref().map(|p| root.join(p)))
                    .collect()
            })
            .unwrap_or_default();
        for path in paths {
            self.compass.picture(&path, cell, view::FIGURE_SIZE);
        }
    }

    /// The person's yes or no to an agent's note: written to the project's log, and shown at
    /// once, before the next read says the same.
    fn answer_note(&mut self, root: &Path, id: &str, yes: bool) {
        let written = if yes {
            model::confirm(root, id)
        } else {
            model::dismiss(root, id)
        };
        match written {
            Ok(_) => {
                self.compass.answered(id, yes);
                self.say(if yes {
                    "Recorded: it's on the map now"
                } else {
                    "Set aside: it isn't a decision"
                });
            }
            Err(e) => self.say(format!("Compass couldn't answer the note: {e}")),
        }
    }

    // -----------------------------------------------------------------------------------
    // The page

    /// Draws the Compass page and its tab, when it's open: true when it was.
    pub(super) fn draw_compass_page(&self, grid: &mut Grid) -> bool {
        let Some(page) = &self.compass_page else {
            return false;
        };
        self.draw_compass_tab(grid, &page.title());
        let area = self.sheet_area();
        let state = (&self.compass, page, self.workspace.root());
        view::page(
            Some(grid),
            area,
            state,
            (self.hover, &self.theme, &*self.measure),
        );
        true
    }

    /// The page's tab, as Settings' is: its mark, its name and its ×.
    fn draw_compass_tab(&self, grid: &mut Grid, name: &str) {
        let main = self.main_area();
        let theme = &self.theme;
        grid.fill(Rect::new(main.x, main.y, main.w, 1), theme.tab);
        self.rule_under_tabs(grid, main);
        let area = self.tabs_area();
        let wide = self.measure.width(name, Font::default());
        let width = self.tab_columns(wide).min(area.w);
        let tab = Rect::new(area.x, area.y, width, 1);
        let style = self.front_tab();
        grid.fill(tab, style);
        if self.measure.in_cells() {
            let close = tab.right().saturating_sub(2);
            let (x, y) = (area.x, area.y);
            grid.label_at(f32::from(x) + 1.5, x + 2, y, name, style, close, 100);
            grid.glyph(close as f32, area.y, Icon::Close, theme.tab.fg, "×", style);
            return;
        }
        let top = tab.y as f32 + 1.0 - TAB_LINE;
        let edge = Bounds::cells(tab.x as f32, top, tab.w as f32, TAB_LINE);
        grid.panel(edge, 0, Some(theme.accent), None);
        let third = (f32::from(width) - crate::measures::tab_painted(wide, 0.0)) / 3.0;
        let lead = f32::from(tab.x) + third;
        let mark = Bounds::cells(
            lead + crate::measures::TAB_MARK,
            f32::from(tab.y) + (1.0 - TAB_ICON_SIZE) / 2.0,
            TAB_ICON_SIZE * 2.0,
            TAB_ICON_SIZE,
        );
        grid.paint.push(cellix_render::Paint::Icon {
            bounds: mark,
            icon: Icon::Compass,
            color: theme.tab.fg,
        });
        let last = tab.right().saturating_sub(1);
        let at = lead + crate::measures::TAB_NAME;
        grid.label_at(at, tab.x + 3, tab.y, name, style, last, 100);
        let close = at + wide + crate::measures::TAB_CLOSE_AIR + third;
        grid.glyph_in(
            (close, last),
            tab.y,
            (Icon::Close, theme.tab.fg),
            "×",
            style,
        );
    }

    /// Where the page's tab's × is.
    fn compass_tab_close(&self) -> Option<Rect> {
        let page = self.compass_page.as_ref()?;
        let area = self.tabs_area();
        let wide = self.measure.width(&page.title(), Font::default());
        let width = self.tab_columns(wide).min(area.w);
        let end = area.x + width;
        Some(Rect::new(end.saturating_sub(3), area.y, 3, 1))
    }

    /// What's where on the page, as it was drawn, and how many rows it has.
    fn compass_page_spots(&self) -> (Vec<(Rect, CompassHit)>, u16) {
        let Some(page) = &self.compass_page else {
            return (Vec::new(), 0);
        };
        let area = self.sheet_area();
        let state = (&self.compass, page, self.workspace.root());
        view::page(None, area, state, (None, &self.theme, &*self.measure))
    }

    /// A press, the wheel or the pointer over the page or its tab. True when it was the
    /// page's.
    pub(super) fn compass_mouse(&mut self, mouse: MouseEvent) -> bool {
        if self.compass_page.is_none() || !self.main_area().contains(mouse.x, mouse.y) {
            return false;
        }
        let on_tabs = self.tabs_area().contains(mouse.x, mouse.y);
        match mouse.kind {
            MouseKind::Middle if on_tabs => self.compass_page = None,
            MouseKind::Left if on_tabs => {
                if self
                    .compass_tab_close()
                    .is_some_and(|close| close.contains(mouse.x, mouse.y))
                {
                    self.compass_page = None;
                }
            }
            MouseKind::Left => {
                let hit = self
                    .compass_page_spots()
                    .0
                    .into_iter()
                    .rev()
                    .find(|(rect, _)| rect.contains(mouse.x, mouse.y))
                    .map(|(_, hit)| hit);
                if let Some(hit) = hit {
                    self.use_compass_hit(hit);
                }
            }
            MouseKind::ScrollUp | MouseKind::ScrollDown => {
                let delta = if mouse.kind == MouseKind::ScrollUp {
                    -self.wheel_lines
                } else {
                    self.wheel_lines
                };
                self.scroll_compass_page(delta);
            }
            _ => {}
        }
        true
    }

    fn scroll_compass_page(&mut self, delta: isize) {
        let (_, rows) = self.compass_page_spots();
        let visible = self.sheet_area().h;
        let most = rows.saturating_sub(visible.saturating_sub(1));
        if let Some(page) = &mut self.compass_page {
            let top = (page.top as isize + delta).clamp(0, most as isize);
            page.top = top as u16;
        }
    }

    /// Keys while the page is in front: Escape closes it; the arrows and the page keys
    /// scroll. True when the page took the key.
    pub(super) fn compass_key(&mut self, key: KeyEvent) -> bool {
        let page_rows = self.sheet_area().h.saturating_sub(2) as isize;
        if !matches!(self.overlay, Overlay::None) || key.mods.ctrl || key.mods.alt {
            return false;
        }
        if self.compass_page.is_none() {
            return false;
        }
        match key.key {
            Key::Esc => self.compass_page = None,
            Key::Down => self.scroll_compass_page(1),
            Key::Up => self.scroll_compass_page(-1),
            Key::PageDown => self.scroll_compass_page(page_rows),
            Key::PageUp => self.scroll_compass_page(-page_rows),
            _ => return false,
        }
        true
    }

    /// Takes in what Compass read, asks for the plan compared where the page shows it, and
    /// picks the event a project's page opens on once the project has been read.
    pub(super) fn poll_compass(&mut self) -> bool {
        let changed = self.compass.poll();
        let shown = self.compass_page.as_ref().and_then(|p| {
            p.project
                .clone()
                .map(|root| (root, p.view, p.since, p.selected))
        });
        if let Some((root, which, since, selected)) = shown {
            if which == CompassView::Plan {
                self.compass.drift(&root, since);
            }
            if which == CompassView::Research {
                self.want_pictures(&root);
            }
            if selected.is_none() {
                let picked = self.compass.project(&root).and_then(view::default_event);
                if let Some(page) = &mut self.compass_page {
                    page.selected = picked;
                }
            }
        }
        changed
    }

    // -----------------------------------------------------------------------------------
    // The bar at the foot

    /// What the bar's item says: its name, where there's room for it, and what needs the
    /// person, if anything does.
    fn compass_words(&self) -> (Option<&'static str>, Option<String>) {
        let wide = self.size.0 >= COMPASS_WORDS_FROM;
        let n = self.compass.needs_count();
        let needs = (n > 0).then(|| {
            if !wide {
                n.to_string()
            } else if n == 1 {
                "1 needs you".to_string()
            } else {
                format!("{n} need you")
            }
        });
        (wide.then_some("Compass"), needs)
    }

    /// Where the Compass item sits in the status bar, as (start, end) columns: before the
    /// bell, when anything is tracked.
    pub(crate) fn status_compass(&self) -> Option<(u16, u16)> {
        if self.in_pane || self.compass.tracking.tracked.is_empty() {
            return None;
        }
        let (name, needs) = self.compass_words();
        let mut width = 2 + 1;
        if let Some(name) = name {
            width += self.status_span(name) + 1;
        }
        if let Some(needs) = &needs {
            width += 2 + self.status_span(needs) + 1;
        }
        let end = match self.status_bell() {
            Some((at, _)) => at.saturating_sub(1),
            None => {
                let edge = self.size.0.saturating_sub(1);
                self.quit_button()
                    .map_or(edge, |cell| cell.x.saturating_sub(QUIT_LEAD))
            }
        };
        Some((end.saturating_sub(width), end))
    }

    /// Where the bar's own items at its right end start: the workspaces' button, else
    /// Compass's, else the bell's.
    pub(crate) fn status_tail(&self) -> Option<u16> {
        self.status_workspaces()
            .or_else(|| self.status_compass())
            .or_else(|| self.status_bell())
            .map(|(at, _)| at)
    }

    /// The Compass item: its mark and name, and what needs the person in the colour that
    /// says so, with the needs-you dot the bar's other word of it has. Quiet when nothing
    /// does.
    pub(super) fn draw_status_compass(&self, grid: &mut Grid, (at, end): (u16, u16), y: u16) {
        let theme = &self.theme;
        let bar = theme.status;
        let hovered = self
            .hover
            .is_some_and(|h| h.1 == y && h.0 >= at && h.0 < end);
        let showing = self.above.get() == Some(crate::above::Tab::Projects);
        let (name, needs) = self.compass_words();
        let (top, bottom) = status_chip(self.measure.as_ref());
        if hovered || showing {
            let fill = if showing { theme.tint } else { theme.row_hover };
            let left = at as f32 + 0.4;
            let right = end as f32 - 0.4;
            let chip = Bounds::cells(left, y as f32 + top, right - left, bottom - top);
            grid.panel(chip, 22, Some(fill), None);
        }
        let color = if hovered || showing {
            theme.text.fg
        } else {
            bar.fg
        };
        let style = Style { fg: color, ..bar };
        let icon = status_icon(self.measure.as_ref());
        let middle = at as f32 + 1.0 + STATUS_PAD;
        let level = y as f32 + (top + bottom) / 2.0;
        grid.glyph(at as f32 + 1.0, y, Icon::Compass, color, "◈", bar);
        if let Some(Paint::Icon { bounds, .. }) = grid.paint.last_mut() {
            *bounds = Bounds::cells(middle - icon, level - icon / 2.0, icon * 2.0, icon);
        }
        // Placed by what the words measure, so the count stands as near its name as the
        // name does its mark; the cells follow on.
        let (mut x, mut cell) = (f32::from(at + 3), at + 3);
        if let Some(name) = name {
            cell = grid.label_at(x, cell, y, name, style, end, 90) + 1;
            x += self.measure.width(name, STATUS_FONT) + 0.7;
        }
        if let Some(needs) = needs {
            let spin = crate::measures::WAIT_SPIN;
            grid.dot_in((x - 0.3, cell), y, spin, theme.attention, bar);
            let said = Style {
                fg: theme.attention,
                ..bar
            };
            grid.label_at(x + 1.2, cell + 2, y, &needs, said, end, 90);
        }
    }
}
