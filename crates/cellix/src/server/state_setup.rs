//! Project setup is a window's own object. A delayed click can't act on a different
//! proposal, team or confirmation, even when the new control has the same name.
use crate::App;
use cellix_wire::setup::{Gesture, Hit, Menu, MenuRow, Page, Press, Shown};
use cellix_wire::state::{Change, Object, Outcome, SETUP};

#[derive(Debug, Default)]
pub(super) struct SetupLink {
    pub on: bool,
    revision: u64,
    sent: Option<Shown>,
    menu: Option<(Hit, Vec<crate::menu::Item>)>,
    opening: bool,
}

impl SetupLink {
    pub fn shown(&self) -> bool {
        self.sent.is_some()
    }

    fn page(&mut self, shown: Option<Shown>) -> Option<Box<Page>> {
        self.revision += 1;
        if !std::mem::take(&mut self.opening) || shown.is_none() {
            self.menu = None;
        }
        self.sent = shown;
        self.sent.as_ref().map(|shown| {
            Box::new(Page {
                revision: self.revision,
                shown: shown.clone(),
                menu: self.menu.as_ref().map(|(from, items)| Menu {
                    from: from.clone(),
                    rows: items
                        .iter()
                        .map(|item| MenuRow {
                            label: item.label.to_string(),
                            detail: item.detail.as_deref().map(str::to_string),
                            note: item.keys.map(str::to_string),
                            icon: item.icon.map(|(icon, _)| icon),
                            heading: item.heading,
                        })
                        .collect(),
                }),
            })
        })
    }

    pub fn object(&mut self, app: &App) -> Option<Object> {
        if !self.on {
            return None;
        }
        self.page(app.state_setup()).map(Object::Setup)
    }

    pub fn change(&mut self, app: &App) -> Option<Change> {
        if !self.on {
            return None;
        }
        let now = app.state_setup();
        if self.sent == now && !self.opening {
            return None;
        }
        Some(self.page(now).map_or(Change::Gone(SETUP), Change::Setup))
    }

    pub fn act(
        &mut self,
        app: &mut App,
        revision: u64,
        press: Option<Press>,
    ) -> Result<(), (Outcome, String)> {
        if self.sent.is_none() || revision != self.revision || self.sent != app.state_setup() {
            return Err((
                Outcome::Conflict,
                "Project setup changed. Check the page and try again".into(),
            ));
        }
        if let Some(press) = press {
            let picked = if let Gesture::Choose { from, row } = &press.gesture {
                self.menu
                    .as_ref()
                    .filter(|(hit, _)| hit == from)
                    .and_then(|(_, items)| items.get(*row))
                    .and_then(|item| item.action.clone())
            } else {
                None
            };
            if let Some(menu) = app
                .state_setup_press(press, picked)
                .map_err(|why| (Outcome::Rejected, why))?
            {
                self.menu = Some(menu);
                self.opening = true;
            } else {
                self.menu = None;
            }
            Ok(())
        } else {
            app.state_setup_close();
            Ok(())
        }
    }
}
