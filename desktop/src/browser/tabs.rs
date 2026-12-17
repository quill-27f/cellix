//! Tabs own the native pages. A workspace owns the SSH forwards, visibility
//! and the right to drive. Closing and hiding are separate operations.
use super::{Browser, Page};
use cellix_wire::WireCommand;
use egui::{Context, Key, Modifiers};

impl std::ops::Deref for Browser {
    type Target = Page;

    fn deref(&self) -> &Page {
        &self.page
    }
}

impl std::ops::DerefMut for Browser {
    fn deref_mut(&mut self) -> &mut Page {
        &mut self.page
    }
}

impl Browser {
    pub(super) fn pages(&self) -> impl Iterator<Item = &Page> {
        self.others[..self.index]
            .iter()
            .chain(std::iter::once(&self.page))
            .chain(&self.others[self.index..])
    }

    fn leave_tab(&mut self) {
        self.interrupt("The person left the tab");
        self.editing = false;
        self.focus_address = false;
        if let Some(ssh) = self.ssh.as_mut() {
            ssh.cancel();
        }
        if let Some(web) = &self.web {
            web.act("unfocus", "");
        }
    }

    pub(super) fn select(&mut self, index: usize) {
        if index == self.index || index > self.others.len() {
            return;
        }
        self.leave_tab();
        let old = std::mem::take(&mut self.page);
        self.others.insert(self.index, old);
        self.page = self.others.remove(index);
        self.index = index;
    }

    pub(super) fn new_tab(&mut self) {
        self.leave_tab();
        if self.id != 0 {
            self.others
                .insert(self.index, std::mem::take(&mut self.page));
            self.index += 1;
        }
        self.serial += 1;
        self.id = self.serial;
        self.actions = self.profile.is_empty() && super::market::installed();
        self.open = true;
        self.focus_address = true;
    }

    pub(super) fn open_actions_tab(&mut self) {
        if !self.profile.is_empty() {
            return;
        }
        let target = super::address(&self.url);
        self.new_tab();
        self.actions = true;
        if let Some(target) = target {
            self.focus_address = false;
            self.address.clone_from(&target);
            self.requested = Some(target);
        }
    }

    pub(super) fn close_tab(&mut self, index: usize, out: &mut Vec<WireCommand>) {
        if index > self.others.len() {
            return;
        }
        self.checkpoint_tab(index);
        if index != self.index {
            let before = index < self.index;
            self.others.remove(if before { index } else { index - 1 });
            if before {
                self.index -= 1;
            }
            return;
        }
        self.leave_tab();
        if !self.others.is_empty() {
            self.index = index.min(self.others.len() - 1);
            self.page = self.others.remove(self.index);
            return;
        }
        self.page = Page::default();
        self.open = false;
        self.expanded = false;
        self.options = false;
        self.taken = false;
        if let Some(ssh) = &mut self.ssh {
            ssh.close();
        }
        out.push(WireCommand::BrowserTaken(false));
    }

    pub(super) fn toggle(&mut self) {
        if self.open {
            self.leave_tab();
            self.open = false;
        } else if self.id == 0 {
            self.new_tab();
        } else {
            self.open = true;
        }
    }

    pub(crate) fn shortcuts(&mut self, ctx: &Context) -> bool {
        let key = |m, k| ctx.input_mut(|i| i.consume_key(m, k));
        if key(Modifiers::COMMAND | Modifiers::SHIFT, Key::B) {
            self.toggle();
            return true;
        }
        if !self.open {
            return false;
        }
        if key(Modifiers::COMMAND, Key::L) {
            self.focus_address = true;
        } else if key(Modifiers::COMMAND, Key::T) {
            self.new_tab();
        } else if self.editing && key(Modifiers::COMMAND, Key::W) {
            self.closing = true;
        } else if self.editing && key(Modifiers::COMMAND, Key::F) {
            self.start_find();
        } else if key(Modifiers::CTRL | Modifiers::SHIFT, Key::Tab) {
            self.select((self.index + self.others.len()) % (self.others.len() + 1));
        } else if key(Modifiers::CTRL, Key::Tab) {
            self.select((self.index + 1) % (self.others.len() + 1));
        } else {
            return false;
        }
        true
    }

    pub(super) fn start_find(&mut self) {
        self.finding = true;
        self.focus_find = true;
        self.focus_address = false;
        if let Some(web) = &self.web {
            web.act("unfocus", "");
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use egui::{Event, RawInput};
    pub(crate) fn check_action_tabs() {
        let mut browser = Browser::default();
        browser.new_tab();
        let first = browser.id;
        browser.url = "https://orchard.example/harvest".into();
        browser.comment = "Keep the original draft".into();
        browser.open_actions_tab();
        assert_ne!(browser.id, first);
        assert!(browser.actions);
        assert_eq!(
            browser.requested.as_deref(),
            Some("https://orchard.example/harvest")
        );
        assert!(browser.comment.is_empty());
        browser.select(0);
        assert_eq!(browser.id, first);
        assert_eq!(browser.comment, "Keep the original draft");
        assert!(!browser.actions);
        browser.profile = "guest".into();
        browser.open_actions_tab();
        assert_eq!(browser.id, first);
        browser.new_tab();
        assert!(!browser.actions);
    }

    pub(crate) fn check_shortcuts() {
        let context = Context::default();
        let mut b = Browser::default();
        let press = |b: &mut Browser, key, modifiers| {
            let input = RawInput {
                events: vec![
                    Event::ModifiersChanged(modifiers),
                    Event::Key {
                        key,
                        modifiers,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                    },
                ],
                ..Default::default()
            };
            let mut used = false;
            let mut output = context.run_ui(input, |ui| {
                used |= b.shortcuts(ui.ctx());
            });
            output.textures_delta.clear();
            assert!(used);
        };
        let toggle = Modifiers::COMMAND | Modifiers::SHIFT;
        press(&mut b, Key::B, toggle);
        assert!(b.open && b.focus_address);
        b.address = "localhost:3000".into();
        b.go();
        let first = b.id;
        press(&mut b, Key::T, Modifiers::COMMAND);
        assert!(b.open && b.focus_address && b.address.is_empty());
        let second = b.id;
        assert_ne!(first, second);
        press(&mut b, Key::B, toggle);
        assert!(!b.open);
        press(&mut b, Key::B, toggle);
        assert_eq!(b.id, second);
        press(&mut b, Key::Tab, Modifiers::CTRL);
        assert_eq!(b.id, first);
        assert_eq!(b.requested.as_deref(), Some("http://localhost:3000/"));
        press(&mut b, Key::Tab, Modifiers::CTRL | Modifiers::SHIFT);
        assert_eq!(b.id, second);
    }
}
