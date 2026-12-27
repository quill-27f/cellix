//! Picture names are requested only for the open Comments pane. No draft
//! text travels with them. Uploaded names already came from the server.
use super::*;
use cellix_render::{Bitmap, Pixels};
use cellix_wire::comments::{PICTURES_MOST, PICTURES_SINCE, Thumbnail};

#[derive(Debug, Default)]
pub(super) struct Pictures {
    wanted: Vec<String>,
    restore: bool,
    attached: Vec<String>,
    looked: Option<(u64, Option<String>, Option<&'static str>, bool)>,
    shown: Vec<Thumbnail>,
    cards: threads::Pictures,
}

impl Pictures {
    pub(super) fn attached(&mut self, names: &[String]) {
        for name in names.iter().rev() {
            self.attached.retain(|n| n != name);
            self.attached.insert(0, name.clone());
            self.attached.truncate(PICTURES_MOST);
        }
        self.looked = None;
    }

    pub(super) fn clear_draft(&mut self) {
        self.attached.clear();
        self.looked = None;
    }

    pub(super) fn take(&mut self, shown: &Shown) {
        if self.shown == shown.pictures {
            return;
        }
        self.shown.clone_from(&shown.pictures);
        self.cards = shown
            .pictures
            .iter()
            .map(|p| {
                let bitmap = Bitmap {
                    id: p.bitmap,
                    width: 0,
                    height: 0,
                    kind: Pixels::Rgba,
                    pixels: Default::default(),
                };
                (
                    p.name.clone(),
                    crate::markdown::Figure {
                        bitmap,
                        width: p.width as f32 / 64.,
                        height: p.height as f32 / 64.,
                        baseline: 0.,
                    },
                )
            })
            .collect();
    }

    pub(super) fn for_cards(&self, measure: &dyn Measure) -> Option<&threads::Pictures> {
        (!self.cards.is_empty() && !measure.in_cells()).then_some(&self.cards)
    }
}

impl Window {
    pub(crate) fn watch_comment_pictures(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < PICTURES_SINCE
            || self.over().is_some()
            || self.comments.inspecting.is_some()
        {
            return Vec::new();
        }
        let Some(shown) = replica.comments.as_ref() else {
            return Vec::new();
        };
        let mut names = Vec::new();
        if self.side.shows(Panel::Comments) && self.layout().side.is_some() {
            let file = path(self, replica);
            let key = (
                shown.revision,
                file,
                self.comments.kind,
                self.comments.resolved,
            );
            let part = &mut self.comments.pictures;
            if part.looked.as_ref() == Some(&key) {
                return Vec::new();
            }
            names.clone_from(&part.attached);
            for t in shown.threads.iter().map(|c| &c.thread) {
                if names.len() >= PICTURES_MOST {
                    break;
                }
                if (t.resolved && !self.comments.resolved)
                    || self.comments.kind.is_some_and(|k| k != t.kind)
                    || (!output(t)
                        && key
                            .1
                            .as_ref()
                            .map_or_else(|| shown.closed.contains(&t.id), |f| t.file != *f))
                {
                    continue;
                }
                let own = threads::picture_spans(&t.text)
                    .into_iter()
                    .map(|(start, end)| t.text[start..end].to_owned());
                for name in own.chain(t.replies.iter().flat_map(threads::pictures_named)) {
                    if name.len() <= 2048 && !names.contains(&name) {
                        names.push(name);
                    }
                    if names.len() >= PICTURES_MOST {
                        break;
                    }
                }
            }
            part.looked = Some(key);
        } else {
            self.comments.pictures.looked = None;
        }
        if !std::mem::take(&mut self.comments.pictures.restore)
            && self.comments.pictures.wanted == names
        {
            return Vec::new();
        }
        self.comments.pictures.wanted = names.clone();
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            shown.revision,
            cellix_wire::state::Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Pictures(names),
            },
        )]
    }
}

