//! The Timeline under a state window's Explorer: the newest commits that changed the file in
//! front.
use cellix_render::{Grid, Rect};
use cellix_wire::state::{Action, ObjectId, SHELL};
use cellix_wire::timeline::{Press, SINCE, Told};

use super::{Hit, Out, Window};
use crate::look::Look;
use crate::state::replica::{Applied, Replica};
use crate::timeline::{self, Hit as Spot};

#[derive(Debug, Default)]
pub(super) struct Timeline {
    epoch: u64,
    follows: Option<ObjectId>,
    told: Told,
    folded: bool,
}

impl Window {
    pub(super) fn take_timeline(&mut self, applied: &Applied) {
        if let Some(told) = &applied.timeline
            && self.timeline.follows == Some(told.id)
        {
            self.timeline.told = told.clone();
        }
    }

    /// Has the history of the file in front followed, while the Explorer shows.
    pub(super) fn watch_timeline(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            return Vec::new();
        }
        if self.timeline.epoch != replica.epoch {
            self.timeline = Timeline {
                epoch: replica.epoch,
                folded: self.timeline.folded,
                ..Default::default()
            };
        }
        let other = self.source.shown
            || self.compass.sidebar
            || self.outline.shown
            || self.agent_context.shown
            || self.todos.shown
            || self.project.shown;
        let want = (self.active()).filter(|id| {
            let tabs = &replica.shell.tabs;
            !other
                && self.layout().tree.is_some()
                && tabs.iter().any(|t| t.id == *id && !t.path.is_empty())
        });
        if want == self.timeline.follows {
            return Vec::new();
        }
        self.timeline.follows = want;
        self.timeline.told = Told::default();
        match want {
            Some(id) => self.act_on(replica, id, Action::Timeline(Press::Show)),
            None => self.act_on(replica, SHELL, Action::Timeline(Press::Hide)),
        }
    }

    /// Draws it at the foot of the sidebar's `area`, and gives back what's left for the tree.
    pub(super) fn draw_timeline(&mut self, grid: &mut Grid, area: Rect, look: Look) -> Rect {
        let Timeline { told, folded, .. } = &self.timeline;
        let (tree, below) = timeline::split(told, *folded, area);
        if let Some(below) = below {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
            let now = now.map_or(0, |since| since.as_secs() as i64);
            let about = (now, look.measure);
            timeline::draw((told, *folded), grid, below, self.hover, about, look.theme);
            for y in below.y..below.bottom() {
                if let Some(spot) = timeline::hit(told, *folded, below, (below.x, y)) {
                    let row = Rect::new(below.x, y, below.w, 1);
                    self.hits.push((row, Hit::Timeline(spot)));
                }
            }
        }
        tree
    }

    pub(super) fn press_timeline(&mut self, replica: &Replica, spot: Spot) -> Vec<Out> {
        let Some(id) = self.timeline.follows else {
            return Vec::new();
        };
        match spot {
            Spot::Fold => {
                self.timeline.folded = !self.timeline.folded;
                Vec::new()
            }
            Spot::More => self.file_history(replica, id),
            Spot::Commit(index) => {
                let Some(commit) = self.timeline.told.commits.get(index) else {
                    return Vec::new();
                };
                let hash = commit.hash.clone();
                self.act_on(replica, id, Action::Timeline(Press::Open(hash)))
            }
        }
    }
}
