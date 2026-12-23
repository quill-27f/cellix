//! The split button's menu (#184, option A). The icon's own press never takes "the next tab":
//! with a split on it undoes it, with a pair remembered it brings the pair back, and the
//! first time it opens the menu. The caret always opens the menu, which lists the open
//! workspaces (a press splits with that one on the right), and once split changes a side,
//! swaps the sides or closes the split.

use super::chrome::{Icon, action, caret, tile};
use super::*;
use egui::{Button, RichText, vec2};

/// What a row of the menu says about its workspace, and whether a press on it can split.
struct Choice {
    index: usize,
    name: String,
    machine: String,
    /// `None` when the workspace is connected; else what it needs first.
    needs: Option<&'static str>,
}

fn popup_id() -> egui::Id {
    egui::Id::NULL.with("split-menu")
}

impl Desktop {
    /// The two open workspaces last split, if both are still open.
    /// Opens the menu, or the chooser for a side, as a press would (scenes).
    #[cfg(all(feature = "visual", unix))]
    pub(super) fn show_split_menu(&mut self, ctx: &Context, side: Option<usize>) {
        self.split_side = side;
        egui::Popup::open_id(ctx, popup_id());
    }

    fn remembered_pair(&self) -> Option<[usize; 2]> {
        let [a, b] = self.last_split.as_ref()?;
        let find = |entry: &Bookmark| self.tabs.iter().position(|t| t.entry.same_target(entry));
        let (a, b) = (find(a)?, find(b)?);
        (a != b).then_some([a, b])
    }

    fn remember_split(&mut self, pair: [usize; 2]) {
        if pair[0] != pair[1] {
            self.last_split = Some(pair.map(|i| self.tabs[i].entry.clone()));
        }
    }

    pub(super) fn set_split(&mut self, pair: [usize; 2]) {
        self.remember_split(pair);
        self.split = Some(pair);
        self.split_side = None;
        if !pair.contains(&self.current) {
            self.select(pair[0]);
        }
    }

    pub(super) fn close_split(&mut self) {
        if let Some(pair) = self.split.take() {
            self.remember_split(pair);
        }
        self.split_side = None;
    }

    /// The icon's press. `true` when there is nothing to undo or bring back, so the menu
    /// should open.
    pub(super) fn split_press(&mut self) -> bool {
        self.tabs[self.current].active().focus_on_entry(true);
        if self.split.is_some() {
            self.close_split();
            return false;
        }
        match self.remembered_pair() {
            Some(pair) => {
                self.set_split(pair);
                false
            }
            None => true,
        }
    }

    /// The press that splits with some other workspace at once, for scenes and tests.
    #[cfg(any(test, all(feature = "visual", unix)))]
    pub(super) fn toggle_split(&mut self) {
        if !self.split_press() {
            return;
        }
        if self.tabs.len() < 2 {
            self.page = Page::Home;
            self.split = Some([self.current, self.current]);
        } else {
            self.set_split([self.current, (self.current + 1) % self.tabs.len()]);
        }
    }

    fn choices(&self) -> Vec<Choice> {
        self.tabs
            .iter()
            .enumerate()
            .map(|(index, tab)| Choice {
                index,
                name: tab.entry.name.clone(),
                machine: self.library.machine_label(&tab.entry).to_owned(),
                needs: (tab.disconnected || !tab.client.live()).then_some("Retry first"),
            })
            .collect()
    }

    /// The split button: the icon and, beside it, the caret that opens the menu.
    pub(super) fn split_button(&mut self, ui: &mut Ui) {
        let on = self.split.is_some();
        let tip = if on {
            "Close split"
        } else if self.remembered_pair().is_some() {
            "Split again with the last pair"
        } else {
            "Split · choose a workspace"
        };
        let id = popup_id();
        let was_open = egui::Popup::is_id_open(ui.ctx(), id);
        if !was_open {
            self.split_side = None;
        }
        let icon = action(ui, Icon::Split, "", tip, on);
        let (rect, caret_response) = tile(ui, vec2(16., 24.), "Split options", was_open);
        caret(
            ui,
            rect.center(),
            if was_open || caret_response.hovered() {
                ui.visuals().text_color()
            } else {
                ui.visuals().weak_text_color()
            },
        );
        let anchor = caret_response.clone();
        if icon.clicked() && self.split_press() {
            egui::Popup::open_id(ui.ctx(), id);
        }
        if caret_response.clicked() {
            egui::Popup::toggle_id(ui.ctx(), id);
        }
        egui::Popup::from_response(&anchor)
            .id(id)
            // Open only as the memory says: the icon, the caret or a scene opens it.
            .open_memory(None)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .layout(egui::Layout::top_down(egui::Align::Min))
            .width(350.)
            // 8 px of air under the toolbar's line, as every list has.
            .gap(8.)
            .show(|ui| {
                ui.set_width(330.);
                self.split_menu(ui);
            });
    }

