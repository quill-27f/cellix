//! View: Larger Interface, Smaller Interface and Reset Interface Size are the whole of
//! Cellix's, Settings' Interface size, kept machine-wide.
//!
//! View: Zoom In, Zoom Out and Reset Zoom, Ctrl+= and Ctrl+0 and Ctrl with the wheel: the
//! file in front set larger or smaller, in its own tab, as a browser zooms a page. The size
//! is kept with the tab in the workspace's session, not machine-wide, since it's about the
//! one file.

use super::*;
use crate::zoom;

impl App {
    /// Sets everything Cellix draws to `size` per cent of the default size, saves it for
    /// the machine, and hands it to the terminal loop to lay out again. Returns what to say
    /// if saving failed.
    pub(super) fn set_interface_size(&mut self, size: u16) -> String {
        if self.view.desktop {
            self.view.open_settings = true;
            return "Choose Interface size in Desktop Settings".into();
        }
        let size = crate::settings::interface_size_percent(Some(size));
        self.settings.interface_size = Some(size);
        self.view.interface_size_change = Some(size);
        self.store_setting("interface_size", size.into())
    }

    /// A step larger or smaller, or back to the default size, from the palette.
    pub(super) fn step_interface_size(&mut self, command: Command) {
        let now = crate::settings::interface_size_percent(self.settings.interface_size);
        let next = match command {
            Command::ResetInterfaceSize => (now != 100).then_some(100),
            _ => crate::settings::interface_size_step(now, command == Command::LargerInterface),
        };
        let Some(next) = next else {
            let said = match command {
                Command::LargerInterface => format!("{now}% is the largest Cellix is drawn"),
                Command::SmallerInterface => format!("{now}% is the smallest Cellix is drawn"),
                _ => "Interface size is 100%".to_string(),
            };
            self.say(said);
            return;
        };
        let failed = self.set_interface_size(next);
        let said = if !failed.is_empty() {
            failed
        } else if next == 100 {
            "Interface size is 100% again".to_string()
        } else {
            format!("Interface size {next}%: Settings, Appearance has it too")
        };
        self.say(said);
    }

    /// Zooms the file in front in or out a step, or back to its own size.
    pub(super) fn zoom(&mut self, command: Command) {
        if matches!(self.client().command(command), Support::Unavailable(_)) {
            // Letters on cells are the terminal's, at the size it sets.
            self.say(match command {
                Command::ZoomOut => "Use the terminal's own zoom. Press Cmd or Ctrl with -",
                Command::ResetZoom => "Use the terminal's own zoom. Press Cmd or Ctrl with 0",
                _ => ON_CELLS,
            });
            return;
        }
        let Some(editor) = self.editor_mut().filter(|e| e.pdf.is_none()) else {
            if self.dock.open {
                let current = self.view.program_zoom;
                self.view.program_zoom = if command == Command::ResetZoom {
                    zoom::NORMAL
                } else {
                    zoom::step(current, command == Command::ZoomIn, 200).unwrap_or(current)
                };
                self.fit_dock();
            }
            return;
        };
        let shown = editor.zoom_shown();
        let most = editor.zoom_most();
        let next = match command {
            Command::ResetZoom => (shown != zoom::NORMAL || editor.zoom_asked() != zoom::NORMAL)
                .then_some(zoom::NORMAL),
            _ => zoom::step(shown, command == Command::ZoomIn, most),
        };
        let Some(next) = next else {
            let said = match command {
                Command::ZoomIn => too_large(most),
                Command::ZoomOut => format!("{shown}% is the smallest. Ctrl+0 resets the zoom"),
                _ => "The file is at its own size".to_string(),
            };
            self.say(said);
            return;
        };
        self.set_tab_zoom(next);
    }

    /// Sets the file in front at `size`, chosen from the bar's menu: as far as its rows hold
    /// words, and saying why not where they don't, as a press past that does.
    pub(super) fn zoom_to(&mut self, size: u16) {
        if self.view.measure.in_cells() {
            self.say(ON_CELLS);
            return;
        }
        let Some(editor) = self.editor_mut().filter(|e| e.pdf.is_none()) else {
            return;
        };
        let most = editor.zoom_most();
        if size > most {
            self.say(too_large(most));
            return;
        }
        self.set_tab_zoom(size);
    }

