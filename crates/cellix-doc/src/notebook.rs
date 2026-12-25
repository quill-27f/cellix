//! A Jupyter notebook as a page. Its cells become Markdown that edits like any other page,
//! with a hidden line above each saying which cell it is, and saving puts the text back into
//! the JSON beside the outputs it already had. Cells don't run here: that's the kernel's work,
//! and a shell in the side pane can do it.

use base64::Engine;
use serde::Serialize;
use serde_json::{Value, json};

/// What a cell printed or drew.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Output {
    Text(String),
    Error(String),
    Image(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notebook {
    json: Value,
    pub language: String,
    /// Cells waiting for or in the kernel.
    pub running: Vec<usize>,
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
const UNREADABLE: &str =
    "*This cell can't be read here. It stays in the file as it is, whatever is written here.*";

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
            let picture = ["image/png", "image/jpeg"]
                .iter()
                .find_map(|kind| data.get(*kind));
            if let Some(picture) = picture {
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
            running: Vec::new(),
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

    /// The kernel's name, as the notebook gives it.
    pub fn kernel(&self) -> String {
        let name = self.json.pointer("/metadata/kernelspec/name");
        name.and_then(Value::as_str)
            .unwrap_or("python3")
            .to_string()
    }

    /// Clears what every cell printed.
    pub fn clear_all_outputs(&mut self) {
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
        let cell = self.cells().get(cell);
        let outputs = cell
            .and_then(|c| c.get("outputs"))
            .and_then(Value::as_array);
        outputs
            .into_iter()
            .flatten()
            .filter_map(|value| output_of(value, pictures))
            .collect()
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
                cells.push(self.cell_from(mark, &lines));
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
}
