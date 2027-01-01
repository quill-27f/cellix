//! What a state window asks a file's language server at its caret or pointer: what a symbol is,
//! where it's used, what would fix a problem, and a new name for it (1.107). The editor in
//! front asks the same of `lsp_request`; these answers go to the window that asked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use cellix_core::Buffer;
use cellix_lang::Registry;
use cellix_lang::lsp::{Ask, Fix, LspEvent, char_column};
use cellix_wire::state::{Hint, LanguageAsk, Lines, ObjectId, ProjectMatch};

use super::state::Asking;
use super::{App, Editor};

/// Answers kept for a window that hasn't taken them, the oldest dropped.
const KEPT: usize = 256;
/// The most one answer lists: what a window is sent stays small.
const MOST_PLACES: usize = 2_000;
const MOST_FIXES: usize = 100;
/// The most of a line a place shows, and of what a hover says.
const MOST_LINE: usize = 400;
const MOST_HOVER: usize = 4_096;

/// An answer and the tag it was asked with.
#[derive(Debug)]
pub(crate) struct Reply {
    pub tag: u64,
    pub result: Result<Answer, String>,
}

#[derive(Clone, Debug)]
pub(crate) enum Answer {
    Hover(String),
    /// Where it's used, and whether there were more than are listed.
    References(Vec<ProjectMatch>, bool),
    Fixes(Vec<Fix>),
    Renamed(String),
    Signature(Option<cellix_wire::state::Signature>),
    /// None once the text they're of has changed.
    Hints(Option<Vec<Hint>>),
}

impl App {
    /// Whether a language server runs for the file's language, which its right-click menu
    /// offers its questions by.
    pub(super) fn language_served(&self, editor: &Editor) -> bool {
        !editor.large() && language_of(editor).is_some_and(|l| self.servers.contains_key(l))
    }

    /// Whether Format Document has something to format it with.
    pub(super) fn language_formats(&self, editor: &Editor) -> bool {
        let language = language_of(editor);
        language
            .is_some_and(|l| self.servers.contains_key(l) || self.settings.formatter(l).is_some())
    }

    /// Asks about byte `at` of document `id`: the answer comes as `state_language` under the
    /// tag returned.
    pub(crate) fn state_ask_language(
        &mut self,
        id: ObjectId,
        at: u64,
        ask: &LanguageAsk,
    ) -> Result<u64, String> {
        let changes = matches!(ask, LanguageAsk::Fixes | LanguageAsk::Rename(_));
        if changes {
            let index = self.state_index(id).ok_or("That file isn't open here")?;
            self.state_in_view(index)?;
            let editor = &self.editors[index];
            if editor.buffer.read_only {
                return Err(format!("{} is read only", editor.title()));
            }
        }
        let ask = match ask {
            LanguageAsk::Hover => Ask::Hover,
            LanguageAsk::References => Ask::References,
            LanguageAsk::Fixes => Ask::Fixes(Vec::new()),
            LanguageAsk::Signature => Ask::Signature,
            LanguageAsk::Rename(name) => {
                if name.trim().is_empty() {
                    return Err("Type a new name".into());
                }
                if !self.state_renames.is_empty() {
                    return Err("A rename is already running".into());
                }
                Ask::Rename(name.clone())
            }
            LanguageAsk::Unknown(_) => return Err("Not something this server does".into()),
        };
        let renames = matches!(ask, Ask::Rename(_));
        let (tag, revision) = self.state_language_at(id, at, Asking::For(ask))?;
        if renames {
            self.state_renames.push((tag, id, revision));
        }
        Ok(tag)
    }

