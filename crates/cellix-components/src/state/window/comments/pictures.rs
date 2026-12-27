//! Picture names are requested only for the open Comments pane. No draft
//! text travels with them. Uploaded names already came from the server.
use super::*;
use cellix_render::{Bitmap, Pixels};
use cellix_wire::comments::{PICTURES_MOST, PICTURES_SINCE, Thumbnail};

#[derive(Debug, Default)]
pub(super) struct Pictures {
    wanted: Vec<String>,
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
        if replica.minor < PICTURES_SINCE || self.over().is_some() {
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
        if self.comments.pictures.wanted == names {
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
