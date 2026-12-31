//! The Problems list's data, for this window's view of it and for windows drawn from data.
//! Its rows and drawing are `cellix_components::problems`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cellix_components::problems::File;
pub(super) use cellix_components::problems::{Item, List, View, last};
use cellix_lang::lsp::Diagnostic;
use cellix_wire::problems::{MOST, Press, WORDS};
use cellix_wire::state::ObjectId;

use super::App;
use cellix_review::threads::Thread;

/// What a press on the list came to.
pub(crate) enum Pressed {
    Nothing,
    /// The file, open in this window, and the line to go to, from 0.
    Opened(ObjectId, u32),
    /// What the window's draft of this number stands on.
    Asked(u64, Box<Thread>),
}

pub(super) fn item(found: &Diagnostic) -> Item {
    let words = &found.message;
    let cut = words.floor_char_boundary(WORDS);
    Item {
        error: found.severity == 1,
        line: u32::try_from(found.line).unwrap_or(u32::MAX),
        message: words[..cut].to_string(),
    }
}

/// Each file with a problem, by name, its errors first and each kind by line, up to `most`
/// problems.
pub(super) fn list(
    all: &HashMap<PathBuf, Vec<Diagnostic>>,
    most: usize,
    name: impl Fn(&Path) -> String,
) -> List {
    let mut files: Vec<_> = all.iter().filter(|(_, found)| !found.is_empty()).collect();
    files.sort_by_key(|(file, _)| *file);
    let mut left = most;
    let mut list = List::default();
    for (file, found) in files {
        let mut found: Vec<&Diagnostic> = found.iter().collect();
        found.sort_by_key(|d| (d.severity, d.line));
        let shown = found.len().min(left);
        left -= shown;
        list.more += u32::try_from(found.len() - shown).unwrap_or(u32::MAX);
        if shown > 0 {
            list.files.push(File {
                name: name(file),
                items: found[..shown].iter().map(|d| item(d)).collect(),
            });
        }
    }
    list
}

impl App {
    /// The list for a window that has it open.
    pub(super) fn state_problems(
        &self,
        all: &HashMap<PathBuf, Vec<Diagnostic>>,
    ) -> Option<Box<List>> {
        (self.view.state_problems).then(|| Box::new(list(all, MOST, |file| self.relative(file))))
    }

    pub(crate) fn state_problem_press(&mut self, press: Press) -> Result<Pressed, String> {
        let gone = "That problem is gone";
        match press {
            Press::Watch(open) => {
                self.view.state_problems = open;
                Ok(Pressed::Nothing)
            }
            Press::Open { file, item } => {
                self.problem_named(&file, &item).ok_or(gone)?;
                let id = self.state_open(&file)?;
                Ok(Pressed::Opened(id, item.line))
            }
            Press::Ask { file, item, draft } => {
                let (path, problem) = self.problem_named(&file, &item).ok_or(gone)?;
                let (_, thread) = self.problem_thread(&path, &problem);
                Ok(Pressed::Asked(draft, Box::new(thread)))
            }
            Press::Unknown => Err("Update the server to do that with problems".into()),
        }
    }
}
