//! Markdown as an editable Word document, its tracked changes kept as Word's own revisions:
//! an addition is a `<w:ins>` and a deletion a `<w:del>`, so Word's Accept and Reject work on
//! them as on any revision. A `.docx` is a small ZIP of XML parts: the document, its styles,
//! its numbering, and the package's properties, which this writes whole.
//!
//! Headings, paragraphs, bullet and numbered lists, bold, italic, inline code and block
//! quotes are laid out. A table's cells come out as their text, one paragraph a line, and a
//! picture's alt text stands for the picture; nothing is embedded. A change that spans a
//! paragraph break becomes one revision in each paragraph, and one inside a code span is left
//! as it reads, the code span being code.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

use crate::changes::{self, Kind as ChangeKind, Syntax};

/// What author Word shows a revision as.
pub const AUTHOR: &str = "Cellix";

/// Writes `markdown` as a Word document at `path`, with `title` in its properties and its
/// revisions dated `at`, in seconds since 1970. Written whole or not at all.
pub fn write(markdown: &str, title: &str, at: u64, path: &Path) -> io::Result<()> {
    let document = document_xml(markdown, AUTHOR, at);
    let core = core_xml(title, at);
    let package: Vec<(&str, String)> = vec![
        ("[Content_Types].xml", content_types()),
        ("_rels/.rels", root_rels()),
        ("word/document.xml", document),
        ("word/_rels/document.xml.rels", document_rels()),
        ("word/styles.xml", styles()),
        ("word/numbering.xml", numbering()),
        ("docProps/core.xml", core),
        ("docProps/app.xml", app()),
    ];
    let fresh = path.with_extension("docx.new");
    let file = fs::File::create(&fresh)?;
    let mut zip = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, text) in package {
        zip.start_file(name, options)?;
        zip.write_all(text.as_bytes())?;
    }
    zip.finish()?;
    fs::rename(&fresh, path)
}

/// The main part, `word/document.xml`: the report's paragraphs and its changes as revisions.
pub fn document_xml(markdown: &str, author: &str, at: u64) -> String {
    let paras = paragraphs(markdown);
    let mut ids = 1;
    let date = timestamp(at);
    let mut body = String::new();
    for para in &paras {
        paragraph(&mut body, para, author, &date, &mut ids);
    }
    // An empty document still needs a paragraph Word can put a caret in.
    if paras.is_empty() {
        body.push_str("<w:p/>");
    }
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\">\
         <w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>\
         </w:body></w:document>"
    )
}

