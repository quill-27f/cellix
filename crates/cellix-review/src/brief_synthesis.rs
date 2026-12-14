//! The Brief's summary, written by an agent from the evidence Compass gathers.
//!
//! Compass reads the facts deterministically (`compass::brief::read`); an available agent
//! reads them and the project's own files (its plans, progress notes and reviews) and writes
//! where the project stands, laid out as an agent answers "what's the status?": a bottom
//! line, a section for each deliverable, what blocks it, and what's next (version 3). It's
//! kept only when it checks against what it cites: each block cites facts by id, or files of
//! the project by path, and every number it writes is in what it cites, as written there or
//! rounded from it. The older forms, plain paragraphs citing facts (2) and a selection of
//! findings (1), are still accepted.
use crate::compass::{self, Line, Tracked, brief::Brief};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

pub const MAX_BYTES: usize = 32768;

/// The journal line kind a request for a summary is kept under, by evidence revision, so
/// a revision is asked for once.
pub const REQUEST: &str = "brief_request";

/// What an agent is told to write a summary: the rest comes from `cellix compass brief
/// prompt`, so the instructions and the evidence are always the current ones.
pub const ASK: &str = "Write the Compass Brief's summary for this project: run `cellix compass brief prompt` and do exactly what it says.";

/// Fewest and most words a summary may have, over all its paragraphs: the target is 150
/// to 300, with room either side for a small project and a long one.
pub const WORDS: std::ops::RangeInclusive<usize> = 40..=400;

/// Fewest and most words a status may have, headings and all: the target is 200 to 350.
pub const STATUS_WORDS: std::ops::RangeInclusive<usize> = 60..=500;

/// The most a cited file is read for its numbers.
const FILE_MOST: u64 = 512 * 1024;

/// A selection of findings: the first version, still accepted.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub version: u8,
    pub revision: String,
    /// Zero-based indices into the supplied snapshot's findings, in reading order.
    pub findings: Vec<usize>,
}

/// A written summary: version 2.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Narrative {
    pub version: u8,
    pub revision: String,
    pub paragraphs: Vec<Paragraph>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Paragraph {
    pub text: String,
    /// The ids of the facts it rests on.
    pub evidence: Vec<String>,
}

/// Where the project stands: version 3, laid out as an agent answers "what's the status,
/// where are we against the plan?"
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Status {
    pub version: u8,
    pub revision: String,
    /// Where it stands against the plan and any deadline, and what matters most now.
    pub bottom_line: Paragraph,
    /// One for each deliverable or workstream, then what blocks it and what's next.
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub heading: String,
    pub points: Vec<Paragraph>,
}

#[derive(Debug)]
pub enum Submission {
    Selection(Selection),
    Narrative(Narrative),
    Status(Status),
}

/// Reads a submission by its version.
pub fn parse(data: &[u8]) -> io::Result<Submission> {
    let value: serde_json::Value = serde_json::from_slice(data).map_err(io::Error::other)?;
    match value.get("version").and_then(serde_json::Value::as_u64) {
        Some(1) => serde_json::from_value(value)
            .map(Submission::Selection)
            .map_err(io::Error::other),
        Some(2) => serde_json::from_value(value)
            .map(Submission::Narrative)
            .map_err(io::Error::other),
        Some(3) => serde_json::from_value(value)
            .map(Submission::Status)
            .map_err(io::Error::other),
        _ => Err(io::Error::other(
            "Give \"version\": 3 with \"bottom_line\" and \"sections\", as `cellix compass brief prompt` says.",
        )),
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    /// 2 for a written summary; 0 or 1 for a selection of findings.
    #[serde(default)]
    pub version: u8,
    pub revision: String,
    pub by: String,
    pub at: u64,
    pub narrative: Vec<String>,
    /// For a written summary, the ids of the facts each paragraph cites; for a selection,
    /// the finding's files and source.
    pub evidence: Vec<Vec<String>>,
    /// For a written summary, a digest of the facts each paragraph cites as they read when
    /// it was written: a paragraph whose facts still read so still holds once other
    /// evidence moves on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cited: Vec<String>,
    /// For a status, how each block stands: the first is the bottom line, and each section
    /// opens with its heading on its first point.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layout: Vec<Layout>,
}

/// How a block of a status is laid out.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Layout {
    /// The section this block opens, by its heading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// One of its section's points, drawn as one of a list.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub point: bool,
}

impl Saved {
    pub fn written(&self) -> bool {
        self.version >= 2
    }

    /// A status, laid out in sections, rather than plain paragraphs.
    pub fn status(&self) -> bool {
        self.version >= 3
    }

    /// Each block with how it's laid out: plain paragraphs for a summary before statuses.
    pub fn blocks(&self) -> Vec<(&str, &Layout)> {
        static PLAIN: Layout = Layout {
            heading: None,
            point: false,
        };
        self.narrative
            .iter()
            .enumerate()
            .map(|(i, text)| (text.as_str(), self.layout.get(i).unwrap_or(&PLAIN)))
            .collect()
    }
}

