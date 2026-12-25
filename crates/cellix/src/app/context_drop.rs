//! What reaches an agent's input from the app around it: a file dragged from the Explorer
//! onto an agent's tab or its screen is given to it as context, as `@path`, and the messages
//! sent while it works show as chips over its screen until it takes them up.

use super::*;

/// A press on a file in the Explorer, which may be dragged to an agent.
#[derive(Clone, Debug)]
pub(super) struct FileDrag {
    pub path: PathBuf,
    /// The pointer has left the Explorer.
    pub moved: bool,
}

impl App {
    /// The session a pointer at (`x`, `y`) would give a dragged file to: an agent's tab, or the
    /// screen of the agent in front.
    pub(super) fn context_target(&self, x: u16, y: u16) -> Option<usize> {
        let area = self.dock_area().filter(|_| self.dock.open)?;
        let index = if y == area.y {
            match self.dock.hit(self.title_of(area), x) {
                Some(crate::dock::TabHit::Tab(index)) => index,
                _ => return None,
            }
        } else if self.dock.showing(Front::Session)
            && self
                .dock_screen()
                .is_some_and(|screen| screen.contains(x, y))
        {
            self.dock.active?
        } else {
            return None;
        };
        self.dock
            .sessions
            .get(index)
            .filter(|s| s.agent())
            .map(|_| index)
    }

    /// What is typed to give an agent `path`: `@path` from the project, or the whole path
    /// from outside it, quoted if it holds a space.
    fn context_words(&self, path: &Path) -> String {
        let shown = match path.strip_prefix(self.workspace.root()) {
            Ok(inside) => format!("@{}", inside.display()),
            Err(_) => path.display().to_string(),
        };
        if shown.contains(' ') {
            format!("@\"{}\" ", shown.trim_start_matches('@'))
        } else {
            format!("{shown} ")
        }
    }

    /// A file's name wasn't given to `program`, which would have had part of it as keys
    /// (`Session::paste_names`).
    pub(super) fn say_name_untyped(&mut self, program: &str) {
        self.say(format!(
            "Not given to {program}: its name has a line break or a control character"
        ));
    }

    /// Follows a file dragged from the Explorer, and lets it go on an agent. Says whether the
    /// event was this drag's: a press that never left the Explorer is its click's alone.
    pub(super) fn drag_file(&mut self, mouse: MouseEvent) -> bool {
        let Some(mut drag) = self.view.file_drag.take() else {
            return false;
        };
        let name = drag
            .path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let in_sidebar = self
            .sidebar_area()
            .is_some_and(|area| area.contains(mouse.x, mouse.y));
        if mouse.kind == MouseKind::Drag {
            drag.moved |= !in_sidebar;
            if drag.moved {
                match self.context_target(mouse.x, mouse.y) {
                    Some(index) => {
                        let agent = self.dock.sessions[index].name.clone();
                        self.say(format!("Drop to give {name} to {agent} as context"));
                    }
                    None => self.say(format!(
                        "Drag {name} onto an agent's tab to give it as context"
                    )),
                }
            }
            let moved = drag.moved;
            self.view.file_drag = Some(drag);
            return moved;
        }
        // Let go.
        if !drag.moved {
            return false;
        }
        match self.context_target(mouse.x, mouse.y) {
            Some(index) => {
                let words = self.context_words(&drag.path);
                let agent = self.dock.sessions[index].name.clone();
                if !self.dock.sessions[index].paste_names(&words) {
                    self.say_name_untyped(&agent);
                    return true;
                }
                self.dock.active = Some(index);
                self.say(format!("Gave {name} to {agent} as context"));
            }
            None => self.say(format!(
                "{name} wasn't given to an agent: drop it on an agent's tab"
            )),
        }
        true
    }

    /// Chips over the top of an agent's screen for what it has been sent while it works. They
    /// say the message is waiting; the agent takes each up when its turn ends.
    pub(super) fn draw_queued(
        &self,
        grid: &mut Grid,
        screen: Rect,
        session: &crate::dock::Session,
    ) {
        let queued = session.queued();
        if queued.is_empty() || screen.w < 12 {
            return;
        }
        let theme = &self.view.theme;
        let font = Font {
            size: 90,
            ..Font::default()
        };
        let quiet = Style {
            fg: theme.gutter.fg,
            ..theme.sidebar
        };
        let y = screen.y;
        let end = screen.right().saturating_sub(1);
        grid.fill(Rect::new(screen.x, y, screen.w, 1), theme.sidebar);
        let mut x = f32::from(screen.x) + 1.0;
        grid.label_at(x, x as u16, y, "Queued", quiet, end, 90);
        x += self.view.measure.width("Queued", font) + 1.5;
        for message in queued {
            let text: String = if message.chars().count() > 28 {
                format!("{}…", message.chars().take(27).collect::<String>())
            } else {
                message.clone()
            };
            let wide = self.view.measure.width(&text, font) + 1.4;
            if x + wide > f32::from(end) {
                break;
            }
            let chip = Bounds::cells(x, f32::from(y) + 0.08, wide, 0.84);
            grid.panel(chip, 18, Some(theme.row_hover), None);
            let style = Style {
                fg: theme.text.fg,
                ..theme.sidebar
            };
            grid.label_at(x + 0.7, (x + 0.7) as u16, y, &text, style, end, 90);
            x += wide + 0.6;
        }
    }
}
