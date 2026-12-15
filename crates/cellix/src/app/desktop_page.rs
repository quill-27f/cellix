//! A directly connected Desktop window has one workspace. Its server draws the same
//! All Projects and Notifications pages as Workspaces draws around terminal clients.
use super::*;
use crate::above::{Hit, Layer, Shown, Tab, Tracked};

impl App {
    pub(crate) fn set_compass_visible(&mut self, show: bool) {
        if show && !self.overlay_is_open() && !self.asking() {
            if !self.projects_visible() {
                self.desktop_page(Tab::Projects);
            }
        } else if !show && self.projects_visible() {
            self.view.page = None;
        }
    }

    pub(super) fn projects_visible(&self) -> bool {
        self.view
            .page
            .as_ref()
            .is_some_and(|p| p.tab == Tab::Projects)
    }

    pub(crate) fn desktop_page(&mut self, tab: Tab) {
        if !self.view.desktop || tab == Tab::Workspaces {
            return;
        }
        if self.view.page.as_ref().is_some_and(|p| p.tab == tab) {
            self.view.page = None;
            return;
        }
        let mut layer = Layer::new(tab);
        if tab == Tab::Projects {
            layer.page = crate::compass_view::Page::all(self.compass_looked());
        }
        self.view.page = Some(layer);
    }

    pub(super) fn draw_desktop_page(&self, grid: Option<&mut Grid>) -> (Vec<(Rect, Hit)>, u16) {
        let Some(layer) = &self.view.page else {
            return Default::default();
        };
        let card = self.above_card(0, true);
        let root = self.workspace.root();
        let untracked = (card.tracked == Tracked::No).then(|| root.to_owned());
        let shown = Shown {
            desktop: true,
            cards: &[card],
            rows: &self.inbox_listed(),
            compass: &self.compass,
            here: root,
            back: &root.file_name().unwrap_or_default().to_string_lossy(),
            untracked: untracked.as_slice(),
            now: std::time::Instant::now(),
        };
        let (w, h) = self.size();
        crate::above::draw(
            grid,
            Rect::new(0, 0, w, h.saturating_sub(1)),
            (layer, &shown),
            (self.theme(), self.view.measure.as_ref()),
        )
    }

    fn scroll_desktop_page(&mut self, by: isize) {
        let (_, rows) = self.draw_desktop_page(None);
        let shown = self.size().1.saturating_sub(3);
        if let Some(page) = &mut self.view.page {
            page.scroll(by, (rows, shown));
        }
    }

    pub(super) fn desktop_page_input(&mut self, event: &Event) -> bool {
        if self.view.page.is_none() {
            return false;
        }
        if !self.nothing_over() {
            self.view.page = None;
            return false;
        }
        match event {
            Event::Mouse(m) => {
                if m.y >= self.size().1.saturating_sub(1) {
                    if matches!(m.kind, MouseKind::Left | MouseKind::Middle) {
                        self.view.page = None;
                    }
                    if let Some(page) = &mut self.view.page {
                        page.hover = None;
                    }
                    return false;
                }
                self.view.hover = None;
                self.view.page.as_mut().unwrap().hover = Some((m.x, m.y));
                match m.kind {
                    MouseKind::ScrollUp => self.scroll_desktop_page(-3),
                    MouseKind::ScrollDown => self.scroll_desktop_page(3),
                    MouseKind::Left => {
                        let hit = self
                            .draw_desktop_page(None)
                            .0
                            .into_iter()
                            .rev()
                            .find(|(rect, _)| rect.contains(m.x, m.y))
                            .map(|(_, hit)| hit);
                        if self.view.page.as_ref().unwrap().choosing
                            && !matches!(hit, Some(Hit::Place(_) | Hit::Chooser))
                        {
                            self.view.page.as_mut().unwrap().choosing = false;
                        } else if let Some(hit) = hit {
                            self.desktop_hit(hit);
                        }
                    }
                    _ => {}
                }
            }
            Event::Key(k) => {
                let plain = !k.mods.ctrl && !k.mods.alt;
                let by = self.size().1.saturating_sub(5) as isize;
                match k.key {
                    Key::Esc if self.view.page.as_ref().unwrap().choosing => {
                        self.view.page.as_mut().unwrap().choosing = false
                    }
                    Key::Esc => self.view.page = None,
                    Key::Down if plain => self.scroll_desktop_page(1),
                    Key::Up if plain => self.scroll_desktop_page(-1),
                    Key::PageDown if plain => self.scroll_desktop_page(by),
                    Key::PageUp if plain => self.scroll_desktop_page(-by),
                    _ => match self.command_for(*k) {
                        Some(Command::ShowInbox) => self.desktop_page(Tab::Notifications),
                        Some(Command::CompassAllProjects) => self.desktop_page(Tab::Projects),
                        Some(_) => {
                            self.view.page = None;
                            return false;
                        }
                        None => {}
                    },
                }
            }
            Event::Paste(_) => {}
            _ => return false,
        }
        true
    }

    fn desktop_hit(&mut self, hit: Hit) {
        use crate::compass_view::Hit as Compass;
        let Some(page) = &mut self.view.page else {
            return;
        };
        match hit {
            Hit::Back => self.view.page = None,
            Hit::Compass(Compass::Manage) => page.page.managing = !page.page.managing,
            Hit::Compass(Compass::Open(root, ..)) => {
                self.view.page = None;
                self.open_project_compass(root);
            }
            Hit::Compass(other) => self.use_compass_hit(other),
            Hit::Filter(f) => {
                page.filter = f;
                page.tops[2] = 0;
            }
            Hit::Chooser => page.choosing = !page.choosing,
            Hit::Place(place) => {
                page.place = place;
                page.choosing = false;
                page.tops[2] = 0;
            }
            Hit::ClearFinished => self.inbox.clear_finished(),
            Hit::Attend(i) | Hit::Answer(i, _) | Hit::Dismiss(i) => {
                let Some(row) = self.inbox_listed().into_iter().nth(i) else {
                    return;
                };
                match hit {
                    Hit::Answer(_, allow) => self.answer_from_list(&row.item.key, allow),
                    Hit::Dismiss(_) => self.inbox.dismiss(&row.item.key),
                    _ => {
                        self.view.page = None;
                        if row.item.kind == crate::inbox::Kind::Compass {
                            self.open_project_compass(row.root);
                        } else {
                            self.attend(&row.item.key);
                        }
                    }
                }
            }
            Hit::Settings | Hit::StartAgent => {
                self.view.page = None;
                self.run(if hit == Hit::Settings {
                    Command::OpenSettings
                } else {
                    Command::ListAgents
                });
            }
            _ => {}
        }
    }
}
