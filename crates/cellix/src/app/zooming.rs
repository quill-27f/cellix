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
    /// Sets everything Cellix draws to `size` per cent of the terminal's size, saves it for
    /// the machine, and hands it to the terminal loop to lay out again. Returns what to say
    /// if saving failed.
    pub(super) fn set_interface_size(&mut self, size: u16) -> String {
        let size = crate::settings::interface_size_percent(Some(size));
        self.settings.interface_size = Some(size);
        self.interface_size_change = Some(size);
        store("interface_size", size.into())
    }

    /// A step larger or smaller, or back to the terminal's size, from the palette.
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
                _ => "Cellix is at the terminal's own size".to_string(),
            };
            self.say(said);
            return;
        };
        let failed = self.set_interface_size(next);
        let said = if !failed.is_empty() {
            failed
        } else if next == 100 {
            "Cellix is at the terminal's own size again".to_string()
        } else {
            format!("Interface size {next}%: Settings, Appearance has it too")
        };
        self.say(said);
    }

    /// Zooms the file in front in or out a step, or back to its own size.
    pub(super) fn zoom(&mut self, command: Command) {
        if self.measure.in_cells() {
            // Letters on cells are the terminal's, at the size it sets.
            self.say("Here the terminal's own zoom sizes the text: Cmd or Ctrl with +");
            return;
        }
        let area = self.focused_area();
        let Some(editor) = self.editor_mut().filter(|e| e.pdf.is_none()) else {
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
                Command::ZoomIn if most <= zoom::NORMAL => {
                    "Words can't be set larger on rows the terminal's height: Settings, \
                     Appearance, Row height: Airy gives them room"
                        .to_string()
                }
                Command::ZoomIn => format!(
                    "{most}% is as large as these rows hold: taller rows, in Settings, \
                     Appearance, give the words more room"
                ),
                Command::ZoomOut => format!("{shown}% is the smallest. Ctrl+0 resets the zoom"),
                _ => "The file is at its own size".to_string(),
            };
            self.say(said);
            return;
        };
        editor.set_zoom(area, next);
        // The bar says the size beside the caret's place; this says how to undo it.
        let said = if next == zoom::NORMAL {
            "The file is at its own size again"
        } else {
            "Ctrl+0 resets the zoom"
        };
        self.say(said);
    }
}