impl Window {
    pub(super) fn inspect_picture(
        &mut self,
        replica: &Replica,
        shown: &Shown,
        name: String,
    ) -> Vec<Out> {
        if replica.minor < cellix_wire::comments::INSPECT_SINCE || name.len() > 2048 {
            self.said = Some("This picture cannot be opened here".into());
            return Vec::new();
        }
        self.comments.inspecting = Some(name.clone());
        self.comments.close_picture = None;
        self.serial += 1;
        vec![self.send(
            cellix_wire::state::COMMENTS,
            shown.revision,
            cellix_wire::state::Action::Comment {
                thread: 0,
                press: cellix_wire::comments::Press::Inspect(name),
            },
        )]
    }

    pub(crate) fn over_close_picture(&self, x: u16, y: u16) -> bool {
        self.comments
            .close_picture
            .is_some_and(|rect| rect.contains(x, y))
    }

    pub(crate) fn inspect_input(&mut self, replica: &Replica, input: &Input) -> Vec<Out> {
        let close = match input {
            Input::Key { key: Key::Esc, .. } => true,
            Input::Mouse {
                kind: MouseKind::Left,
                x,
                y,
                ..
            } => self.over_close_picture(*x as u16, *y as u16),
            _ => false,
        };
        if !close {
            return Vec::new();
        }
        self.comments.inspecting = None;
        self.comments.close_picture = None;
        self.comments.pictures.restore = true;
        self.comments.pictures.looked = None;
        self.watch_comment_pictures(replica)
    }

    pub(crate) fn draw_inspection(
        &mut self,
        replica: &Replica,
        grid: &mut Grid,
        measure: &dyn Measure,
    ) {
        use cellix_render::{Bounds, Paint};
        use cellix_wire::comments::Inspection;
        let (w, h) = self.size;
        let theme = self.theme;
        self.comments.close_picture = None;
        let Some(name) = self.comments.inspecting.as_ref() else {
            return;
        };
        if w < 2 || h < 2 {
            return;
        }
        let label = if w >= 36 { "Close   Esc" } else { "Close" };
        let cells = crate::measures::button_cells(label, measure);
        let width = crate::measures::button_width(label, measure);
        let y = if h >= 8 { 1 } else { 0 };
        let at = w.saturating_sub(width + 2);
        if w >= width + 2 {
            let rect = Rect::new(at, y, width, 1);
            let mut fill = theme.quiet_button(theme.text.bg);
            if self.hover.is_some_and(|(x, y)| rect.contains(x, y)) {
                fill = theme.quiet_button(fill);
            }
            grid.button(at, y, &cells, label, fill, theme.text);
            self.comments.close_picture = Some(rect);
        }
        let limit = at.saturating_sub(2);
        if limit > 2 {
            grid.put_str(2, y, name, theme.text, limit);
        }
        let mut status = String::from("Loading picture…");
        let mut figure = None;
        if let Some(shown) = replica.comments.as_ref() {
            match &shown.inspection {
                Inspection::Missing(n) if n == name => {
                    status = "Picture unavailable in this project".into()
                }
                Inspection::File { name: n, bytes } if n == name => {
                    figure = shown.pictures.iter().find(|f| f.name == *name);
                    status = format!("{bytes} bytes");
                    if measure.in_cells() {
                        status.push_str(" · Images need a graphical terminal");
                    } else if figure.is_none() {
                        status.push_str(" · Cannot display this picture");
                    }
                }
                _ => {}
            }
        }
        if w > 4 {
            // The workspace switcher owns the bottom row on a wide terminal.
            grid.put_str(2, y + 1, &status, theme.text, w - 2);
        }
        if measure.in_cells() || h < 7 || w <= 4 {
            return;
        }
        let Some(p) = figure.filter(|p| p.width > 0 && p.height > 0) else {
            return;
        };
        let (wide, tall) = (p.width as f32 / 64., p.height as f32 / 64.);
        let scale = (f32::from(w - 4) / wide).min(f32::from(h - 6) / tall);
        let (wide, tall) = (wide * scale, tall * scale);
        let bounds = Bounds::cells(
            (f32::from(w) - wide) / 2.,
            4. + (f32::from(h - 6) - tall) / 2.,
            wide,
            tall,
        );
        grid.paint.push(Paint::Image {
            bounds,
            clip: bounds,
            bitmap: Bitmap {
                id: p.bitmap,
                width: 0,
                height: 0,
                kind: Pixels::Rgba,
                pixels: Default::default(),
            },
            color: theme.text.fg,
        });
    }
}
