//! The history of the file a window has in front, while its Explorer shows.
use cellix_wire::state::{Change, ObjectId};
use cellix_wire::timeline::{Press, Told};

use super::Link;
use crate::app::App;
use crate::timeline::Timeline;

#[derive(Debug, Default)]
pub struct Follows {
    id: Option<ObjectId>,
    timeline: Timeline,
    moves: u64,
    sent: Option<Told>,
}

impl Follows {
    /// Takes in a finished read.
    pub fn poll(&mut self) -> bool {
        self.timeline.poll()
    }
}

impl Link {
    pub fn timeline_press(
        &mut self,
        app: &mut App,
        id: ObjectId,
        press: Press,
    ) -> Result<(), String> {
        let follows = &mut self.follows;
        match press {
            Press::Show => (follows.id, follows.sent) = (Some(id), None),
            Press::Hide => *follows = Follows::default(),
            Press::Open(hash) if follows.id == Some(id) => {
                if !matches!(self.shows.over(), None | Some(super::Over::Review)) {
                    return Err("Close the page in front first".into());
                }
                return app.state_timeline_open(&follows.timeline, (id, &hash));
            }
            Press::Open(_) => return Err("That list is gone".into()),
            Press::Unknown => return Err("Update the server to do that here".into()),
        }
        Ok(())
    }

    /// Sends the history of the file it follows, where it isn't as last sent.
    pub fn take_timeline(&mut self, app: &App) {
        let follows = &mut self.follows;
        if self.resync {
            follows.sent = None;
            return;
        }
        let Some(id) = follows.id else {
            return;
        };
        app.state_timeline(&mut follows.timeline, Some(id), &mut follows.moves);
        let told = Told {
            id,
            ..follows.timeline.told()
        };
        if follows.sent.as_ref() != Some(&told) {
            follows.sent = Some(told.clone());
            self.programs.pending.push(Change::Timeline(told));
        }
    }

    /// Sends what there is to offer to install, where it isn't as last sent.
    pub fn take_offers(&mut self, app: &App) {
        if self.resync {
            self.offers.clear();
            return;
        }
        if !self.agents {
            return;
        }
        let offers = app.state_offers();
        if offers != self.offers {
            self.offers.clone_from(&offers);
            self.programs.pending.push(Change::Offers(offers));
        }
    }
}
