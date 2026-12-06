//! View: Zoom In, Zoom Out and Reset Zoom, Ctrl+= and Ctrl+0 and Ctrl with the wheel: the
//! file in front set larger or smaller, in its own tab, as a browser zooms a page. The size
//! is kept with the tab in the workspace's session, not machine-wide, since it's about the
//! one file.

use super::*;
use crate::zoom;

impl App {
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
        if !editor.rendered {
            self.say("Zoom sizes Markdown, LaTeX and data pages so far; code is next");
            return;
        }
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