/// What a run is: the words as they stand, one an edit adds, or one it takes away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunKind {
    Plain,
    Insert,
    Delete,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look {
    bold: bool,
    italic: bool,
    code: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Run {
    kind: RunKind,
    text: String,
    look: Look,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    Normal,
    Heading(u8),
    Quote,
    Code,
    List { ordered: bool, level: u8 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Para {
    style: Style,
    runs: Vec<Run>,
}

/// The report as paragraphs, each with runs of plain, inserted and deleted words.
fn paragraphs(markdown: &str) -> Vec<Para> {
    let mut paras: Vec<Para> = Vec::new();
    let mut open: Option<Para> = None;
    let mut lists: Vec<bool> = Vec::new();
    let mut quote = 0usize;
    let mut bold = 0usize;
    let mut italic = 0usize;
    let mut code_block = false;

    let begin = |open: &mut Option<Para>, style: Style| {
        if open.is_none() {
            *open = Some(Para {
                style,
                runs: Vec::new(),
            });
        }
    };
    let flush = |open: &mut Option<Para>, paras: &mut Vec<Para>| {
        if let Some(para) = open.take()
            && !para.runs.is_empty()
        {
            paras.push(para);
        }
    };
    let style_now = |lists: &[bool], quote: usize, code_block: bool| {
        if code_block {
            Style::Code
        } else if let Some(&ordered) = lists.last() {
            Style::List {
                ordered,
                level: lists.len().saturating_sub(1).min(2) as u8,
            }
        } else if quote > 0 {
            Style::Quote
        } else {
            Style::Normal
        }
    };

    let parser = Parser::new_ext(markdown, Options::empty());
    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                flush(&mut open, &mut paras);
                let level = match level {
                    HeadingLevel::H1 => 1,
                    HeadingLevel::H2 => 2,
                    _ => 3,
                };
                open = Some(Para {
                    style: Style::Heading(level),
                    runs: Vec::new(),
                });
            }
            Event::End(TagEnd::Heading(_)) => flush(&mut open, &mut paras),
            Event::Start(Tag::Paragraph) => {
                // A list item's own paragraph is begun at the item, and a loose list's inner
                // paragraph belongs to it.
                if open.is_none() {
                    let style = style_now(&lists, quote, code_block);
                    begin(&mut open, style);
                }
            }
            Event::End(TagEnd::Paragraph) => flush(&mut open, &mut paras),
            Event::Start(Tag::List(ordered)) => lists.push(ordered.is_some()),
            Event::End(TagEnd::List(_)) => {
                lists.pop();
            }
            Event::Start(Tag::Item) => {
                flush(&mut open, &mut paras);
                let style = style_now(&lists, quote, code_block);
                open = Some(Para {
                    style,
                    runs: Vec::new(),
                });
            }
            Event::End(TagEnd::Item) => {
                flush(&mut open, &mut paras);
            }
            Event::Start(Tag::BlockQuote(_)) => quote += 1,
            Event::End(TagEnd::BlockQuote(_)) => quote = quote.saturating_sub(1),
            Event::Start(Tag::CodeBlock(_)) => {
                flush(&mut open, &mut paras);
                code_block = true;
                let style = style_now(&lists, quote, true);
                begin(&mut open, style);
            }
            Event::End(TagEnd::CodeBlock) => {
                flush(&mut open, &mut paras);
                code_block = false;
            }
            Event::Start(Tag::Strong) => bold += 1,
            Event::End(TagEnd::Strong) => bold = bold.saturating_sub(1),
            Event::Start(Tag::Emphasis) => italic += 1,
            Event::End(TagEnd::Emphasis) => italic = italic.saturating_sub(1),
            Event::Text(text) => {
                let style = style_now(&lists, quote, code_block);
                begin(&mut open, style);
                let look = Look {
                    bold: bold > 0,
                    italic: italic > 0,
                    code: code_block,
                };
                if let Some(para) = &mut open {
                    runs(&mut para.runs, &text, look);
                }
            }
            Event::Code(text) => {
                let style = style_now(&lists, quote, code_block);
                begin(&mut open, style);
                let look = Look {
                    bold: bold > 0,
                    italic: italic > 0,
                    code: true,
                };
                if let Some(para) = &mut open {
                    runs(&mut para.runs, &text, look);
                }
            }
            Event::SoftBreak => {
                if let Some(para) = &mut open {
                    para.runs.push(Run {
                        kind: RunKind::Plain,
                        text: " ".to_string(),
                        look: Look::default(),
                    });
                }
            }
            Event::HardBreak => {
                if let Some(para) = &mut open {
                    para.runs.push(Run {
                        kind: RunKind::Plain,
                        text: "\n".to_string(),
                        look: Look::default(),
                    });
                }
            }
            Event::TaskListMarker(done) => {
                let style = style_now(&lists, quote, code_block);
                begin(&mut open, style);
                if let Some(para) = &mut open {
                    para.runs.push(Run {
                        kind: RunKind::Plain,
                        text: if done { "☑ " } else { "☐ " }.to_string(),
                        look: Look::default(),
                    });
                }
            }
            _ => {}
        }
    }
    flush(&mut open, &mut paras);
    paras
}