/// The evidence revision: what a summary was written from. It moves when a fact or a
/// comparison changes, or the approved harness record does, and never with the read time,
/// a to-do or a note being confirmed, so a summary isn't asked for again for nothing.
pub fn revision(brief: &Brief) -> String {
    let bytes = serde_json::to_vec(&(&brief.facts, &brief.comparisons))
        .expect("brief fields are serializable");
    let bytes = bytes.iter().chain(
        brief
            .approval_record_digest
            .as_deref()
            .unwrap_or("")
            .as_bytes(),
    );
    let hash = bytes.fold(0xcbf29ce484222325u64, |h, byte| {
        (h ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
    });
    format!("brief-v2-{hash:016x}")
}

fn excerpt(finding: &compass::brief::Finding) -> (String, Vec<String>) {
    let mut sources = finding.evidence.clone();
    if let Some(id) = &finding.source_id {
        sources.push(id.clone());
    }
    (
        format!(
            "{} ({}). {}",
            finding.title, finding.provenance, finding.detail
        ),
        sources,
    )
}

/// The numbers in some words, as written: `2.5%` is `2.5`, `1,200` is `1200`, `06` is `6`.
/// Digits inside a word (`v1`, `C106f`, a folder's `tmp2x`) are part of a name, not a number.
fn numbers(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let glued_before = i > 0 && chars[i - 1].is_alphabetic();
        let mut token = String::new();
        while i < chars.len() {
            let c = chars[i];
            if c.is_ascii_digit() {
                token.push(c);
            } else if matches!(c, '.' | ',') && chars.get(i + 1).is_some_and(char::is_ascii_digit) {
                if c == '.' {
                    token.push('.');
                }
            } else {
                break;
            }
            i += 1;
        }
        if glued_before || chars.get(i).is_some_and(|c| c.is_alphabetic()) {
            continue;
        }
        let token = if token.contains('.') {
            token
        } else {
            let trimmed = token.trim_start_matches('0');
            if trimmed.is_empty() {
                "0".into()
            } else {
                trimmed.into()
            }
        };
        out.push(token);
    }
    out
}

/// Whether `written` is `known` as written, or rounded from it to fewer decimal places, as
/// 0.0383 is from 0.03831275552511215.
fn rounds_to(known: &str, written: &str) -> bool {
    if known == written {
        return true;
    }
    let Some((_, places)) = written.split_once('.') else {
        return false;
    };
    let places = places.len();
    let known_places = known.split_once('.').map_or(0, |(_, p)| p.len());
    known_places > places
        && known
            .parse::<f64>()
            .is_ok_and(|k| format!("{k:.places$}") == written)
}

/// A project file a block cites, read for its numbers: a path inside `root`, relative, to a
/// file. None where it isn't one.
fn cited_file(root: &Path, path: &str) -> Option<String> {
    use std::io::Read;
    let relative = Path::new(path);
    if path.is_empty()
        || relative.is_absolute()
        || relative
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let base = std::fs::canonicalize(root).ok()?;
    let file = std::fs::canonicalize(base.join(relative)).ok()?;
    if !file.starts_with(&base) || !file.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(file)
        .ok()?
        .take(FILE_MOST)
        .read_to_string(&mut text)
        .ok()?;
    Some(text)
}

/// Whether one paragraph holds up against the current facts: it cites some, each exists,
/// it carries no ids itself, and every number in it is in what it cites.
pub fn check_paragraph(brief: &Brief, text: &str, evidence: &[String]) -> Result<(), String> {
    check_block(brief, None, text, evidence)
}

/// Whether one block holds up against what it cites: facts by id and, with `root`, the
/// project's files by path. It cites one to twelve, each there, carries no ids or paths
/// itself, and every number in it is in what it cites, as written or rounded from it.
pub(crate) fn check_block(
    brief: &Brief,
    root: Option<&Path>,
    text: &str,
    evidence: &[String],
) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("A paragraph is empty.".into());
    }
    if text.chars().count() > 1600 {
        return Err("A paragraph is over 1600 characters: keep each short.".into());
    }
    if evidence.is_empty() || evidence.len() > 12 {
        return Err(format!(
            "Each paragraph cites one to twelve fact ids or files; this one cites {}: “{}”",
            evidence.len(),
            clip(text)
        ));
    }
    let mut cited = String::new();
    for id in evidence {
        if let Some(fact) = brief.facts.iter().find(|f| &f.id == id) {
            cited.push_str(&fact.text);
        } else if let Some(file) = root.and_then(|root| cited_file(root, id)) {
            cited.push_str(&file);
        } else if root.is_some() {
            return Err(format!(
                "No fact has the id “{id}”, and no file of the project is at that path."
            ));
        } else {
            return Err(format!("No fact has the id “{id}”."));
        }
        cited.push('\n');
        if id.contains(':') && text.contains(id.as_str()) {
            return Err(format!(
                "Keep ids out of the prose: “{id}” belongs in the paragraph's evidence."
            ));
        }
    }
    if let Some(word) = text
        .split_whitespace()
        .find(|w| compass::brief::looks_like_id(w))
    {
        return Err(format!(
            "Keep hashes, ids and paths out of the prose (“{word}”): cite the fact instead."
        ));
    }
    let known = numbers(&cited);
    if let Some(number) = numbers(text)
        .into_iter()
        .find(|n| !known.iter().any(|k| rounds_to(k, n)))
    {
        return Err(format!(
            "“{number}” isn't in what this cites: “{}”. Cite the fact or file it comes from, or leave the number out.",
            clip(text)
        ));
    }
    Ok(())
}