    /// Takes a language server's answer to a window. A rename is done here, once, whether the
    /// window that asked is still there or not.
    pub(super) fn language_answered(
        &mut self,
        tag: u64,
        result: Result<Option<Box<LspEvent>>, String>,
        utf16: bool,
    ) {
        let renamed = (self.state_renames.iter())
            .position(|(asked, ..)| *asked == tag)
            .map(|at| self.state_renames.remove(at));
        let hinted = (self.state_hinted.iter())
            .position(|(asked, ..)| *asked == tag)
            .map(|at| self.state_hinted.remove(at));
        let result = result.and_then(|event| {
            if let Some((_, id, revision)) = hinted {
                let found = match event.map(|e| *e) {
                    Some(LspEvent::InlayHints(_, _, found)) => found,
                    _ => Vec::new(),
                };
                return Ok(Answer::Hints(self.hints_at(id, revision, found)));
            }
            if let Some((_, id, revision)) = renamed {
                let files = match event.map(|e| *e) {
                    Some(LspEvent::Rename(files)) => files,
                    _ => Vec::new(),
                };
                return self.state_rename(id, revision, files).map(Answer::Renamed);
            }
            Ok(match event.map(|e| *e) {
                Some(LspEvent::Hover(text)) => {
                    Answer::Hover(text.chars().take(MOST_HOVER).collect())
                }
                Some(LspEvent::References(places)) => self.language_places(places, utf16),
                Some(LspEvent::Actions(mut fixes)) => {
                    fixes.truncate(MOST_FIXES);
                    Answer::Fixes(fixes)
                }
                Some(LspEvent::Signature(found)) => Answer::Signature(found.map(signature)),
                // A hover with nothing to say.
                _ => Answer::Hover(String::new()),
            })
        });
        let result = result.map_err(|why| why.chars().take(1024).collect());
        self.state_language.push_back(Reply { tag, result });
        if self.state_language.len() > KEPT {
            self.state_language.pop_front();
        }
    }

    /// Asks for the hints in `lines` of a document, where a server runs for it and the setting
    /// is on: the tag its answer comes under.
    pub(crate) fn state_ask_hints(&mut self, id: ObjectId, lines: Lines) -> Option<u64> {
        let rope = self.state_buffer(id)?.rope();
        let (from, to) = (lines.start as usize, lines.end as usize);
        let count = rope.len_lines();
        if from >= count {
            return None;
        }
        let at = rope.line_to_byte(from) as u64;
        // The range ends inside the document: at the start of a line, or the last one's end.
        let last = count - 1;
        let end = if to < last {
            (to, 0)
        } else {
            let text = rope.line(last);
            let text = text.chars().filter(|c| !matches!(c, '\n' | '\r'));
            (last, text.map(char::len_utf16).sum())
        };
        let (tag, revision) = self
            .state_language_at(id, at, Asking::For(Ask::Hints(end)))
            .ok()?;
        self.state_hinted.push((tag, id, revision));
        Some(tag)
    }

    /// Whether hints can be had for a document now, and whether its server has settled, after
    /// which it has more to say of the same text.
    pub(crate) fn state_hints(&self, id: ObjectId) -> Option<bool> {
        if self.settings.inlay_hints == Some(false) {
            return None;
        }
        let editor = &self.editors[self.state_index(id)?];
        if !self.language_served(editor) {
            return None;
        }
        let client = self.servers.get(language_of(editor)?)?;
        Some(client.activity().is_none())
    }

    fn hints_at(
        &self,
        id: ObjectId,
        revision: u64,
        found: Vec<cellix_lang::lsp::InlayHint>,
    ) -> Option<Vec<Hint>> {
        let buffer = self.state_buffer(id).filter(|b| b.revision() == revision)?;
        let rope = buffer.rope();
        let mut hints: Vec<Hint> = (found.into_iter())
            .filter(|h| h.line < rope.len_lines())
            .take(MOST_PLACES)
            .map(|h| {
                let text = rope.line(h.line).to_string();
                let column = char_column(&text, h.column, h.utf16);
                let at = rope.char_to_byte(buffer.position(h.line, column)) as u64;
                let label = h.label.chars().take(MOST_LINE).collect();
                Hint { at, label }
            })
            .collect();
        hints.sort_by_key(|h| h.at);
        Some(hints)
    }

