//! The status bar's items at its right end, placed by `cellix_components::foot` (#153), which
//! a state window places its own with: here what the frame route's App fills it with.

use super::*;
pub(crate) use cellix_components::foot::EndItems;
#[cfg(test)]
pub(super) use cellix_components::foot::ICON_BEARING;
pub(super) use cellix_components::foot::cells_of;

impl App {
    /// The machine's totals, as this App's own timer read them: the sign stands while memory
    /// is short. Says whether anything on the bar changed (#381).
    pub(crate) fn machine_totals(&mut self, machine: &crate::machine::Machine) -> bool {
        let short = machine.short.then_some(machine.memory_free);
        std::mem::replace(&mut self.memory_short, short) != short
    }

    /// Has the next poll take the made-up totals anew.
    #[cfg(test)]
    pub(crate) fn scene_totals_read_again(&mut self) {
        self.scene_totals_read = false;
    }

    /// The made-up totals `CELLIX_SCENE_MACHINE` names, taken once.
    #[cfg(debug_assertions)]
    pub(super) fn scene_totals(&mut self) -> bool {
        if std::mem::replace(&mut self.scene_totals_read, true) {
            return false;
        }
        let name = std::env::var("CELLIX_SCENE_MACHINE").ok();
        #[cfg(test)]
        let name = self.scene_for_test.clone().or(name);
        let Some(name) = name else {
            return false;
        };
        let last = crate::machine::scene::readings(&name).pop();
        last.is_some_and(|busy| self.machine_totals(&busy.machine))
    }

    /// What the sign says under the pointer. Over SSH it names the machine it speaks of,
    /// which isn't the one the window is on.
    pub(super) fn memory_tip(&self) -> Option<String> {
        let free = self.memory_short?.map(crate::above::machine_page::size);
        let on = match self.view.over_ssh {
            true => format!(" on {}", machine_name()),
            false => String::new(),
        };
        Some(match free {
            Some(free) => format!("Memory short{on}: {free} free"),
            None => format!("Memory short{on}"),
        })
    }

    /// What the bell shows: the count, its colour while something waits, and whether the
    /// inbox shows.
    pub(super) fn bell_shown(&self) -> cellix_components::foot::Bell {
        let rows = self.inbox_listed();
        let count = crate::inbox::count(&rows);
        cellix_components::foot::Bell {
            digits: (count > 0).then(|| count.to_string()),
            lit: crate::inbox::bell_colour(&rows, &self.view.theme),
            showing: self.view.above.get() == Some(crate::above::Tab::Notifications),
        }
    }

    /// What a state window's client tells it of its foot, as this App has it, which the state
    /// route's tests give the window so it shows what the App's frame would (#153).
    #[cfg(test)]
    pub(crate) fn foot_facts(&self) -> cellix_components::state::window::Foot {
        use crate::above::Tab;
        let first = (self.inbox_listed().into_iter().next())
            .map(|row| (row.item.title, row.place, row.here));
        let above = self.view.above.get().map(|tab| match tab {
            Tab::Workspaces => cellix_wire::AboveTab::Workspaces,
            Tab::Projects => cellix_wire::AboveTab::Projects,
            Tab::Notifications => cellix_wire::AboveTab::Notifications,
            Tab::Machine => cellix_wire::AboveTab::Machine,
        });
        cellix_components::state::window::Foot {
            bell: self.bell_shown(),
            first,
            quit: self.quit_button().is_some(),
            framed: !self.view.desktop && !self.view.in_pane,
            desktop: self.view.desktop,
            above,
            bar_row: self.view.bar_row.get(),
        }
    }

    /// The bell's count as drawn, and whether it wears the dot of what needs the person.
    pub(super) fn bell_parts(&self) -> (Option<String>, bool) {
        let bell = self.bell_shown();
        let dotted = bell.dotted(&self.view.theme);
        (bell.digits, dotted)
    }

    /// The items placed, where there are pixels; None on the cell tier.
    pub(crate) fn end_items(&self) -> Option<EndItems> {
        let (digits, dotted) = self.bell_parts();
        let framed = !self.view.desktop && !self.view.in_pane;
        let compass = if !framed || self.compass.tracking.tracked.is_empty() {
            None
        } else {
            self.compass_chip(0.0).map(|(from, to)| to - from)
        };
        let sign = (framed && self.memory_short.is_some())
            .then(|| cellix_components::foot::sign_width(self.view.measure.as_ref()));
        let ends = cellix_components::foot::Ends {
            sign,
            width: self.view.size.0,
            last: self.status_last(),
            quit: self.quit_button().is_some(),
            framed,
            bell: (digits.as_deref(), dotted),
            compass,
        };
        cellix_components::foot::place(self.view.measure.as_ref(), &ends)
    }
}