/// Whether a status holds up: a bottom line, then one to eight sections of one to six
/// points, each with a heading, within `STATUS_WORDS`, each block checked against what it
/// cites, and each heading's numbers in what its points cite.
pub fn check_status(
    brief: &Brief,
    root: &Path,
    blocks: &[(String, Vec<String>)],
    layout: &[Layout],
) -> Result<(), String> {
    if blocks.len() != layout.len() || blocks.is_empty() {
        return Err("Give a bottom line and its sections.".into());
    }
    if layout[0] != Layout::default() {
        return Err("The status opens with its bottom line.".into());
    }
    let mut sections = 0;
    let mut points = 0;
    for (i, l) in layout.iter().enumerate().skip(1) {
        if !l.point {
            return Err("After the bottom line, every block is a section's point.".into());
        }
        if let Some(heading) = &l.heading {
            let heading = heading.trim();
            if heading.is_empty() || heading.chars().count() > 60 || heading.contains('\n') {
                return Err(format!(
                    "Each section's heading is a few words on one line: “{}”",
                    clip(heading)
                ));
            }
            sections += 1;
            points = 0;
        } else if i == 1 {
            return Err("Each section has a heading.".into());
        }
        points += 1;
        if points > 6 {
            return Err("Give each section one to six points.".into());
        }
    }
    if !(1..=8).contains(&sections) {
        return Err("Write one to eight sections after the bottom line.".into());
    }
    let words: usize = blocks
        .iter()
        .map(|(text, _)| text.split_whitespace().count())
        .chain(
            layout
                .iter()
                .filter_map(|l| l.heading.as_ref())
                .map(|h| h.split_whitespace().count()),
        )
        .sum();
    if !STATUS_WORDS.contains(&words) {
        return Err(format!(
            "The status has {words} words; write {} to {} (aim for 200 to 350).",
            STATUS_WORDS.start(),
            STATUS_WORDS.end()
        ));
    }
    for (text, evidence) in blocks {
        check_block(brief, Some(root), text, evidence)?;
    }
    // A heading's numbers, as "Paper 1 (SIGIR 2027)" has, come from what its points cite.
    let mut i = 1;
    while i < layout.len() {
        let heading = layout[i].heading.clone().unwrap_or_default();
        let end = (i + 1..layout.len())
            .find(|&j| layout[j].heading.is_some())
            .unwrap_or(layout.len());
        let cited: Vec<String> = blocks[i..end]
            .iter()
            .flat_map(|(_, e)| e.iter().cloned())
            .collect();
        let mut known = String::new();
        for id in &cited {
            if let Some(fact) = brief.facts.iter().find(|f| &f.id == id) {
                known.push_str(&fact.text);
            } else if let Some(file) = cited_file(root, id) {
                known.push_str(&file);
            }
            known.push('\n');
        }
        let known = numbers(&known);
        if let Some(number) = numbers(&heading)
            .into_iter()
            .find(|n| !known.iter().any(|k| rounds_to(k, n)))
        {
            return Err(format!(
                "“{number}” in the heading “{heading}” isn't in what its points cite."
            ));
        }
        if let Some(word) = heading
            .split_whitespace()
            .find(|w| compass::brief::looks_like_id(w))
        {
            return Err(format!("Keep ids and paths out of headings (“{word}”)."));
        }
        i = end;
    }
    Ok(())
}

fn clip(text: &str) -> String {
    match text.char_indices().nth(80) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_string(),
    }
}

/// Whether a whole summary holds up: one to six paragraphs, within `WORDS`, each checked.
pub fn check(brief: &Brief, paragraphs: &[(String, Vec<String>)]) -> Result<(), String> {
    if paragraphs.is_empty() || paragraphs.len() > 6 {
        return Err("Write one to six paragraphs.".into());
    }
    let words: usize = paragraphs
        .iter()
        .map(|(text, _)| text.split_whitespace().count())
        .sum();
    if !WORDS.contains(&words) {
        return Err(format!(
            "The summary has {words} words; write {} to {} (aim for 150 to 300).",
            WORDS.start(),
            WORDS.end()
        ));
    }
    for (text, evidence) in paragraphs {
        check_paragraph(brief, text, evidence)?;
    }
    Ok(())
}

/// A digest of the facts `ids` as they read now; None where one is gone.
pub fn digest(brief: &Brief, ids: &[String]) -> Option<String> {
    let mut hash = 0xcbf29ce484222325u64;
    for id in ids {
        let fact = brief.facts.iter().find(|f| &f.id == id)?;
        for byte in fact
            .id
            .bytes()
            .chain([0xff])
            .chain(fact.text.bytes())
            .chain([0xfe])
        {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
        }
    }
    Some(format!("{hash:016x}"))
}

fn pairs(saved: &Saved) -> Vec<(String, Vec<String>)> {
    saved
        .narrative
        .iter()
        .cloned()
        .zip(saved.evidence.iter().cloned())
        .collect()
}

pub fn current(brief: &Brief, root: &Path, saved: &Saved) -> bool {
    if saved.revision != revision(brief) || saved.evidence.len() != saved.narrative.len() {
        return false;
    }
    if saved.status() {
        return check_status(brief, root, &pairs(saved), &saved.layout).is_ok();
    }
    if saved.written() {
        return check(brief, &pairs(saved)).is_ok();
    }
    let mut matched = std::collections::BTreeSet::new();
    (1..=5).contains(&saved.narrative.len())
        && saved
            .narrative
            .iter()
            .zip(&saved.evidence)
            .all(|(text, sources)| {
                !sources.is_empty()
                    && brief.findings.iter().enumerate().any(|(index, f)| {
                        let (words, evidence) = excerpt(f);
                        words == *text && evidence == *sources && matched.insert(index)
                    })
            })
}

