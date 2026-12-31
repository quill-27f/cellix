//! A Jupyter notebook as a page. Its cells become Markdown that edits like any other page,
//! with a hidden line above each saying which cell it is, and saving puts the text back into
//! the JSON beside the outputs it already had. Cells don't run here: that's the kernel's work,
//! and a shell in the side pane can do it.

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// What a cell printed or drew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Text(String),
    Error(String),
    Image(Vec<u8>),
}

/// What a page shows of one output: its words cut to `MOST_LINES`, and how many lines are left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    pub output: Output,
    pub more: usize,
}

/// Lines of printed text shown before the rest is left out.
pub const MOST_LINES: usize = 40;

/// What stands under a notebook's cells, for the page that shows them: the notebook itself, or
/// what a window was sent of one.
pub trait Cells: std::fmt::Debug {
    /// What a new cell is written in.
    fn language(&self) -> &str;
    /// The number a cell last ran as.
    fn count(&self, cell: usize) -> Option<u64>;
    fn is_running(&self, cell: usize) -> bool;
    /// What it printed, with the kernel's words for a picture where `pictures` can't be shown.
    fn shown(&self, cell: usize, pictures: bool) -> Vec<Shown>;
    /// For a held page, the host's raw output number and stamp for a pictured result.
    fn picture(&self, _cell: usize, _shown: usize) -> Option<(u32, u64)> {
        None
    }
}

impl Cells for Notebook {
    fn language(&self) -> &str {
        &self.language
    }

    fn count(&self, cell: usize) -> Option<u64> {
        self.count(cell)
    }

    fn is_running(&self, cell: usize) -> bool {
        self.is_running(cell)
    }

    fn shown(&self, cell: usize, pictures: bool) -> Vec<Shown> {
        self.outputs_for(cell, pictures)
            .into_iter()
            .map(cut)
            .collect()
    }
}

fn cut(output: Output) -> Shown {
    let (Output::Text(text) | Output::Error(text)) = &output else {
        return Shown { output, more: 0 };
    };
    let all = text.lines().count();
    if all <= MOST_LINES {
        return Shown { output, more: 0 };
    }
    let kept: Vec<&str> = text.lines().take(MOST_LINES).collect();
    let kept = kept.join("\n");
    Shown {
        output: match output {
            Output::Error(_) => Output::Error(kept),
            _ => Output::Text(kept),
        },
        more: all - MOST_LINES,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notebook {
    json: Value,
    pub language: String,
    /// Runs waiting for or in the kernel, and those done whose results aren't in the file yet.
    runs: Vec<Run>,
    /// The code whose results were dropped, a run each, until that's said.
    dropped: Vec<String>,
    /// Whether results here aren't in the file.
    unsaved: bool,
}

/// A finished result that isn't in the notebook's file, as it's kept beside the unsaved edits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KeptResult {
    cell: usize,
    /// Its cell's id, where no other cell had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    code: String,
    /// What the file had for the cell then.
    filed: (Value, Value),
    outputs: Value,
    count: Value,
}

impl KeptResult {
    /// The finished run it is, in the cell at `at`.
    fn run_at(&self, at: usize) -> Run {
        Run {
            number: 0,
            cell: at,
            code: self.code.clone(),
            filed: self.filed.clone(),
            last: self.filed.clone(),
            missed: false,
            begun: true,
            done: true,
        }
    }
}

/// A notebook of `results` alone, each under the code that printed it.
pub fn of_results(results: &[KeptResult]) -> String {
    let cells: Vec<Value> = (results.iter())
        .map(|kept| {
            json!({"cell_type": "code", "metadata": {}, "source": kept.code,
                "outputs": kept.outputs, "execution_count": kept.count})
        })
        .collect();
    // 4.4: the last whose cells need no ids.
    let book = json!({"cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": 4});
    format!("{book:#}\n")
}

/// A cell sent to the kernel, by a number of the run's own.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    number: usize,
    cell: usize,
    code: String,
    /// What the cell printed and its count, as its file has them.
    filed: (Value, Value),
    /// The same as they'd be saved until this run is done: the file's, or those of an earlier
    /// run of this very code that aren't in the file yet.
    last: (Value, Value),
    /// Whether some of its results came while the cell held other code.
    missed: bool,
    /// Whether it's its turn: the cell is cleared for its results then, not as it's sent.
    begun: bool,
    done: bool,
}

/// Whether two texts are the same code, as a page and a file have it.
fn same_code(a: &str, b: &str) -> bool {
    a.trim_matches('\n') == b.trim_matches('\n')
}

/// Code that was sent to the kernel, and whether its cell says something else `now`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    pub code: String,
    pub edited: bool,
}

/// Whether `page` has the cell of `run` once, holding the code that ran. A copy of its hidden
/// line makes two of it, whatever the copy says it is.
fn stands(run: &Run, page: &str) -> bool {
    let mut lines = page.split('\n');
    let own = |line: &str| marker(line).is_some_and(|m| m.cell == Some(run.cell));
    let first = lines.by_ref().find(|line| own(line));
    if !first.and_then(marker).is_some_and(|m| m.code) {
        return false;
    }
    let cell: Vec<&str> = lines.by_ref().take_while(|l| marker(l).is_none()).collect();
    let once = page.split('\n').filter(|line| own(line)).count() == 1;
    let code = fences(&cell).map(|(open, close)| cell[open + 1..close].join("\n"));
    once && code.is_some_and(|code| same_code(&code, &run.code))
}

