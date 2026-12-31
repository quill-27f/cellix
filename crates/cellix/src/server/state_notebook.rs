//! What a watched notebook's cells printed, for the windows that lay its page out. The
//! notebook, its kernel and its file stay here (docs/plans/client-drawing.md, section 10).

use std::collections::BTreeMap;

use cellix_doc::notebook::{self, Notebook};
use cellix_wire::notebook::{Cell, Cells, Kernel, Kind, MOST_BYTES, MOST_LINE, Output};
use cellix_wire::state::ObjectId;

/// Those of a notebook's cells with something under them.
type Under = BTreeMap<u32, Cell>;

/// A notebook as the App has it now.
pub(crate) struct Book<'a> {
    pub(crate) book: &'a Notebook,
    /// `Editor::page_stamp`.
    pub(crate) stamp: u64,
    pub(crate) kernel: Kernel,
}

/// What a window holds of them, and `Editor::page_stamp` as they were read: reading them again
/// goes through everything printed.
#[derive(Debug)]
pub(super) struct Told {
    stamp: u64,
    cells: Under,
    kernel: Kernel,
}

const LEFT_OUT: &str = "Not shown here: this notebook printed too much";

/// `text` with no line longer than a pane could show.
fn cut(text: &str) -> String {
    let lines = text.lines().map(|line| {
        let mut end = line.len().min(MOST_LINE);
        while !line.is_char_boundary(end) {
            end -= 1;
        }
        &line[..end]
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Everything under a notebook's cells now. Pictures are the kernel's words for them.
fn under(book: &Notebook, stamp: u64) -> Under {
    let mut room = MOST_BYTES;
    let mut all = Under::new();
    for number in 0..book.len() {
        let outputs = book.alternatives(number).filter_map(|(shown, picture)| {
            let (kind, text) = match &shown.output {
                notebook::Output::Text(text) => (Kind::Text, text),
                notebook::Output::Error(text) => (Kind::Error, text),
                notebook::Output::Image(_) => return None,
            };
            Some(Output {
                kind,
                text: cut(text),
                more: shown.more as u64,
                picture: picture.map(|index| (index, stamp)),
            })
        });
        let mut cell = Cell {
            count: book.count(number),
            running: book.is_running(number),
            outputs: outputs.collect(),
        };
        if cell.cost() > room {
            cell.outputs = vec![Output {
                text: LEFT_OUT.into(),
                ..Output::default()
            }];
        }
        room = room.saturating_sub(cell.cost());
        if let (true, Ok(number)) = (cell != Cell::default(), u32::try_from(number)) {
            all.insert(number, cell);
        }
    }
    all
}

/// The whole of it, for a window that holds nothing of it.
pub(super) fn whole(id: ObjectId, now: &Book, told: &mut Option<Told>) -> Cells {
    let cells = under(now.book, now.stamp);
    let sent = cells.iter().map(|(n, cell)| (*n, cell.clone())).collect();
    *told = Some(Told {
        stamp: now.stamp,
        cells,
        kernel: now.kernel.clone(),
    });
    Cells {
        id,
        whole: true,
        cells: sent,
        kernel: Some(now.kernel.clone()),
    }
}

/// What changed since `told`, or all of it where nothing was. A cell with nothing under it now
/// is an empty one.
pub(super) fn changed(id: ObjectId, now: &Book, told: &mut Option<Told>) -> Option<Cells> {
    let Some(held) = told else {
        return Some(whole(id, now, told));
    };
    // A kernel starts and stops with nothing printed.
    let kernel = (held.kernel != now.kernel).then(|| now.kernel.clone());
    if let Some(kernel) = &kernel {
        held.kernel = kernel.clone();
    }
    let mut cells: Vec<(u32, Cell)> = Vec::new();
    if held.stamp != now.stamp {
        held.stamp = now.stamp;
        let all = under(now.book, now.stamp);
        cells.extend(
            (all.iter())
                .filter(|(n, cell)| held.cells.get(n) != Some(cell))
                .map(|(n, cell)| (*n, cell.clone())),
        );
        let gone = held.cells.keys().filter(|n| !all.contains_key(n));
        cells.extend(gone.map(|n| (*n, Cell::default())));
        held.cells = all;
    }
    (kernel.is_some() || !cells.is_empty()).then_some(Cells {
        id,
        whole: false,
        cells,
        kernel,
    })
}

#[cfg(test)]
mod tests;