    fn split_menu(&mut self, ui: &mut Ui) {
        let current = self.current;
        let choices = self.choices();
        let close = |ui: &Ui| egui::Popup::close_id(ui.ctx(), popup_id());
        match (self.visible_split(), self.split_side) {
            (Some(pair), Some(side)) => {
                header(ui, if side == 0 { "Left side" } else { "Right side" });
                let other = pair[1 - side];
                for c in &choices {
                    let here = pair[side] == c.index;
                    let swaps = c.index == other;
                    let detail = if swaps {
                        "on the other side · swaps".to_owned()
                    } else {
                        c.machine.clone()
                    };
                    if row(ui, &c.name, &detail, c.needs, Some(here)) && !here {
                        let mut next = pair;
                        if swaps {
                            next.swap(0, 1);
                        } else {
                            next[side] = c.index;
                        }
                        self.set_split(next);
                        close(ui);
                    }
                }
                ui.separator();
                if row(ui, "Open another…", "", None, Some(false)) {
                    // The side being replaced waits for the picker's choice on the right.
                    self.split = Some([pair[1 - side], pair[1 - side]]);
                    self.split_side = None;
                    self.page = Page::Home;
                    close(ui);
                }
            }
            (Some(pair), None) => {
                header(ui, "Split");
                for (side, label) in [(0, "Change left side…"), (1, "Change right side…")] {
                    let name = &self.tabs[pair[side]].entry.name;
                    if row(ui, label, name, None, None) {
                        self.split_side = Some(side);
                    }
                }
                if row(ui, "Swap sides", "", None, None) {
                    self.set_split([pair[1], pair[0]]);
                    close(ui);
                }
                if row(ui, "Close split", "", None, None) {
                    self.close_split();
                    close(ui);
                }
            }
            (None, _) => {
                header(ui, &format!("Beside {}", self.tabs[current].entry.name));
                let others: Vec<&Choice> = choices.iter().filter(|c| c.index != current).collect();
                if others.is_empty() {
                    ui.add_enabled(
                        false,
                        Button::new("No other workspace is open").frame(false),
                    );
                }
                for c in others {
                    if row(ui, &c.name, &c.machine, c.needs, None) && c.needs.is_none() {
                        self.set_split([current, c.index]);
                        close(ui);
                    }
                }
                ui.separator();
                if row(ui, "Open another…", "", None, None) {
                    self.split = Some([current, current]);
                    self.page = Page::Home;
                    close(ui);
                }
            }
        }
    }

    /// The pair shown now: two different open workspaces, one of them the current one.
    pub(super) fn visible_split(&self) -> Option<[usize; 2]> {
        self.split
            .filter(|pair| pair[0] != pair[1] && pair.contains(&self.current) && !self.focus)
    }
}

fn header(ui: &mut Ui, words: &str) {
    ui.add_space(2.);
    // Starts where the rows' words start.
    ui.horizontal(|ui| {
        ui.add_space(8.);
        ui.label(RichText::new(words).size(12.).weak());
    });
    ui.add_space(2.);
}

/// One line of the menu: a name, what it says beside it, and, for a workspace that can't be
/// chosen yet, what it needs first. `true` when pressed.
fn row(ui: &mut Ui, name: &str, detail: &str, needs: Option<&str>, checked: Option<bool>) -> bool {
    let gutter = checked.is_some();
    // A chooser keeps a gutter for the check, so every name starts at one place.
    let gutter = if gutter { 28. } else { 0. };
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.), egui::Sense::click());
    let enabled = needs.is_none();
    if enabled && response.hovered() {
        ui.painter()
            .rect_filled(rect, 5., ui.visuals().text_color().gamma_multiply(0.08));
    }
    let ink = if enabled {
        ui.visuals().text_color()
    } else {
        ui.visuals().weak_text_color().gamma_multiply(0.75)
    };
    if checked == Some(true) {
        ui.painter().text(
            rect.left_center() + vec2(8., 0.),
            egui::Align2::LEFT_CENTER,
            "✓",
            egui::FontId::proportional(13.),
            ui.visuals().text_color(),
        );
    }
    let font = egui::FontId::proportional(13.);
    let name_rect = ui.painter().text(
        rect.left_center() + vec2(8. + gutter, 0.),
        egui::Align2::LEFT_CENTER,
        name,
        font.clone(),
        ink,
    );
    if !detail.is_empty() {
        ui.painter().text(
            name_rect.right_center() + vec2(10., 0.),
            egui::Align2::LEFT_CENTER,
            detail,
            egui::FontId::proportional(12.),
            ui.visuals().weak_text_color(),
        );
    }
    if let Some(needs) = needs {
        ui.painter().text(
            rect.right_center() - vec2(8., 0.),
            egui::Align2::RIGHT_CENTER,
            needs,
            egui::FontId::proportional(12.),
            ui.visuals().weak_text_color(),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, name));
    response
        .on_hover_cursor(if enabled {
            egui::CursorIcon::PointingHand
        } else {
            egui::CursorIcon::Default
        })
        .clicked()
}