/// The hidden line above a cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    /// Which cell of the file this is. None for one added since.
    pub cell: Option<usize>,
    pub code: bool,
}

/// Reads a hidden line.
pub fn marker(line: &str) -> Option<Marker> {
    let inner = line
        .trim()
        .strip_prefix("<!-- cell ")?
        .strip_suffix(" -->")?;
    let (cell, kind) = inner.split_once(' ')?;
    Some(Marker {
        cell: cell.parse().ok(),
        code: kind == "code",
    })
}

/// A new code cell's lines, in the language of the notebook.
pub fn new_code_cell(language: &str) -> String {
    format!("<!-- cell new code -->\n```{language}\n\n```")
}

/// A new text cell's lines.
pub fn new_text_cell() -> String {
    "<!-- cell new text -->\n".to_string()
}

/// A field that may be a string or a list of lines.
fn joined(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(lines)) => lines.iter().filter_map(Value::as_str).collect(),
        _ => String::new(),
    }
}

/// Whether a cell is one whose words can be read, and so written back.
fn readable(cell: &Value) -> bool {
    match cell.get("source") {
        Some(Value::String(_)) => true,
        Some(Value::Array(lines)) => lines.iter().all(Value::is_string),
        _ => false,
    }
}

/// Whether `page` has words that no cell holds: above the first, with no cell left at all, as
/// when everything is selected and typed over, or beside the fences of a code cell. Written as
/// a notebook they'd be gone.
pub fn has_strays(page: &str) -> bool {
    let blank = |lines: &[&str]| lines.iter().all(|line| line.trim().is_empty());
    let lines: Vec<&str> = page.split('\n').collect();
    let marks: Vec<(usize, Marker)> = (lines.iter().enumerate())
        .filter_map(|(at, line)| Some((at, marker(line)?)))
        .collect();
    let first = marks.first().map_or(lines.len(), |(at, _)| *at);
    if !blank(&lines[..first]) {
        return true;
    }
    marks.iter().enumerate().any(|(nth, (at, mark))| {
        let end = marks.get(nth + 1).map_or(lines.len(), |(next, _)| *next);
        let cell = &lines[at + 1..end];
        let fences = mark.code.then(|| fences(cell)).flatten();
        fences.is_some_and(|(open, close)| !blank(&cell[..open]) || !blank(&cell[close + 1..]))
    })
}

/// The lines of a code cell's opening and closing fence, where it has both.
fn fences(lines: &[&str]) -> Option<(usize, usize)> {
    let open = lines.iter().position(|l| l.starts_with("```"))?;
    let close = lines.iter().rposition(|l| l.trim() == "```")?;
    (close > open).then_some((open, close))
}

/// What the page says in place of a cell that can't be read.
const UNREADABLE: &str = "> [!NOTE] Cellix can't read this cell\n> It stays in the file as it is, whatever is written here.";

/// Lines the way a notebook stores them, each keeping its newline.
fn stored(text: &str) -> Value {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    json!(lines)
}