    /// Sets the tab in front at `size` and says how to undo it.
    fn set_tab_zoom(&mut self, size: u16) {
        let area = self.focused_area();
        let Some(editor) = self.editor_mut() else {
            return;
        };
        editor.set_zoom(area, size);
        self.fit_dock();
        // The bar says the size beside the caret's place; this says how to undo it.
        let said = if size == zoom::NORMAL {
            "The file is at its own size again"
        } else {
            "Ctrl+0 resets the zoom"
        };
        self.say(said);
    }

    /// The sizes the tab in front can take, in a menu over the bar's "Zoom 125%": Reset to
    /// 100% first, then every step, the one shown marked with a check in its own column, as
    /// the Comments pane's order is, and those larger than its rows hold greyed, with why.
    pub(super) fn show_zoom_menu(&mut self) {
        let Some((at, _)) = self.status_zoom() else {
            return;
        };
        let Some(editor) = self.editors.get(self.active()).filter(|e| e.pdf.is_none()) else {
            return;
        };
        let (shown, most) = (editor.zoom_shown(), editor.zoom_most());
        let asked = editor.zoom_asked();
        let colour = self.view.theme.text.fg;
        // Reset with its key at its end, as a menu row that runs a command has.
        let reset = MenuItem {
            keys: crate::palette::keys_of(Command::ResetZoom),
            ..MenuItem::new(RESET, MenuAction::Zoom(zoom::NORMAL))
        };
        let mut items = vec![reset.when(shown != zoom::NORMAL || asked != zoom::NORMAL)];
        for (index, step) in zoom::STEPS.into_iter().enumerate() {
            let mut item = MenuItem::new(format!("{step}%"), MenuAction::Zoom(step));
            if step == shown {
                item = item.icon(Icon::Check, colour);
            }
            // Greyed past what the rows hold, the first of them saying why and where to
            // look: on each, the same words three times over named nothing to do.
            if step > most {
                if step == zoom::STEPS.into_iter().find(|s| *s > most).unwrap_or(step) {
                    item = item.note(TOO_LARGE);
                }
                item = item.when(false);
            }
            items.push(if index == 0 { item.after_rule() } else { item });
        }
        // Over the bar, its panel on the left edge of the words' chip and clear of the
        // sheets' line over the bar, and the words lit while it's open.
        let row = self.view.size.1.saturating_sub(1);
        let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
        let start = self
            .view
            .status_zoom
            .get()
            .map_or(f32::from(at), |(start, _)| start);
        let left = (start - STATUS_PAD - PERCENT_BEARING).max(0.0);
        let mut menu = Menu::new(
            (left.floor() as u16, row),
            items,
            &*self.view.measure,
            screen,
        );
        menu.over(left, &*self.view.measure, screen);
        let by = measures::clear_of_lines(&self.sheet_lines(), menu.edges(), &*self.view.measure);
        if by != 0 {
            menu.move_along(by, &*self.view.measure, screen);
        }
        menu.from = Some((at, row));
        self.view.overlay = Overlay::Menu(menu);
    }
}

/// The first row of the bar's zoom menu.
pub(super) const RESET: &str = "Reset to 100%";
/// What the first step larger than the rows hold says at its end, greyed: why, and where
/// Row height is.
pub(super) const TOO_LARGE: &str = "needs taller rows: Settings";
/// What zooming says on the cell tier, where the terminal's own zoom sizes the letters.
const ON_CELLS: &str = "Use the terminal's own zoom. Press Cmd or Ctrl with +";

/// What a press or a pick past the largest these rows hold says, and where there's room.
fn too_large(most: u16) -> String {
    if most <= zoom::NORMAL {
        "Words can't be set larger on rows the terminal's height: Settings, Appearance, Row \
         height: Airy gives them room"
            .to_string()
    } else {
        format!(
            "{most}% is as large as these rows hold: taller rows, in Settings, Appearance, \
             give the words more room"
        )
    }
}