pub(crate) fn latest(lines: &[Line], project: &compass::Project) -> Option<Saved> {
    let mut records = lines
        .iter()
        .rev()
        .filter(|l| l.kind == "brief_synthesis" && l.why.len() <= MAX_BYTES)
        .filter_map(|l| serde_json::from_str::<Saved>(&l.why).ok());
    let first = records.next()?;
    let brief = compass::brief::read(project);
    let rev = revision(&brief);
    let mut historical = None;
    for mut saved in std::iter::once(first).chain(records) {
        if saved.revision == rev {
            if current(&brief, &project.root, &saved) {
                return Some(saved);
            }
        } else if historical.is_none() {
            if saved.status()
                && saved.evidence.len() == saved.narrative.len()
                && saved.layout.len() == saved.narrative.len()
            {
                // As for a summary: only the blocks whose cited facts read as they did and
                // whose numbers still hold stay. A section whose first point went keeps its
                // heading on the next one kept.
                let mut kept = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                let mut heading = None;
                for (i, ((text, evidence), cited)) in pairs(&saved)
                    .into_iter()
                    .zip(saved.cited.iter())
                    .enumerate()
                {
                    let layout = saved.layout[i].clone();
                    if layout.heading.is_some() {
                        heading = layout.heading.clone();
                    }
                    let facts: Vec<String> = evidence
                        .iter()
                        .filter(|e| brief.facts.iter().any(|f| &f.id == *e))
                        .cloned()
                        .collect();
                    let holds = digest(&brief, &facts).as_ref() == Some(cited)
                        && check_block(&brief, Some(&project.root), &text, &evidence).is_ok();
                    if !holds || (i == 0) != (layout == Layout::default()) {
                        continue;
                    }
                    let layout = Layout {
                        heading: if layout.point { heading.take() } else { None },
                        point: layout.point,
                    };
                    kept.0.push(text);
                    kept.1.push(evidence);
                    kept.2.push(cited.clone());
                    kept.3.push(layout);
                }
                (saved.narrative, saved.evidence, saved.cited, saved.layout) = kept;
            } else if saved.written() && saved.evidence.len() == saved.narrative.len() {
                // An earlier summary stays, marked as earlier, with only the paragraphs
                // whose cited facts still read as they did when it was written: a claim
                // about evidence that has since moved is left out rather than shown stale.
                let kept: Vec<(String, Vec<String>, String)> = pairs(&saved)
                    .into_iter()
                    .zip(saved.cited.iter().cloned())
                    .filter(|((text, evidence), cited)| {
                        digest(&brief, evidence).as_ref() == Some(cited)
                            && check_paragraph(&brief, text, evidence).is_ok()
                    })
                    .map(|((text, evidence), cited)| (text, evidence, cited))
                    .collect();
                saved.narrative = kept.iter().map(|(t, _, _)| t.clone()).collect();
                saved.evidence = kept.iter().map(|(_, e, _)| e.clone()).collect();
                saved.cited = kept.into_iter().map(|(_, _, c)| c).collect();
            } else {
                // A selection can't be checked against evidence that changed: only its
                // time and revision are shown.
                saved.narrative.clear();
                saved.evidence.clear();
            }
            historical = Some(saved);
        }
    }
    historical
}

pub fn save(tracked: &Tracked, by: &str, submission: Submission) -> io::Result<Saved> {
    let now = crate::todos::now();
    let project = compass::read(tracked, now);
    save_project(&project, by, submission)
}