fn no_colours(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for inner in chars.by_ref() {
                if inner.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn image(output: &Value) -> Option<&Value> {
    let data = output.get("data")?;
    data.get("image/png").or_else(|| data.get("image/jpeg"))
}

fn output_of(value: &Value, pictures: bool) -> Option<Output> {
    match value.get("output_type")?.as_str()? {
        "stream" => Some(Output::Text(joined(value.get("text")))),
        "error" => {
            let trace = value.get("traceback").and_then(Value::as_array);
            let lines = trace.into_iter().flatten().filter_map(Value::as_str);
            Some(Output::Error(no_colours(
                &lines.collect::<Vec<_>>().join("\n"),
            )))
        }
        _ => {
            let data = value.get("data")?;
            if let Some(picture) = image(value) {
                if !pictures {
                    let text = joined(data.get("text/plain"));
                    return Some(Output::Text(if text.trim().is_empty() {
                        "[Image]".into()
                    } else {
                        text
                    }));
                }
                let text: String = joined(Some(picture)).split_whitespace().collect();
                let bytes = base64::engine::general_purpose::STANDARD.decode(text);
                return bytes.ok().map(Output::Image);
            }
            data.get("text/plain")
                .map(|text| Output::Text(joined(Some(text))))
        }
    }
}

impl Notebook {
    pub fn read(text: &str) -> Result<Self, String> {
        let json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if json.get("cells").and_then(Value::as_array).is_none() {
            return Err("this has no cells".to_string());
        }
        let language = json
            .pointer("/metadata/kernelspec/language")
            .or_else(|| json.pointer("/metadata/language_info/name"))
            .and_then(Value::as_str)
            .unwrap_or("python")
            .to_string();
        Ok(Self {
            json,
            language,
            runs: Vec::new(),
            dropped: Vec::new(),
            unsaved: false,
        })
    }

    /// Whether `text` is a notebook through and through, or what in it isn't: asked before a
    /// whole notebook is replaced by what a program sent. `read` takes more, as it must open
    /// what's there.
    pub fn check(text: &str) -> Result<(), String> {
        let json: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !json.get("nbformat").is_some_and(Value::is_number) {
            return Err("it has no nbformat number".to_string());
        }
        let Some(cells) = json.get("cells").and_then(Value::as_array) else {
            return Err("it has no list of cells".to_string());
        };
        for (index, cell) in cells.iter().enumerate() {
            if !cell.is_object() {
                return Err(format!("cells[{index}] isn't an object"));
            }
            let kind = cell.get("cell_type").and_then(Value::as_str);
            if !matches!(kind, Some("code" | "markdown" | "raw")) {
                return Err(format!(
                    "cells[{index}] has no cell_type of code, markdown or raw"
                ));
            }
            if !readable(cell) {
                return Err(format!(
                    "cells[{index}] has no source that's a string or a list of strings"
                ));
            }
        }
        Ok(())
    }

    /// Notes that `code` was sent to the kernel for `cell`, as run `number`, whose results take
    /// the place of what the cell had.
    pub fn start(&mut self, number: usize, cell: usize, code: &str) {
        let now = self.results(cell);
        let earlier = self.runs.iter().position(|run| run.cell == cell);
        let (filed, last) = match earlier.map(|at| self.runs.remove(at)) {
            Some(run) if run.done && same_code(&run.code, code) => (run.filed, now),
            Some(run) => (run.filed.clone(), run.filed),
            None => (now.clone(), now),
        };
        self.runs.push(Run {
            number,
            cell,
            code: code.to_string(),
            filed,
            last,
            missed: false,
            begun: false,
            done: false,
        });
    }

    /// Clears the cell whose turn it is, as the kernel takes one at a time, in order.
    pub fn begin_next(&mut self) {
        if let Some(at) = self.runs.iter().position(|run| !run.done) {
            self.begin(at);
        }
    }

    fn begin(&mut self, at: usize) {
        if !std::mem::replace(&mut self.runs[at].begun, true) {
            self.clear_outputs(self.runs[at].cell);
        }
    }

    /// The code whose finished result, in this cell, isn't in the file.
    pub fn unsaved_code(&self, cell: usize, now: &str) -> Option<Ran> {
        self.ran(cell, now, true)
    }

    /// The code that waits or runs in this cell: what was sent, which the cell may not say any
    /// more.
    pub fn running_code(&self, cell: usize, now: &str) -> Option<Ran> {
        self.ran(cell, now, false)
    }

    fn ran(&self, cell: usize, now: &str, done: bool) -> Option<Ran> {
        let mut runs = self.runs.iter();
        let run = runs.find(|run| run.cell == cell && run.done == done)?;
        Some(Ran {
            code: run.code.clone(),
            edited: !same_code(&run.code, now),
        })
    }

    /// What the cell printed and its count, as the notebook has them.
    fn results(&self, cell: usize) -> (Value, Value) {
        let of = |key| (self.cells().get(cell)).and_then(|c| c.get(key));
        let of = |key| of(key).cloned().unwrap_or_default();
        (of("outputs"), of("execution_count"))
    }

    /// The cell run `number` is for, where this notebook still has it.
    pub fn cell_of(&self, number: usize) -> Option<usize> {
        (self.runs.iter().find(|run| run.number == number)).map(|run| run.cell)
    }

    /// The cell that takes a result of run `number`: its own, where the code there now, `code`,
    /// is the code that ran. A run that once met other code gives nothing more.
    pub fn takes(&mut self, number: usize, code: Option<&str>) -> Option<usize> {
        let at = self.runs.iter().position(|run| run.number == number)?;
        let run = &mut self.runs[at];
        run.missed |= !code.is_some_and(|code| same_code(code, &run.code));
        if run.missed {
            return None;
        }
        self.begin(at);
        Some(self.runs[at].cell)
    }

    /// Notes run `number` as done. Its results are kept until the file has them, or, where the
    /// cell holds other code by now, dropped.
    pub fn finished(&mut self, number: usize) {
        let Some(at) = self.runs.iter().position(|run| run.number == number) else {
            return;
        };
        if self.runs[at].missed {
            let run = self.runs.remove(at);
            self.drop_results(run);
        } else {
            self.runs[at].done = true;
            self.unsaved = true;
        }
    }

    /// The code that ran, of the results dropped since this was last asked, to say.
    pub fn take_dropped(&mut self) -> Vec<String> {
        std::mem::take(&mut self.dropped)
    }

    /// Whether results here aren't in the file, by what's been noted.
    pub fn unsaved(&self) -> bool {
        self.unsaved
    }

    /// Notes that the file has `page` as `write` gives it. A done run whose cell holds other
    /// code by now is dropped, there and here.
    pub fn saved(&mut self, page: &str) {
        self.unsaved = false;
        for mut run in std::mem::take(&mut self.runs) {
            let stands = stands(&run, page);
            if !run.done {
                if stands {
                    run.filed = run.last.clone();
                }
                self.runs.push(run);
            } else if !stands {
                self.drop_results(run);
            }
        }
    }

    /// Gives a run's cell back what its file has, to be said.
    fn drop_results(&mut self, run: Run) {
        self.put_back(run.cell, run.filed);
        self.dropped.push(run.code);
    }

    fn put_back(&mut self, cell: usize, (outputs, count): (Value, Value)) {
        if let Some(cell) = self.cell_mut(cell) {
            cell.insert("outputs".to_string(), outputs);
            cell.insert("execution_count".to_string(), count);
        }
    }

    /// Ends the runs that aren't done, as when the kernel has gone. One that printed keeps that
    /// as its result, with no count, and its code is given back, as it's only a part.
    /// Any other cell has again what it had before.
    pub fn stop_runs(&mut self) -> Vec<String> {
        let mut partial = Vec::new();
        for mut run in std::mem::take(&mut self.runs) {
            let (printed, _) = self.results(run.cell);
            let has_printed = printed.as_array().is_some_and(|list| !list.is_empty());
            if run.done {
                self.runs.push(run);
                continue;
            }
            if run.missed {
                self.drop_results(run);
                continue;
            }
            if run.begun && has_printed {
                partial.push(run.code.clone());
                self.put_back(run.cell, (printed, Value::Null));
            } else {
                self.put_back(run.cell, run.last.clone());
                if run.last == run.filed {
                    continue;
                }
            }
            run.done = true;
            self.unsaved = true;
            self.runs.push(run);
        }
        partial
    }

    /// The runs that are done and whose results aren't in the file yet, by their numbers.
    pub fn waiting(&self) -> Vec<usize> {
        let done = self.runs.iter().filter(|run| run.done);
        done.map(|run| run.number).collect()
    }

    /// Those results themselves, to be kept beside the unsaved text, each with what proves its
    /// cell: a cell that runs again now has the last run's.
    pub fn kept_results(&self) -> Vec<KeptResult> {
        (self.runs.iter())
            .filter(|run| run.done || run.last != run.filed)
            .map(|run| {
                let id = self.cells().get(run.cell).and_then(|cell| cell.get("id"));
                let id = id.and_then(Value::as_str).filter(|id| !id.is_empty());
                let (outputs, count) = match run.done {
                    true => self.results(run.cell),
                    false => run.last.clone(),
                };
                KeptResult {
                    cell: run.cell,
                    id: id
                        .filter(|id| self.only_with(id) == Some(run.cell))
                        .map(str::to_string),
                    code: run.code.clone(),
                    filed: run.filed.clone(),
                    outputs,
                    count,
                }
            })
            .collect()
    }

    /// Where a kept result goes back beside `page`, the unsaved text it was kept with: by the
    /// proof a reload wants (`same_cell`), the one cell with its id, one of code, which has the
    /// results the file had before it, and whose code on the page is the code that ran. A cell
    /// without an id of its own is known only by its place, so only in the `same_file`; and in
    /// another, the file must have that code there too.
    fn place_of(&self, kept: &KeptResult, page: &str, same_file: bool) -> Option<usize> {
        let at = match &kept.id {
            Some(id) => self.only_with(id)?,
            None if same_file => kept.cell,
            None => return None,
        };
        let cell = self.cells().get(at)?;
        let code = cell.get("cell_type").and_then(Value::as_str) == Some("code");
        let own = code && self.results(at) == kept.filed;
        let there = same_file || self.holds(at, &kept.code);
        (own && there && stands(&kept.run_at(at), page)).then_some(at)
    }

    /// Those of `kept` with no cell to go back to, to be kept somewhere else.
    pub fn unplaced(&self, kept: &[KeptResult], page: &str, same_file: bool) -> Vec<KeptResult> {
        (kept.iter())
            .filter(|result| self.place_of(result, page, same_file).is_none())
            .cloned()
            .collect()
    }

    /// Puts kept results back where `place_of` says, still not in the file. Says whether any
    /// was: the notebook is unsaved then.
    pub fn put_kept(&mut self, kept: &[KeptResult], page: &str, same_file: bool) -> bool {
        let mut put = false;
        for result in kept {
            let Some(at) = self.place_of(result, page, same_file) else {
                continue;
            };
            self.put_back(at, (result.outputs.clone(), result.count.clone()));
            self.runs.push(result.run_at(at));
            self.unsaved = true;
            put = true;
        }
        put
    }

    /// How many runs wait for or are in the kernel.
    pub fn runs(&self) -> usize {
        self.runs.iter().filter(|run| !run.done).count()
    }

    pub fn is_running(&self, cell: usize) -> bool {
        self.runs.iter().any(|run| run.cell == cell && !run.done)
    }

    /// Takes over the runs of `old`, the notebook this one is read in place of, each with its
    /// results so far. `moved` says where each of the old cells went, where this is the very
    /// text Cellix wrote from them; otherwise a cell is known by its id (`same_cell`). Either
    /// way a run goes on only in the one cell that's its own and holds the code that ran, and
    /// is dropped where there's none, leaving the file as it is.
    pub fn take_runs(&mut self, old: &Self, moved: Option<&[(usize, usize)]>) {
        self.dropped.clone_from(&old.dropped);
        for run in &old.runs {
            let now = match moved {
                Some(moved) => {
                    let mut to = moved.iter().filter(|(from, _)| *from == run.cell);
                    let first = to.next().map(|(_, to)| *to);
                    first.filter(|_| to.next().is_none())
                }
                None => self.same_cell(old, run),
            };
            let Some(now) = now.filter(|now| self.holds(*now, &run.code)) else {
                self.dropped.push(run.code.clone());
                continue;
            };
            let (filed, last) = match moved {
                Some(_) => (self.results(now), self.results(now)),
                None => (run.filed.clone(), run.last.clone()),
            };
            self.unsaved |= filed != last;
            let (printed, count) = old.results(run.cell);
            if let Some(cell) = self.cell_mut(now) {
                cell.insert("outputs".to_string(), printed);
                if run.done {
                    cell.insert("execution_count".to_string(), count);
                    self.unsaved = true;
                }
            }
            self.runs.push(Run {
                cell: now,
                filed,
                last,
                ..run.clone()
            });
        }
    }

    /// Whether the cell at `at` is one of code, and that code is `code`.
    fn holds(&self, at: usize, code: &str) -> bool {
        self.cells().get(at).is_some_and(|cell| {
            cell.get("cell_type").and_then(Value::as_str) == Some("code")
                && same_code(&joined(cell.get("source")), code)
        })
    }

    /// Where the cell of `run` in `old` is here: the one cell with its id, which one cell had
    /// there too, with no results since those it had before.
    fn same_cell(&self, old: &Self, run: &Run) -> Option<usize> {
        let id = old.cells().get(run.cell)?.get("id")?.as_str()?;
        if id.is_empty() || old.only_with(id) != Some(run.cell) {
            return None;
        }
        let at = self.only_with(id)?;
        (self.results(at) == run.filed).then_some(at)
    }

    /// The cell whose id is `id`, where just one has it.
    fn only_with(&self, id: &str) -> Option<usize> {
        let mut with = (self.cells().iter().enumerate())
            .filter(|(_, c)| c.get("id").and_then(Value::as_str) == Some(id));
        let (at, _) = with.next()?;
        with.next().is_none().then_some(at)
    }

    /// Where each cell of this notebook stands in the file `page` is written as: (here, there).
    pub fn moved_by(page: &str) -> Vec<(usize, usize)> {
        (page.split('\n').filter_map(marker).enumerate())
            .filter_map(|(there, mark)| Some((mark.cell?, there)))
            .collect()
    }

    /// The kernel's name, as the notebook gives it.
    pub fn kernel(&self) -> String {
        let name = self.json.pointer("/metadata/kernelspec/name");
        name.and_then(Value::as_str)
            .unwrap_or("python3")
            .to_string()
    }

    /// Clears what every cell printed.
    pub fn clear_all_outputs(&mut self) {
        self.runs.retain(|run| !run.done);
        for run in &mut self.runs {
            run.filed = (json!([]), Value::Null);
            run.last = run.filed.clone();
        }
        self.unsaved = true;
        let Some(cells) = self.json["cells"].as_array_mut() else {
            return;
        };
        for cell in cells.iter_mut().filter(|c| c.get("outputs").is_some()) {
            cell["outputs"] = json!([]);
            cell["execution_count"] = Value::Null;
        }
    }

    /// Clears what a cell last printed, as it starts again.
    pub fn clear_outputs(&mut self, cell: usize) {
        if let Some(cell) = self.cell_mut(cell) {
            cell.insert("outputs".to_string(), json!([]));
        }
    }

    /// Adds something a running cell printed or drew, joining text to the text before it.
    pub fn add_output(&mut self, cell: usize, output: Value) {
        let list = (self.cell_mut(cell)).and_then(|c| c.get_mut("outputs")?.as_array_mut());
        let Some(list) = list else {
            return;
        };
        let stream = |value: &Value| value["output_type"] == "stream";
        if let Some(last) = list.last_mut()
            && stream(last)
            && stream(&output)
            && last["name"] == output["name"]
        {
            let text = joined(last.get("text")) + &joined(output.get("text"));
            last["text"] = json!(text);
            return;
        }
        list.push(output);
    }

    /// Notes the number a cell ran as.
    pub fn set_count(&mut self, cell: usize, count: Option<u64>) {
        if let Some(cell) = self.cell_mut(cell) {
            cell.insert("execution_count".to_string(), json!(count));
        }
    }

    /// A cell to change, if there's one at this place and it's one at all.
    fn cell_mut(&mut self, cell: usize) -> Option<&mut serde_json::Map<String, Value>> {
        self.json["cells"].get_mut(cell)?.as_object_mut()
    }

    fn cells(&self) -> &[Value] {
        self.json["cells"].as_array().map_or(&[], Vec::as_slice)
    }

    /// The text the page edits.
    pub fn page(&self) -> String {
        let mut out = String::new();
        for (index, cell) in self.cells().iter().enumerate() {
            if !readable(cell) {
                out.push_str(&format!("<!-- cell {index} text -->\n{UNREADABLE}\n\n"));
                continue;
            }
            let source = joined(cell.get("source"));
            let source = source.trim_end();
            if cell.get("cell_type").and_then(Value::as_str) == Some("code") {
                let language = &self.language;
                out.push_str(&format!(
                    "<!-- cell {index} code -->\n```{language}\n{source}\n```\n\n"
                ));
            } else {
                out.push_str(&format!("<!-- cell {index} text -->\n{source}\n\n"));
            }
        }
        out
    }

    /// What a cell printed and drew when it last ran.
    pub fn outputs(&self, cell: usize) -> Vec<Output> {
        self.outputs_for(cell, true)
    }

    /// Use the kernel's text alternative on consoles. Avoid decoding
    /// the picture entirely when this client cannot display it.
    pub fn outputs_for(&self, cell: usize, pictures: bool) -> Vec<Output> {
        self.raw(cell)
            .iter()
            .filter_map(|value| output_of(value, pictures))
            .collect()
    }

    fn raw(&self, cell: usize) -> &[Value] {
        self.cells()
            .get(cell)
            .and_then(|c| c.get("outputs"))
            .and_then(Value::as_array)
            .map_or(&[], Vec::as_slice)
    }

    /// Keep a picture's raw position even when an output before it wasn't readable.
    /// No base64 or pixels have to be read to send the notebook's words.
    pub fn alternatives(&self, cell: usize) -> impl Iterator<Item = (Shown, Option<u32>)> + '_ {
        self.raw(cell).iter().enumerate().filter_map(|(i, value)| {
            let shown = cut(output_of(value, false)?);
            let picture = match value["output_type"].as_str()? {
                "stream" | "error" => None,
                _ => image(value).and_then(|_| u32::try_from(i).ok()),
            };
            Some((shown, picture))
        })
    }

    /// Only the worker decodes this one visible output. Bound the encoded bytes
    /// before making a copy, including the case of a list of base64 lines.
    pub fn encoded_picture(&self, cell: usize, output: usize, limit: usize) -> Option<String> {
        let data = image(self.raw(cell).get(output)?)?;
        let size = match data {
            Value::String(s) => s.len(),
            Value::Array(lines) => lines
                .iter()
                .try_fold(0usize, |n, line| n.checked_add(line.as_str()?.len()))?,
            _ => return None,
        };
        (size <= limit).then(|| joined(Some(data)))
    }

    /// How many cells it has.
    pub fn len(&self) -> usize {
        self.cells().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number a cell last ran as.
    pub fn count(&self, cell: usize) -> Option<u64> {
        self.cells().get(cell)?.get("execution_count")?.as_u64()
    }

    /// The notebook with the page's text in it, as Jupyter writes it.
    pub fn write(&self, page: &str) -> String {
        let mut cells = Vec::new();
        let mut current: Option<(Marker, Vec<&str>)> = None;
        let mut finish = |found: Option<(Marker, Vec<&str>)>| {
            if let Some((mark, lines)) = found {
                let mut cell = self.cell_from(mark, &lines);
                // Only a finished run's results are written, and only by the code that ran:
                // until then the file keeps what the cell had (#304).
                if let Some(run) = self.runs.iter().find(|run| mark.cell == Some(run.cell))
                    && let stands = stands(run, page)
                    && !(run.done && stands)
                    && let Some(cell) = cell.as_object_mut()
                {
                    let kept = if stands { &run.last } else { &run.filed };
                    let (outputs, count) = kept.clone();
                    cell.insert("outputs".to_string(), outputs);
                    cell.insert("execution_count".to_string(), count);
                }
                cells.push(cell);
            }
        };
        for line in page.split('\n') {
            if let Some(mark) = marker(line) {
                finish(current.take());
                current = Some((mark, Vec::new()));
            } else if let Some((_, lines)) = &mut current {
                lines.push(line);
            }
        }
        finish(current.take());
        let mut out = self.json.clone();
        out["cells"] = Value::Array(cells);
        let mut bytes = Vec::new();
        let format = serde_json::ser::PrettyFormatter::with_indent(b" ");
        let mut writer = serde_json::Serializer::with_formatter(&mut bytes, format);
        let written = out.serialize(&mut writer);
        match written {
            Ok(()) => format!("{}\n", String::from_utf8_lossy(&bytes)),
            Err(_) => self.json.to_string(),
        }
    }

    fn cell_from(&self, mark: Marker, lines: &[&str]) -> Value {
        let inside = if mark.code {
            match fences(lines) {
                Some((open, close)) => &lines[open + 1..close],
                None => lines,
            }
        } else {
            lines
        };
        let text = inside.join("\n");
        let source = stored(text.trim_matches('\n'));
        let kept = mark.cell.and_then(|index| self.cells().get(index));
        match kept {
            // Never made into something else: there's no telling what it held.
            Some(cell) if !readable(cell) => cell.clone(),
            Some(cell) => {
                let mut cell = cell.clone();
                cell["source"] = source;
                cell
            }
            None if mark.code => json!({
                "cell_type": "code",
                "execution_count": null,
                "metadata": {},
                "outputs": [],
                "source": source,
            }),
            None => json!({"cell_type": "markdown", "metadata": {}, "source": source}),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub const SAMPLE: &str = r##"{
 "cells": [
  {"cell_type": "markdown", "metadata": {}, "source": ["# Training\n", "\n", "Words.\n"]},
  {"cell_type": "code", "execution_count": 3, "metadata": {"tags": ["x"]},
   "outputs": [
    {"output_type": "stream", "name": "stdout", "text": ["loss 0.5\n", "loss 0.2\n"]},
    {"output_type": "execute_result", "data": {"text/plain": ["42"]}, "metadata": {}, "execution_count": 3},
    {"output_type": "display_data", "data": {"image/png": "iVBORw0KGgo=\n", "text/plain": ["<Figure>"]}, "metadata": {}},
    {"output_type": "error", "ename": "E", "evalue": "v", "traceback": ["\u001b[31mBoom\u001b[0m", "line 2"]}
   ],
   "source": ["import torch\n", "print(1)"]}
 ],
 "metadata": {"kernelspec": {"language": "python", "name": "python3"}},
 "nbformat": 4, "nbformat_minor": 5
}"##;

    #[test]
    fn a_notebook_reads_as_a_page() {
        let notebook = Notebook::read(SAMPLE).unwrap();
        let page = notebook.page();
        assert!(page.contains("# Training"));
        assert!(
            page.contains("```python\nimport torch\nprint(1)\n```"),
            "{page}"
        );
        assert_eq!(marker("<!-- cell 1 code -->").unwrap().cell, Some(1));
        assert!(marker("<!-- cell 1 code -->").unwrap().code);
        assert!(!marker("<!-- cell 0 text -->").unwrap().code);
    }

    #[test]
    fn picture_numbers_skip_unreadable_outputs_without_decoding_or_losing_their_words() {
        let n = Notebook::read(r#"{"cells":[{"outputs":[{}, {"output_type":"display_data","data":{"image/jpeg":["ab","cd"],"text/plain":"plot"}}]}]}"#).unwrap();
        let (shown, index) = n.alternatives(0).next().unwrap();
        assert_eq!(index, Some(1));
        assert_eq!(shown.output, Output::Text("plot".into()));
        assert_eq!(n.encoded_picture(0, 1, 3), None);
        assert_eq!(n.encoded_picture(0, 1, 4).as_deref(), Some("abcd"));
    }

    #[test]
    fn outputs_come_out_in_order_without_terminal_colours() {
        let notebook = Notebook::read(SAMPLE).unwrap();
        let outputs = notebook.outputs(1);
        assert_eq!(outputs[0], Output::Text("loss 0.5\nloss 0.2\n".to_string()));
        assert_eq!(outputs[1], Output::Text("42".to_string()));
        assert!(matches!(outputs[2], Output::Image(_)));
        assert_eq!(
            notebook.outputs_for(1, false)[2],
            Output::Text("<Figure>".into())
        );
        assert_eq!(outputs[3], Output::Error("Boom\nline 2".to_string()));
        assert_eq!(notebook.count(1), Some(3));
    }

    #[test]
    fn nothing_changed_is_nothing_lost() {
        let notebook = Notebook::read(SAMPLE).unwrap();
        let again: Value = serde_json::from_str(&notebook.write(&notebook.page())).unwrap();
        let original: Value = serde_json::from_str(SAMPLE).unwrap();
        assert_eq!(
            again["cells"][1]["outputs"],
            original["cells"][1]["outputs"]
        );
        assert_eq!(
            again["cells"][1]["metadata"],
            original["cells"][1]["metadata"]
        );
        assert_eq!(
            joined(Some(&again["cells"][0]["source"])),
            "# Training\n\nWords."
        );
        assert_eq!(again["nbformat_minor"], 5);
    }

    #[test]
    fn an_edit_reaches_its_cell_and_a_new_cell_is_added() {
        let notebook = Notebook::read(SAMPLE).unwrap();
        let page = notebook.page().replace("print(1)", "print(2)");
        let page = format!("{page}{}\n", new_code_cell("python"));
        let page = page.replace("```python\n\n```", "```python\nx = 1\n```");
        let written: Value = serde_json::from_str(&notebook.write(&page)).unwrap();
        let cells = written["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 3);
        assert_eq!(joined(Some(&cells[1]["source"])), "import torch\nprint(2)");
        assert_eq!(cells[1]["outputs"].as_array().unwrap().len(), 4);
        assert_eq!(joined(Some(&cells[2]["source"])), "x = 1");
        assert_eq!(cells[2]["cell_type"], "code");
    }

    #[test]
    fn a_cell_run_again_replaces_what_it_printed() {
        let mut notebook = Notebook::read(SAMPLE).unwrap();
        notebook.clear_outputs(1);
        let line = |text: &str| json!({"output_type": "stream", "name": "stdout", "text": text});
        notebook.add_output(1, line("one\n"));
        notebook.add_output(1, line("two\n"));
        notebook.set_count(1, Some(9));
        assert_eq!(
            notebook.outputs(1),
            [Output::Text("one\ntwo\n".to_string())]
        );
        assert_eq!(notebook.count(1), Some(9));
        let written: Value = serde_json::from_str(&notebook.write(&notebook.page())).unwrap();
        assert_eq!(written["cells"][1]["execution_count"], 9);
    }

    /// A cell that can't be read keeps its JSON when the notebook is saved, and nothing asked of
    /// it, or of a cell that isn't there, ends Cellix (#304).
    #[test]
    fn a_cell_that_cant_be_read_is_kept_and_never_ends_cellix() {
        let text = r##"{"cells": [42, {"cell_type": "markdown", "source": 42},
            {"cell_type": "code", "source": ["a", 1]}, {"cell_type": "code"},
            {"cell_type": "markdown", "metadata": {}, "source": ["words"]}], "nbformat": 4}"##;
        let mut notebook = Notebook::read(text).unwrap();
        let before: Value = serde_json::from_str(text).unwrap();
        let page = notebook.page().replace("words", "other words");
        let after: Value = serde_json::from_str(&notebook.write(&page)).unwrap();
        for cell in 0..4 {
            assert_eq!(after["cells"][cell], before["cells"][cell]);
        }
        assert_eq!(joined(after["cells"][4].get("source")), "other words");
        for cell in [0, 1, 9] {
            notebook.clear_outputs(cell);
            notebook.add_output(cell, json!({"output_type": "stream", "text": "x"}));
            notebook.set_count(cell, Some(1));
            notebook.outputs(cell);
        }
        notebook.clear_all_outputs();
    }

    #[test]
    fn a_notebook_is_checked_cell_by_cell() {
        assert_eq!(Notebook::check(SAMPLE), Ok(()));
        assert_eq!(Notebook::check(r#"{"cells": [], "nbformat": 4}"#), Ok(()));
        for (text, why) in [
            (r#"{"cells": []}"#, "nbformat"),
            (r#"{"nbformat": 4}"#, "list of cells"),
            (r#"{"cells": [42], "nbformat": 4}"#, "cells[0] isn't"),
            (
                r#"{"cells": [{"cell_type": "chart", "source": ""}], "nbformat": 4}"#,
                "cell_type",
            ),
            (
                r#"{"cells": [{"cell_type": "raw", "source": 42}], "nbformat": 4}"#,
                "source",
            ),
            (
                r#"{"cells": [{"cell_type": "raw", "source": [42]}], "nbformat": 4}"#,
                "source",
            ),
            (
                r#"{"cells": [{"cell_type": "raw"}], "nbformat": 4}"#,
                "source",
            ),
        ] {
            let said = Notebook::check(text).unwrap_err();
            assert!(said.contains(why), "{text}: {said}");
        }
    }

    #[test]
    fn something_else_is_not_a_notebook() {
        assert!(Notebook::read("{}").is_err());
        assert!(Notebook::read("not json").is_err());
    }

    /// A result kept with unsaved edits goes back only into its own cell: known by an id no
    /// other cell has, still of code, with the results the file had then. One that has gone, or
    /// was replaced by a cell of the same code, takes nothing (#322).
    #[test]
    fn a_kept_result_goes_back_only_into_its_own_cell() {
        let cell = |id: &str, kind: &str, outputs: Value| {
            json!({"cell_type": kind, "id": id, "metadata": {}, "source": "one()",
                "outputs": outputs, "execution_count": null})
        };
        let book = |cells: Vec<Value>| {
            let json = json!({"cells": cells, "metadata": {}, "nbformat": 4, "nbformat_minor": 5});
            Notebook::read(&json.to_string()).unwrap()
        };
        let kept = KeptResult {
            cell: 0,
            id: Some("a".to_string()),
            code: "one()".to_string(),
            filed: (json!([]), Value::Null),
            outputs: json!([{"output_type": "stream", "name": "stdout", "text": "kept"}]),
            count: json!(3),
        };
        let puts = |mut book: Notebook, kept: &KeptResult, same_file: bool| {
            let page = book.page();
            let kept = [kept.clone()];
            let fits = book.unplaced(&kept, &page, same_file).is_empty();
            let put = book.put_kept(&kept, &page, same_file);
            assert_eq!((put, put), (fits, book.unsaved()));
            put.then(|| book.write(&page))
        };
        let own = || cell("a", "code", json!([]));
        let printed = puts(book(vec![own()]), &kept, true).unwrap();
        assert!(printed.contains("kept"));
        // Its place in the file is another's now: it's found by its id.
        let moved = book(vec![cell("b", "code", json!([])), own()]);
        let there: Value = serde_json::from_str(&puts(moved, &kept, false).unwrap()).unwrap();
        assert_eq!(there["cells"][0]["outputs"], json!([]));
        assert_eq!(there["cells"][1]["execution_count"], 3);
        for (cells, what) in [
            (
                vec![cell("b", "code", json!([]))],
                "another cell of the same code",
            ),
            (vec![cell("a", "markdown", json!([]))], "one of text"),
            (vec![own(), own()], "two with its id"),
            (
                vec![cell(
                    "a",
                    "code",
                    json!([{"output_type": "stream", "text": "newer"}]),
                )],
                "it has run since",
            ),
        ] {
            assert_eq!(puts(book(cells), &kept, false), None, "{what}");
        }
        // Without an id it's known by its place alone, so only in the file as it was.
        let nameless = KeptResult { id: None, ..kept };
        assert!(puts(book(vec![own()]), &nameless, true).is_some());
        assert_eq!(puts(book(vec![own()]), &nameless, false), None);
    }
}