/// Adds a text's words as runs, its CriticMarkup changes becoming revisions. A Markdown
/// emphasis may stop and start a run's look between one run and the next, so runs are added,
/// not merged.
fn runs(into: &mut Vec<Run>, text: &str, look: Look) {
    let found = changes::find(text, Syntax::Critic);
    let chars: Vec<char> = text.chars().collect();
    let slice = |from: usize, to: usize| -> String { chars[from..to].iter().collect() };
    let mut at = 0;
    for change in found {
        if change.start > at {
            into.push(Run {
                kind: RunKind::Plain,
                text: slice(at, change.start),
                look,
            });
        }
        match change.kind {
            ChangeKind::Insert => into.push(Run {
                kind: RunKind::Insert,
                text: change.new.clone(),
                look,
            }),
            ChangeKind::Delete => into.push(Run {
                kind: RunKind::Delete,
                text: change.old.clone(),
                look,
            }),
            ChangeKind::Replace => {
                into.push(Run {
                    kind: RunKind::Delete,
                    text: change.old.clone(),
                    look,
                });
                into.push(Run {
                    kind: RunKind::Insert,
                    text: change.new.clone(),
                    look,
                });
            }
        }
        at = change.end;
    }
    if at < chars.len() {
        into.push(Run {
            kind: RunKind::Plain,
            text: slice(at, chars.len()),
            look,
        });
    }
}

/// One paragraph, its runs wrapped in the revision each belongs to.
fn paragraph(out: &mut String, para: &Para, author: &str, date: &str, ids: &mut u32) {
    out.push_str("<w:p>");
    let style = match para.style {
        Style::Normal => None,
        Style::Heading(1) => Some("Heading1"),
        Style::Heading(2) => Some("Heading2"),
        Style::Heading(_) => Some("Heading3"),
        Style::Quote => Some("Quote"),
        Style::Code => Some("Code"),
        Style::List { .. } => Some("ListParagraph"),
    };
    if style.is_some() || matches!(para.style, Style::List { .. }) {
        out.push_str("<w:pPr>");
        if let Some(style) = style {
            out.push_str(&format!("<w:pStyle w:val=\"{style}\"/>"));
        }
        if let Style::List { ordered, level } = para.style {
            let num = if ordered { 2 } else { 1 };
            out.push_str(&format!(
                "<w:numPr><w:ilvl w:val=\"{level}\"/><w:numId w:val=\"{num}\"/></w:numPr>"
            ));
        }
        out.push_str("</w:pPr>");
    }
    let mut at = 0;
    while at < para.runs.len() {
        let kind = para.runs[at].kind;
        if kind == RunKind::Plain {
            run(out, &para.runs[at], false);
            at += 1;
            continue;
        }
        let tag = if kind == RunKind::Insert {
            "ins"
        } else {
            "del"
        };
        let id = *ids;
        *ids += 1;
        out.push_str(&format!(
            "<w:{tag} w:id=\"{id}\" w:author=\"{}\" w:date=\"{date}\">",
            escape(author)
        ));
        while at < para.runs.len() && para.runs[at].kind == kind {
            run(out, &para.runs[at], kind == RunKind::Delete);
            at += 1;
        }
        out.push_str(&format!("</w:{tag}>"));
    }
    out.push_str("</w:p>");
}

/// One run, its words split at a line break, and a deleted run's into `<w:delText>`.
fn run(out: &mut String, run: &Run, deleted: bool) {
    if run.text.is_empty() {
        return;
    }
    out.push_str("<w:r>");
    if run.look.bold || run.look.italic || run.look.code {
        out.push_str("<w:rPr>");
        if run.look.bold {
            out.push_str("<w:b/>");
        }
        if run.look.italic {
            out.push_str("<w:i/>");
        }
        if run.look.code {
            out.push_str("<w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/>");
        }
        out.push_str("</w:rPr>");
    }
    let tag = if deleted { "delText" } else { "t" };
    let mut first = true;
    for part in run.text.split('\n') {
        if !first {
            out.push_str("<w:br/>");
        }
        first = false;
        if !part.is_empty() {
            out.push_str(&format!(
                "<w:{tag} xml:space=\"preserve\">{}</w:{tag}>",
                escape(part)
            ));
        }
    }
    out.push_str("</w:r>");
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// `at` as Word writes a revision's date: `2026-11-28T14:44:00Z`.
pub fn timestamp(at: u64) -> String {
    let days = i64::try_from(at / 86_400).unwrap_or(i64::MAX);
    let rest = at % 86_400;
    let (year, month, day) = civil(days);
    let hour = rest / 3600;
    let minute = rest % 3600 / 60;
    let second = rest % 60;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// The civil date `days` after 1970-01-01, as Howard Hinnant's days-to-civil.
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    (y, m as u32, d as u32)
}

fn content_types() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
     <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
     <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
     <Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
     <Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
     <Override PartName=\"/word/numbering.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml\"/>\
     <Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>\
     <Override PartName=\"/docProps/app.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.extended-properties+xml\"/>\
     </Types>"
        .to_string()
}

