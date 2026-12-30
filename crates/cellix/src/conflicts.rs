//! Merge conflicts in a file, drawn as cards over the code: the `<<<<<<<` line becomes the
//! card's header with its choices, `=======` labels the incoming side, `>>>>>>>` is its foot.
//! Nothing is added between lines, so every row is still a line of the file.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use cellix_components::conflicts::{Cards, buttons};
use cellix_render::{Grid, Measure, Rect};
use cellix_review::conflict::{Conflict, conflicts};
pub use cellix_wire::source::Choice;

use crate::editor::Editor;
use crate::theme::Theme;

/// A file's conflicts, with the file and the revision they were found at.
type Found = Option<(PathBuf, u64, Rc<Vec<Conflict>>)>;

thread_local! {
    /// Conflicts by file, with the revision they were found at: a file is only searched
    /// again once it changes.
    static FOUND: RefCell<Found> = const { RefCell::new(None) };
}

/// The conflicts in an editor's text, found once per revision.
pub fn found(editor: &Editor) -> Rc<Vec<Conflict>> {
    if editor.large() {
        return editor.large_conflicts();
    }
    let path = editor.buffer.path().map(PathBuf::from).unwrap_or_default();
    let revision = editor.buffer.revision();
    FOUND.with(|cell| {
        if let Some((p, r, list)) = &*cell.borrow()
            && *p == path
            && *r == revision
        {
            return list.clone();
        }
        let list = Rc::new(conflicts(&editor.buffer.text()));
        *cell.borrow_mut() = Some((path, revision, list.clone()));
        list
    })
}

/// The first screen row a line is drawn on, if it's in view.
fn row_of(editor: &Editor, area: Rect, line: usize) -> Option<u16> {
    editor.line_rows_on_screen(area, line).first().copied()
}

/// Draws the cards over the code an editor has just drawn.
pub fn draw(
    grid: &mut Grid,
    editor: &Editor,
    area: Rect,
    (hover, measure): (Option<(u16, u16)>, &dyn Measure),
    theme: &Theme,
) {
    if editor.rendered {
        return;
    }
    let list = found(editor);
    if list.is_empty() {
        return;
    }
    let (text, gutter) = editor.code_layout(area);
    cellix_components::conflicts::draw(
        grid,
        Cards {
            list: &list,
            text,
            gutter,
            zoomed: editor.zoom_shown() != crate::zoom::NORMAL,
            rows: &|line| editor.line_rows_on_screen(area, line),
            base: &|line| {
                editor
                    .line_text(line)
                    .trim_start_matches('|')
                    .trim()
                    .to_owned()
            },
        },
        hover,
        measure,
        theme,
    );
}

/// The conflict and choice under a click, if it's on a header's button.
pub fn hit(
    editor: &Editor,
    area: Rect,
    (x, y): (u16, u16),
    measure: &dyn Measure,
) -> Option<(usize, Choice)> {
    if editor.rendered {
        return None;
    }
    let list = found(editor);
    let (text, _) = editor.code_layout(area);
    let index = list
        .iter()
        .position(|c| row_of(editor, area, c.start) == Some(y))?;
    buttons(text, measure)
        .into_iter()
        .find(|(_, start, cells, _)| x >= *start && x < start + cells.len() as u16)
        .map(|(choice, ..)| (index, choice))
}