    fn state_rename(
        &mut self,
        id: ObjectId,
        revision: u64,
        files: Vec<(PathBuf, Vec<cellix_lang::lsp::TextEdit>)>,
    ) -> Result<String, String> {
        if self.state_buffer(id).map(Buffer::revision) != Some(revision) {
            return Err("The file changed, so the rename was dropped".into());
        }
        self.can_change(&files)?;
        let mut count = 0;
        for (path, edits) in files {
            count += edits.len();
            self.apply_edits(&path, edits)
                .map_err(|e| format!("Could not rename in {}: {e}", path.display()))?;
        }
        Ok(format!("Renamed {count} occurrences"))
    }

    /// Does a fix a window picked, while its file is as it was when the fixes came.
    pub(crate) fn state_apply_fix(
        &mut self,
        id: ObjectId,
        revision: u64,
        (title, files): Fix,
    ) -> Result<String, String> {
        let index = self.state_index(id).ok_or("That file isn't open here")?;
        self.state_in_view(index)?;
        if self.state_buffer(id).map(Buffer::revision) != Some(revision) {
            return Err(
                "The file changed since the menu opened, so nothing was done. Open the menu again."
                    .into(),
            );
        }
        self.can_change(&files)?;
        for (path, edits) in files {
            self.apply_edits(&path, edits)
                .map_err(|e| format!("Could not apply it in {}: {e}", path.display()))?;
        }
        Ok(format!("Applied: {title}"))
    }

    /// Refuses a change that would reach an open file that's read only, before any file of it
    /// changes.
    fn can_change<E>(&self, files: &[(PathBuf, E)]) -> Result<(), String> {
        let fixed = self.editors.iter().find(|e| {
            let path = e.buffer.path();
            e.buffer.read_only && files.iter().any(|(p, _)| path == Some(p.as_path()))
        });
        fixed.map_or(Ok(()), |e| Err(format!("{} is read only", e.title())))
    }

    /// Each place with its line's words, as the open file or the disk has them.
    fn language_places(&self, places: Vec<(PathBuf, usize, usize)>, utf16: bool) -> Answer {
        let limited = places.len() > MOST_PLACES;
        let mut read: HashMap<PathBuf, Vec<String>> = HashMap::new();
        let root = self.workspace.root();
        let found = (places.into_iter().take(MOST_PLACES)).filter_map(|(path, line, column)| {
            let open = (self.editors.iter()).find(|e| e.buffer.path() == Some(path.as_path()));
            let text = match open {
                Some(editor) => editor.line_text(line),
                None => {
                    let lines = (read.entry(path.clone())).or_insert_with(|| lines_of(&path));
                    lines.get(line).cloned().unwrap_or_default()
                }
            };
            let name = path.strip_prefix(root).unwrap_or(&path);
            Some(ProjectMatch {
                path: name.to_str()?.to_owned(),
                line: u32::try_from(line).ok()?,
                column: u32::try_from(char_column(&text, column, utf16)).ok()?,
                len: 0,
                text: text.chars().take(MOST_LINE).collect(),
            })
        });
        let found = found.collect();
        Answer::References(found, limited)
    }
}

fn language_of(editor: &Editor) -> Option<&'static str> {
    editor.buffer.path().and_then(Registry::language_name)
}

fn lines_of(path: &Path) -> Vec<String> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().map(str::to_string).collect()
}

/// A call as the wire says it.
pub(super) fn signature(found: cellix_lang::lsp::Signature) -> cellix_wire::state::Signature {
    let place = |at: usize| u32::try_from(at).unwrap_or(u32::MAX);
    cellix_wire::state::Signature {
        label: found.label,
        active: found.active.map(|(from, to)| (place(from), place(to))),
        parameter_doc: found.parameter_doc,
        documentation: found.documentation,
        index: place(found.index),
        count: place(found.count),
    }
}