fn root_rels() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
     <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
     <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/>\
     <Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>\
     </Relationships>"
        .to_string()
}

fn document_rels() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
     <Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>\
     <Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/numbering\" Target=\"numbering.xml\"/>\
     </Relationships>"
        .to_string()
}

fn styles() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
     <w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii=\"Calibri\" w:hAnsi=\"Calibri\"/>\
     <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>\
     <w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"259\" w:lineRule=\"auto\"/></w:pPr>\
     </w:pPrDefault></w:docDefaults>\
     <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/>\
     <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
     <w:rPr><w:b/><w:sz w:val=\"36\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/>\
     <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
     <w:rPr><w:b/><w:sz w:val=\"30\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Heading3\"><w:name w:val=\"heading 3\"/>\
     <w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>\
     <w:rPr><w:b/><w:sz w:val=\"26\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Quote\"><w:name w:val=\"Quote\"/>\
     <w:basedOn w:val=\"Normal\"/><w:rPr><w:i/></w:rPr>\
     <w:pPr><w:ind w:left=\"720\"/></w:pPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"Code\"><w:name w:val=\"Code\"/>\
     <w:basedOn w:val=\"Normal\"/>\
     <w:rPr><w:rFonts w:ascii=\"Consolas\" w:hAnsi=\"Consolas\"/></w:rPr></w:style>\
     <w:style w:type=\"paragraph\" w:styleId=\"ListParagraph\"><w:name w:val=\"List Paragraph\"/>\
     <w:basedOn w:val=\"Normal\"/></w:style>\
     </w:styles>"
        .to_string()
}

fn numbering() -> String {
    let levels = |fmt: &str, text: &str| {
        (0..3)
            .map(|level| {
                format!(
                    "<w:lvl w:ilvl=\"{level}\"><w:start w:val=\"1\"/>\
                     <w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/>\
                     <w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"360\"/>\
                     </w:pPr></w:lvl>",
                    left = 720 * (level + 1)
                )
            })
            .collect::<String>()
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:abstractNum w:abstractNumId=\"0\">{}</w:abstractNum>\
         <w:abstractNum w:abstractNumId=\"1\">{}</w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
         <w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>\
         </w:numbering>",
        levels("bullet", "•"),
        levels("decimal", "%1.")
    )
}

fn core_xml(title: &str, at: u64) -> String {
    let when = timestamp(at);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">\
         <dc:title>{}</dc:title><dc:creator>{AUTHOR}</dc:creator>\
         <cp:lastModifiedBy>{AUTHOR}</cp:lastModifiedBy>\
         <dcterms:created xsi:type=\"dcterms:W3CDTF\">{when}</dcterms:created>\
         <dcterms:modified xsi:type=\"dcterms:W3CDTF\">{when}</dcterms:modified>\
         </cp:coreProperties>",
        escape(title)
    )
}