pub fn save_project(
    project: &compass::Project,
    by: &str,
    submission: Submission,
) -> io::Result<Saved> {
    let now = crate::todos::now();
    let brief = compass::brief::read(project);
    let stale = || {
        io::Error::other(
            "The evidence changed. Run `cellix compass brief prompt` again and write from what it gives.",
        )
    };
    let saved = match submission {
        Submission::Status(status) => {
            if status.revision != revision(&brief) {
                return Err(stale());
            }
            let block = |p: Paragraph| {
                let mut seen = std::collections::BTreeSet::new();
                let evidence = p.evidence.into_iter().filter(|e| seen.insert(e.clone()));
                (p.text.trim().to_string(), evidence.collect::<Vec<_>>())
            };
            let mut blocks = vec![block(status.bottom_line)];
            let mut layout = vec![Layout::default()];
            for section in status.sections {
                for (i, point) in section.points.into_iter().enumerate() {
                    blocks.push(block(point));
                    layout.push(Layout {
                        heading: (i == 0).then(|| section.heading.trim().to_string()),
                        point: true,
                    });
                }
            }
            check_status(&brief, &project.root, &blocks, &layout).map_err(io::Error::other)?;
            let facts = |e: &[String]| -> Vec<String> {
                e.iter()
                    .filter(|id| brief.facts.iter().any(|f| &f.id == *id))
                    .cloned()
                    .collect()
            };
            Saved {
                version: 3,
                revision: status.revision,
                by: by.chars().take(80).collect(),
                at: now,
                narrative: blocks.iter().map(|(t, _)| t.clone()).collect(),
                cited: blocks
                    .iter()
                    .map(|(_, e)| digest(&brief, &facts(e)).unwrap_or_default())
                    .collect(),
                evidence: blocks.into_iter().map(|(_, e)| e).collect(),
                layout,
            }
        }
        Submission::Narrative(narrative) => {
            if narrative.revision != revision(&brief) {
                return Err(stale());
            }
            let paragraphs: Vec<(String, Vec<String>)> = narrative
                .paragraphs
                .into_iter()
                .map(|p| {
                    let mut seen = std::collections::BTreeSet::new();
                    let evidence = p.evidence.into_iter().filter(|e| seen.insert(e.clone()));
                    (p.text.trim().to_string(), evidence.collect())
                })
                .collect();
            check(&brief, &paragraphs).map_err(io::Error::other)?;
            Saved {
                version: 2,
                revision: narrative.revision,
                by: by.chars().take(80).collect(),
                at: now,
                narrative: paragraphs.iter().map(|(t, _)| t.clone()).collect(),
                cited: paragraphs
                    .iter()
                    .map(|(_, e)| digest(&brief, e).unwrap_or_default())
                    .collect(),
                evidence: paragraphs.into_iter().map(|(_, e)| e).collect(),
                layout: Vec::new(),
            }
        }
        Submission::Selection(selection) => {
            if selection.version != 1 || selection.revision != revision(&brief) {
                return Err(stale());
            }
            if selection.findings.is_empty() || selection.findings.len() > 5 {
                return Err(io::Error::other("Select one to five findings."));
            }
            let mut seen = std::collections::BTreeSet::new();
            let mut saved = Saved {
                version: 1,
                revision: selection.revision,
                by: by.chars().take(80).collect(),
                at: now,
                narrative: Vec::new(),
                evidence: Vec::new(),
                cited: Vec::new(),
                layout: Vec::new(),
            };
            for index in selection.findings {
                let finding = brief
                    .findings
                    .get(index)
                    .filter(|_| seen.insert(index))
                    .ok_or_else(|| io::Error::other("Unknown or duplicate finding."))?;
                let (words, sources) = excerpt(finding);
                if sources.is_empty() {
                    return Err(io::Error::other(
                        "Each selected finding needs an evidence reference.",
                    ));
                }
                saved.narrative.push(words);
                saved.evidence.push(sources);
            }
            saved
        }
    };
    let data = serde_json::to_string(&saved)?;
    if data.len() > MAX_BYTES {
        return Err(io::Error::other(
            "The summary exceeds the synthesis size limit.",
        ));
    }
    if let Some(previous) = &project.brief_synthesis
        && previous.revision == saved.revision
        && previous.narrative == saved.narrative
        && previous.layout == saved.layout
        && previous.by == saved.by
    {
        return Ok(previous.clone());
    }
    compass::record(
        &project.root,
        &Line {
            kind: "brief_synthesis".into(),
            at: now,
            by: saved.by.clone(),
            id: saved.revision.clone(),
            why: data,
            ..Default::default()
        },
    )?;
    Ok(saved)
}

/// When a summary was last asked for at this evidence revision, if it was: each revision
/// is asked for once, whoever asked.
pub fn requested(lines: &[Line], revision: &str) -> Option<u64> {
    lines
        .iter()
        .rev()
        .find(|l| l.kind == REQUEST && l.id == revision)
        .map(|l| l.at)
}

/// Keeps that a summary was asked of `by` at this revision.
pub fn record_request(root: &std::path::Path, revision: &str, by: &str) -> io::Result<()> {
    compass::record(
        root,
        &Line {
            kind: REQUEST.into(),
            at: crate::todos::now(),
            by: by.chars().take(80).collect(),
            id: revision.into(),
            ..Default::default()
        },
    )
}

/// What an agent writing the summary is told: how to write it for this kind of project,
/// the rules a summary is checked by, how to submit it, and the facts to write from.
/// The title a request Compass made by itself carries, to keep a summary current as the
/// evidence moved: what the day's cap counts.
pub const AUTO: &str = "auto";

/// One day, in milliseconds: the span the cap on summaries written by themselves counts over.
pub const DAY_MS: u64 = 86_400_000;

/// Keeps a request Compass made by itself for a summary of `revision`, by `by`.
pub fn record_auto_request(root: &std::path::Path, revision: &str, by: &str) -> io::Result<()> {
    compass::record(
        root,
        &Line {
            kind: REQUEST.into(),
            at: crate::todos::now(),
            by: by.chars().take(80).collect(),
            id: revision.into(),
            title: AUTO.into(),
            ..Default::default()
        },
    )
}

/// How many requests Compass made by itself at or after `since`: what the person's cap on
/// summaries a day is held to, whichever window made them.
pub fn auto_requests_since(lines: &[Line], since: u64) -> usize {
    lines
        .iter()
        .filter(|l| l.kind == REQUEST && l.title == AUTO && l.at >= since)
        .count()
}