#[cfg(all(test, unix))]
fn two_shells() -> (tempfile::TempDir, Context, Desktop) {
    use recovery::Profile;
    let root = tempfile::tempdir().unwrap();
    let ctx = Context::default();
    let mut app = Desktop::load(root.path().join("settings.json"), &ctx).unwrap();
    for name in ["first", "second", "third"] {
        let path = root.path().join(name);
        std::fs::create_dir(&path).unwrap();
        let entry = Bookmark {
            name: name.into(),
            space: "Personal".into(),
            kind: Kind::Shell,
            directory: path.display().to_string(),
            ..Default::default()
        };
        let client = Terminal::new(
            Profile::Shell {
                executable: "/bin/sh".into(),
                directory: path,
            },
            None,
        );
        app.tabs.push(Tab {
            entry,
            client,
            shell: None,
            in_shell: false,
            shell_focus: false,
            disconnected: false,
        });
    }
    app.select(0);
    (root, ctx, app)
}

#[cfg(unix)]
#[test]
fn the_split_icons_press_opens_the_menu_first_then_undoes_and_brings_back_the_pair() {
    let (_root, _ctx, mut app) = two_shells();
    // Nothing split and nothing remembered: the press asks for the menu, it never takes the
    // next tab.
    assert!(app.split_press());
    assert!(app.split.is_none());
    // A choice in the menu splits with that workspace on the right.
    app.set_split([0, 2]);
    assert_eq!(app.split, Some([0, 2]));
    // A press with a split on undoes it, and remembers the pair.
    assert!(!app.split_press());
    assert!(app.split.is_none());
    // The next press brings the same pair back, with no menu.
    assert!(!app.split_press());
    assert_eq!(app.split, Some([0, 2]));
}

#[cfg(unix)]
#[test]
fn a_remembered_pair_follows_its_workspaces_not_their_places_and_is_lost_when_one_closes() {
    let (_root, _ctx, mut app) = two_shells();
    app.set_split([1, 2]);
    app.close_split();
    // The first tab goes: the others move up one place, the pair is still the same two.
    app.tabs.remove(0);
    app.current = 0;
    assert_eq!(app.remembered_pair(), Some([0, 1]));
    // One of the pair closes: there is no pair to bring back, so the press asks for the menu.
    app.tabs.remove(1);
    assert!(app.remembered_pair().is_none());
    assert!(app.split_press());
}

#[cfg(unix)]
#[test]
fn changing_a_side_to_the_workspace_on_the_other_side_swaps_them() {
    let (_root, _ctx, mut app) = two_shells();
    app.set_split([0, 1]);
    // What the chooser does for "change the right side" to the workspace on the left.
    let pair = app.split.unwrap();
    let mut next = pair;
    let other = pair[0];
    if other == 0 {
        next.swap(0, 1);
    }
    app.set_split(next);
    assert_eq!(app.split, Some([1, 0]));
    assert_eq!(app.visible_split(), Some([1, 0]));
}

/// The menu is drawn only after the icon's press or the caret opens it: a window that has only
/// been painted shows no menu over its toolbar, and the open menu lists the other workspaces.
#[cfg(unix)]
#[test]
fn the_menu_is_closed_until_it_is_opened_and_then_lists_the_other_workspaces() {
    let (_root, ctx, mut app) = two_shells();
    let words = |app: &mut Desktop| -> Vec<String> {
        crate::tests::painted(app, &ctx, vec![])
            .into_iter()
            .map(|(text, _)| text)
            .collect()
    };
    for _ in 0..3 {
        let shown = words(&mut app);
        assert!(
            !shown
                .iter()
                .any(|w| w.starts_with("Beside") || w == "Open another…"),
            "a menu nobody opened is drawn: {shown:?}"
        );
    }
    egui::Popup::open_id(&ctx, popup_id());
    // An area is sized on its first frame and drawn from the next.
    words(&mut app);
    let shown = words(&mut app);
    assert!(shown.iter().any(|w| w == "Beside first"), "{shown:?}");
    assert!(shown.iter().any(|w| w == "second") && shown.iter().any(|w| w == "third"));
    assert!(shown.iter().any(|w| w == "Open another…"), "{shown:?}");
    egui::Popup::close_id(&ctx, popup_id());
    words(&mut app);
    let shown = words(&mut app);
    assert!(!shown.iter().any(|w| w.starts_with("Beside")), "{shown:?}");
}