fn app() -> String {
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
     <Application>Cellix</Application></Properties>"
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    /// A short report with a heading, a paragraph whose words an agent changed, a list and a
    /// deletion: the edits Word's Accept and Reject must settle.
    const REPORT: &str = "\
# Methods

The study sampled {~~24~>36~~} plots after the {++spring++} recount.

- North: 18 plots
- South: 18 plots

**Note:** the {--old--} table stands.
";

    /// The words a reader sees with every revision accepted, or with every one rejected, read
    /// from the document part: plain text and insertions stand, deletions don't; or plain text
    /// and deletions stand, insertions don't.
    fn revised_words(xml: &str, accept: bool) -> String {
        let mut out = String::new();
        let (mut ins, mut del) = (0usize, 0usize);
        let mut at = 0;
        while let Some(open) = xml[at..].find('<') {
            let start = at + open;
            let Some(close) = xml[start..].find('>') else {
                break;
            };
            let end = start + close;
            let tag = &xml[start + 1..end];
            at = end + 1;
            if tag == "/w:ins" {
                ins = ins.saturating_sub(1);
            } else if tag == "/w:del" {
                del = del.saturating_sub(1);
            } else if tag == "w:ins" || tag.starts_with("w:ins ") {
                ins += 1;
            } else if tag == "w:del" || tag.starts_with("w:del ") {
                del += 1;
            } else if tag == "/w:p" {
                out.push('\n');
            } else if tag.starts_with("w:t") || tag.starts_with("w:delText") {
                let deleted = tag.starts_with("w:delText");
                if tag.ends_with('/') {
                    continue;
                }
                let closer = if deleted { "</w:delText>" } else { "</w:t>" };
                let from = end + 1;
                let to = xml[from..].find(closer).map_or(from, |i| from + i);
                at = to + closer.len();
                let include = if accept {
                    !deleted && del == 0
                } else {
                    (deleted && del > 0) || (!deleted && ins == 0)
                };
                if include {
                    out.push_str(&unescape(&xml[from..to]));
                }
            }
        }
        out
    }

    fn unescape(text: &str) -> String {
        text.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&amp;", "&")
    }

    /// The package holds every part Word needs, and the document part is the report: a heading
    /// styled as one, the change as an insertion and a deletion by Cellix, the list numbered,
    /// and the bold words bold. Accepting the revisions leaves the corrected report; rejecting
    /// them leaves the report as it was.
    #[test]
    fn a_word_package_holds_the_report_and_its_changes_as_revisions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("report.docx");
        write(REPORT, "Methods", 0, &path).unwrap();
        let file = fs::File::open(&path).unwrap();
        let mut zip = zip::ZipArchive::new(file).unwrap();
        for part in [
            "[Content_Types].xml",
            "_rels/.rels",
            "word/document.xml",
            "word/_rels/document.xml.rels",
            "word/styles.xml",
            "word/numbering.xml",
            "docProps/core.xml",
            "docProps/app.xml",
        ] {
            assert!(zip.by_name(part).is_ok(), "{part} is in the package");
        }
        let mut document = String::new();
        zip.by_name("word/document.xml")
            .unwrap()
            .read_to_string(&mut document)
            .unwrap();
        assert!(
            document.contains("<w:pStyle w:val=\"Heading1\"/>"),
            "{document}"
        );
        assert!(document.contains("<w:b/>"), "the note is bold");
        assert!(document.contains("<w:numId w:val=\"1\"/>"), "a bullet list");
        assert_eq!(document.matches("<w:ins ").count(), 2, "{document}");
        assert_eq!(document.matches("<w:del ").count(), 2, "{document}");
        assert!(document.contains("w:author=\"Cellix\""));
        assert!(document.contains("w:date=\"1970-01-01T00:00:00Z\""));
        assert!(document.contains("<w:delText"), "a deletion is Word's");
        // What the reader sees with every change settled, each way.
        let accepted = revised_words(&document, true);
        assert!(
            accepted.contains("The study sampled 36 plots after the spring recount."),
            "{accepted}"
        );
        assert!(accepted.contains("the  table stands."), "{accepted}");
        let rejected = revised_words(&document, false);
        assert!(
            rejected.contains("The study sampled 24 plots after the  recount."),
            "{rejected}"
        );
        assert!(rejected.contains("the old table stands."), "{rejected}");
    }

    /// A report without a change exports as plain runs: nothing is a revision that Word would
    /// ask about.
    #[test]
    fn a_report_without_changes_has_no_revisions() {
        let xml = document_xml("# Plain\n\nAll of it stands.\n", AUTHOR, 0);
        assert!(!xml.contains("<w:ins "), "{xml}");
        assert!(!xml.contains("<w:del "), "{xml}");
        assert!(xml.contains("All of it stands."), "{xml}");
    }

    /// A revision's date is Word's own: a UTC date and time, not a local clock.
    #[test]
    fn revision_dates_are_written_in_utc() {
        assert_eq!(timestamp(0), "1970-01-01T00:00:00Z");
        assert_eq!(timestamp(1_700_000_000), "2023-11-14T22:13:20Z");
    }
}