pub fn prompt(project: &compass::Project, brief: &Brief) -> String {
    let modules: Vec<&str> = match &project.harness {
        Some(
            compass::HarnessReport::Proposed { modules, .. }
            | compass::HarnessReport::Approved { modules, .. },
        ) => modules.iter().map(String::as_str).collect(),
        _ => Vec::new(),
    };
    let science = project.kind == compass::Kind::Research || project.research.is_some();
    let publication = modules.contains(&"publication")
        || !modules.contains(&"production")
            && project.research.as_ref().is_some_and(|r| r.paper.is_some());
    let production = modules.contains(&"production");
    let kind = if science { "research" } else { "product" };
    let mut out = format!(
        "Write the Compass Brief's status for {}, a {kind} project. The person who owns it \
         reads it first, to know in under a minute where the project stands against its plan: \
         what is done, what is under way, what blocks it, how ready it is, and what to do \
         next. Write it as you would answer them asking \"what's the status, where are we \
         against the plan, how ready is it?\": concrete and specific, naming each \
         deliverable, where it stands, its deadline where the project has one, and the risks \
         still open.\n\n\
         Read the project first. The facts below are what Compass reads by itself: runs, \
         releases, commits and recorded decisions. The plans, progress notes, reviews and \
         manuscripts in the project's files hold its deliverables, deadlines and where each \
         stands: read them, and cite those you rely on.\n\n",
        project.name
    );
    out.push_str("What to cover, for this project:\n");
    if science {
        out.push_str(
            "- The experiments: how many runs were executed, completed, failed, and are valid \
             to compare.\n\
             - The research questions and hypotheses, and where each stands.\n\
             - The strongest findings the runs support, and the negative or inconclusive ones.\n\
             - Baseline comparisons only where dataset and evaluation protocol match: keep \
             published, reproduced and measured numbers apart, never call a result state of \
             the art for beating a reproduced baseline, and never credit one change with a \
             gain the evidence doesn't isolate. Where nothing is comparable, say why.\n\
             - Approaches discontinued and why; limitations, uncertainty and reproducibility \
             gaps.\n\
             - The next experiments or investigations most worth running.\n",
        );
        if publication {
            out.push_str(
                "- It aims at publication: weigh the contribution, hypothesis validation, \
                 baseline coverage, statistical evidence and the manuscript's state.\n",
            );
        }
        if production {
            out.push_str(
                "- It aims at production: weigh model quality, feasibility, latency, \
                 throughput, memory, cost and the gaps before it can ship.\n",
            );
        }
    } else {
        out.push_str(
            "- The capabilities shipped and accepted, and the journeys a user can now complete.\n\
             - What is implemented but not yet validated, kept apart from what was accepted.\n\
             - The important decisions and trade-offs, and what was deferred or dropped and why.\n\
             - Quality and readiness: risks, blockers and findings that matter.\n\
             - What remains, and the next improvements most worth making.\n",
        );
        if modules.contains(&"ui") {
            out.push_str(
                "- It has a user interface: say what visual and usability validation found.\n",
            );
        }
    }
    out.push_str(&format!(
        "\nIts shape and rules (Compass checks them, and refuses a status that breaks one):\n\
         - The bottom line first: two to four sentences on where the project stands against \
         its plan and any deadline, and the one thing that matters most now.\n\
         - Then one section for each deliverable or workstream (a paper, a release, an area \
         of the product), most important first, each with a short heading and one to six \
         points. Then, where anything blocks progress, a section headed \"Blocking\"; and \
         last, a section headed \"Next\" with the three to five most valuable next actions. \
         One to eight sections in all.\n\
         - Each point is one or two sentences of plain prose, no markdown.\n\
         - {} to {} words in all (aim for 200 to 350).\n\
         - The bottom line and each point cite what they rest on: ids of the facts below, or \
         paths of the project's files you read, relative to its folder (such as \
         docs/PLAN.md), one to twelve.\n\
         - Every number you write must be in what that block cites, as written there or \
         rounded from it (0.0383 from 0.03831275552511215). Never estimate, compute or invent \
         a number, a date, a result or a citation; if a number you want isn't in what you can \
         cite, leave it out and say what is unknown.\n\
         - No ids, hashes, file paths or commit subjects in the prose or the headings: they \
         are what the citations are for. Say things in plain words.\n\
         - Say plainly what is unvalidated, unconfirmed or missing. Tell facts from your \
         interpretation.\n\n",
        STATUS_WORDS.start(),
        STATUS_WORDS.end()
    ));
    out.push_str(&format!(
        "Submit it on standard input to `cellix compass brief synthesize`, in this project's \
         folder, as JSON:\n\n\
         cellix compass brief synthesize <<'JSON'\n\
         {{\"version\":3,\"revision\":\"{}\",\n \
         \"bottom_line\":{{\"text\":\"Where it stands.\",\"evidence\":[\"counts\",\"docs/PLAN.md\"]}},\n \
         \"sections\":[\n  \
         {{\"heading\":\"A deliverable\",\"points\":[{{\"text\":\"Its state.\",\"evidence\":[\"…\"]}}]}},\n  \
         {{\"heading\":\"Next\",\"points\":[{{\"text\":\"The first action.\",\"evidence\":[\"…\"]}}]}}\n]}}\n\
         JSON\n\n\
         If it's refused, the error says why: fix that and submit again. If it says the \
         evidence changed, run `cellix compass brief prompt` again. Once it's accepted, \
         you're done: say so in one line.\n\n",
        revision(brief)
    ));
    out.push_str("Facts (id: text):\n");
    for fact in &brief.facts {
        out.push_str(&format!(
            "- {}: {}\n",
            fact.id,
            fact.text.replace('\n', " ")
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compass::{self, Kind, Tracked};
    use serde_json::json;
    use std::fs;

    fn study() -> (tempfile::TempDir, Tracked) {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for (folder, role, status, value) in [
            ("base", "reproduced_baseline", "done", 0.41),
            ("tuned", "candidate", "done", 0.43),
            ("crashed", "candidate", "failed", 0.0),
        ] {
            fs::create_dir_all(root.join("runs").join(folder)).unwrap();
            fs::write(
                root.join("runs").join(folder).join("results.json"),
                json!({"method": folder, "role": role, "status": status,
                       "dataset": "Catalog", "evaluation_protocol": "Held-out v1",
                       "primary_metric": "recall", "metrics": {"recall": value}})
                .to_string(),
            )
            .unwrap();
        }
        fs::write(
            root.join("runs/reference.json"),
            json!([{"name": "Published encoder", "source": "Table 2", "dataset": "Catalog",
                    "evaluation_protocol": "Held-out v1", "metrics": {"recall": 0.42}}])
            .to_string(),
        )
        .unwrap();
        let tracked = Tracked::new(root, Kind::Research);
        (dir, tracked)
    }

    fn narrative(revision: &str, paragraphs: serde_json::Value) -> Submission {
        parse(
            json!({"version": 2, "revision": revision, "paragraphs": paragraphs})
                .to_string()
                .as_bytes(),
        )
        .unwrap()
    }

    const BODY: &str = "Across 3 recorded runs, 2 completed and 1 failed. The tuned \
        encoder reached a recall of 0.43 against 0.41 for the reproduced baseline under the same \
        protocol, and the published encoder reports 0.42; the gap to the published number is \
        small and its uncertainty is unreported, so no claim of a better method follows yet.";
    const NEXT: &str = "Next, repeat the tuned and baseline runs across paired seeds to see \
        whether the difference holds, find out why the second candidate failed, and confirm the \
        preprocessing matches the published protocol before comparing against it again.";

    /// A written summary is kept when every paragraph cites facts that exist and every
    /// number it writes is in what it cites; one that invents a number, cites nothing,
    /// carries an id in its prose or was written from other evidence is refused. Kept,
    /// it's current until the evidence moves; then the paragraphs that still hold stay,
    /// marked as earlier, and the one whose number moved is left out.
    #[test]
    fn a_written_summary_is_checked_against_the_facts_it_cites() {
        let (dir, tracked) = study();
        let project = compass::read(&tracked, 10_000);
        let brief = compass::brief::read(&project);
        let rev = revision(&brief);
        let ids: Vec<&str> = brief.facts.iter().map(|f| f.id.as_str()).collect();
        assert!(
            ids.contains(&"counts") && ids.contains(&"comparison"),
            "{ids:?}"
        );
        assert!(ids.contains(&"run:tuned") && ids.contains(&"published:published-encoder"));
        let text = prompt(&project, &brief);
        for words in [
            "a research project",
            "published, reproduced and measured",
            "Every number you write must be in what that block cites",
            "\"version\":3",
            &rev,
            "- comparison: On Catalog under Held-out v1",
        ] {
            assert!(text.contains(words), "{words:?} not in:\n{text}");
        }

        let good = json!([
            {"text": BODY, "evidence": ["counts", "comparison"]},
            {"text": NEXT, "evidence": ["candidate-and-comparisons", "comparison"]}
        ]);
        let invented = json!([
            {"text": BODY.replace("0.43", "0.47"), "evidence": ["counts", "comparison"]},
            {"text": NEXT, "evidence": ["experiments"]}
        ]);
        let uncited = json!([
            {"text": BODY, "evidence": []}, {"text": NEXT, "evidence": ["counts"]}
        ]);
        let with_id = json!([
            {"text": format!("{BODY} See runs/tuned/results.json."), "evidence": ["counts", "comparison"]},
            {"text": NEXT, "evidence": ["counts"]}
        ]);
        let unknown = json!([
            {"text": BODY, "evidence": ["counts", "comparison", "run:nowhere"]},
            {"text": NEXT, "evidence": ["counts"]}
        ]);
        for bad in [invented, uncited, with_id, unknown] {
            let refused = save_project(&project, "claude", narrative(&rev, bad.clone()));
            assert!(refused.is_err(), "{bad}");
        }
        assert!(save_project(&project, "claude", narrative("brief-v2-0", good.clone())).is_err());
        let saved = save_project(&project, "claude", narrative(&rev, good)).unwrap();
        assert!(saved.written() && saved.narrative.len() == 2);
        let read = compass::read(&tracked, 10_000);
        let shown = read.brief_synthesis.clone().unwrap();
        assert!(current(&compass::brief::read(&read), &read.root, &shown));
        assert_eq!(shown.narrative[0], BODY);

        // A routine change (a to-do) doesn't make it stale.
        crate::todos::add(dir.path(), "Tidy the plots", "you", "you", None, "").unwrap();
        let read = compass::read(&tracked, 10_000);
        assert!(current(
            &compass::brief::read(&read),
            &read.root,
            read.brief_synthesis.as_ref().unwrap()
        ));

        // A new completed run moves the counts: the first paragraph, which cites them, is
        // left out; the second's facts read as they did, so it stays, as earlier.
        fs::create_dir_all(dir.path().join("runs/again")).unwrap();
        fs::write(
            dir.path().join("runs/again/results.json"),
            json!({"method": "again", "status": "done", "metrics": {"recall": 0.40}}).to_string(),
        )
        .unwrap();
        let read = compass::read(&tracked, 10_000);
        let earlier = read.brief_synthesis.clone().unwrap();
        assert!(!current(&compass::brief::read(&read), &read.root, &earlier));
        assert_eq!(earlier.narrative, [NEXT]);
    }

    /// A request is kept by revision, so each is asked for once.
    #[test]
    fn a_request_is_kept_once_per_revision() {
        let (dir, tracked) = study();
        let project = compass::read(&tracked, 10_000);
        let rev = revision(&compass::brief::read(&project));
        assert!(requested(&compass::load(dir.path()), &rev).is_none());
        record_request(dir.path(), &rev, "Claude Code").unwrap();
        assert!(requested(&compass::load(dir.path()), &rev).is_some());
        assert!(requested(&compass::load(dir.path()), "brief-v2-other").is_none());
    }

    fn status(
        revision: &str,
        bottom: serde_json::Value,
        sections: serde_json::Value,
    ) -> Submission {
        parse(
            json!({"version": 3, "revision": revision, "bottom_line": bottom, "sections": sections})
                .to_string()
                .as_bytes(),
        )
        .unwrap()
    }

    /// A status is laid out as an agent answers "where does it stand?": a bottom line, then
    /// sections of points under headings. It may cite the project's own files, as the plan
    /// that holds the deadline, and round a number from what it cites; it's refused for a
    /// number in neither, a file that isn't the project's, or a heading's number nothing
    /// cites. Kept, it stays current while what it cites still holds.
    #[test]
    fn a_status_cites_facts_and_the_projects_files_and_rounds_their_numbers() {
        let (dir, tracked) = study();
        fs::create_dir_all(dir.path().join("docs")).unwrap();
        let plan = "# Plan\n\nThe paper goes to SIGIR 2027; it is due on 21 January.\n";
        fs::write(dir.path().join("docs/PLAN.md"), plan).unwrap();
        let project = compass::read(&tracked, 10_000);
        let brief = compass::brief::read(&project);
        let rev = revision(&brief);
        let bottom = json!({"text": "The tuned encoder leads the reproduced baseline, 0.43 against \
            0.41, but the paper due on 21 January has no draft yet, and the gap is too small to \
            claim a better method.", "evidence": ["comparison", "docs/PLAN.md"]});
        let sections = |heading: &str, runs: &str, plan_file: &str| {
            json!([
                {"heading": heading, "points": [
                    {"text": "No section of the manuscript is written, so the deadline is the \
                        main risk.", "evidence": [plan_file]}]},
                {"heading": "Experiments", "points": [
                    {"text": format!("Across {runs} recorded runs, 2 completed and 1 failed; the \
                        tuned recall rounds to 0.4."), "evidence": ["counts", "comparison"]}]},
                {"heading": "Next", "points": [
                    {"text": NEXT, "evidence": ["candidate-and-comparisons", "comparison"]}]}
            ])
        };
        let good = sections("Paper (SIGIR 2027)", "3", "docs/PLAN.md");
        for bad in [
            sections("Paper (SIGIR 2027)", "4", "docs/PLAN.md"),
            sections("Paper (SIGIR 2027)", "3", "docs/NOWHERE.md"),
            sections("Paper (SIGIR 2027)", "3", "../PLAN.md"),
            sections("Paper (SIGIR 2028)", "3", "docs/PLAN.md"),
            json!([]),
        ] {
            let refused = save_project(
                &project,
                "claude",
                status(&rev, bottom.clone(), bad.clone()),
            );
            assert!(refused.is_err(), "{bad}");
        }
        let saved = save_project(&project, "claude", status(&rev, bottom, good)).unwrap();
        assert!(saved.status() && saved.narrative.len() == 4);
        let blocks = saved.blocks();
        assert_eq!(blocks[0].1, &Layout::default(), "the bottom line first");
        assert_eq!(blocks[1].1.heading.as_deref(), Some("Paper (SIGIR 2027)"));
        assert!(blocks[1].1.point && blocks[3].1.heading.as_deref() == Some("Next"));
        let read = compass::read(&tracked, 10_000);
        let shown = read.brief_synthesis.clone().unwrap();
        assert!(current(&compass::brief::read(&read), &read.root, &shown));
        // The plan no longer says when it's due: the bottom line's date no longer holds.
        fs::write(dir.path().join("docs/PLAN.md"), "# Plan\n\nSIGIR 2027.\n").unwrap();
        let read = compass::read(&tracked, 10_000);
        assert!(!current(&compass::brief::read(&read), &read.root, &shown));
    }

    #[test]
    fn a_number_may_be_rounded_from_one_cited() {
        assert!(rounds_to("0.03831275552511215", "0.0383"));
        assert!(rounds_to("0.0383", "0.038"));
        assert!(rounds_to("0.0383", "0.0383"));
        assert!(!rounds_to("0.0383", "0.0384"));
        assert!(!rounds_to("0.43", "0.430"), "not more places than it has");
        assert!(
            !rounds_to("37.6", "38"),
            "a whole number is written as it is"
        );
    }

    #[test]
    fn numbers_are_read_as_written() {
        assert_eq!(
            numbers("2.5% of 1,200 on 2026-12-06 v0.27.1 at 8h in tmp2x, 0.27.1"),
            ["2.5", "1200", "2026", "12", "6", "0.27.1"]
        );
    }
}
