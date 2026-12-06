//! The Brief's summary, written by an agent from the evidence Compass gathers.
//!
//! Compass reads the facts deterministically (`compass::brief::read`); an available agent
//! turns them into a short narrative. A narrative is kept only when it checks against those
//! facts: each paragraph cites the facts it rests on, by id, and every number it writes
//! appears in what it cites. The older form, a selection of findings in reading order,
//! is still accepted.
use crate::compass::{self, Line, Tracked, brief::Brief};
use serde::{Deserialize, Serialize};
use std::io;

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

#[derive(Debug)]
pub enum Submission {
    Selection(Selection),
    Narrative(Narrative),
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
        _ => Err(io::Error::other(
            "Give \"version\": 2 with \"paragraphs\", as `cellix compass brief prompt` says.",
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
}

impl Saved {
    pub fn written(&self) -> bool {
        self.version >= 2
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

/// Whether one paragraph holds up against the current facts: it cites some, each exists,
/// it carries no ids itself, and every number in it is in what it cites.
pub fn check_paragraph(brief: &Brief, text: &str, evidence: &[String]) -> Result<(), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("A paragraph is empty.".into());
    }
    if text.chars().count() > 1600 {
        return Err("A paragraph is over 1600 characters: keep each short.".into());
    }
    if evidence.is_empty() || evidence.len() > 12 {
        return Err(format!(
            "Each paragraph cites one to twelve fact ids; this one cites {}: “{}”",
            evidence.len(),
            clip(text)
        ));
    }
    let mut cited = String::new();
    for id in evidence {
        let Some(fact) = brief.facts.iter().find(|f| &f.id == id) else {
            return Err(format!("No fact has the id “{id}”."));
        };
        cited.push_str(&fact.text);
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
    if let Some(number) = numbers(text).into_iter().find(|n| !known.contains(n)) {
        return Err(format!(
            "“{number}” isn't in the facts this paragraph cites: “{}”. Cite the fact it comes from, or leave the number out.",
            clip(text)
        ));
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

pub fn current(brief: &Brief, saved: &Saved) -> bool {
    if saved.revision != revision(brief) || saved.evidence.len() != saved.narrative.len() {
        return false;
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
            if current(&brief, &saved) {
                return Some(saved);
            }
        } else if historical.is_none() {
            if saved.written() && saved.evidence.len() == saved.narrative.len() {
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
        "Write the Compass Brief's summary for {}, a {kind} project. The person who owns it \
         reads this first, to understand in under a minute what the project has achieved, \
         what it has learned, what was decided and deliberately not pursued and why, what \
         remains unvalidated, and what to do next. Compass shows the facts and the \
         recommendations beneath it, so synthesize: what the facts mean together, not a list \
         of them.\n\n",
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
        "\nRules (Compass checks them, and refuses a summary that breaks one):\n\
         - {} to {} words in all (aim for 150 to 300), in two to five short paragraphs of plain \
         prose. No headings, lists, or markdown. The last paragraph names the three to five \
         most valuable next actions.\n\
         - Each paragraph cites the ids of the facts below that it rests on, one or more.\n\
         - Every number you write must appear, exactly as written there, in a fact that \
         paragraph cites. Never estimate, round, compute or invent a number, a result or a \
         citation; if a number you want isn't in the facts, leave it out and say what is \
         unknown.\n\
         - No ids, hashes, file paths or commit subjects in the prose: they are what the \
         citations are for. Say things in plain words.\n\
         - Say plainly what is unvalidated, unconfirmed or missing. Tell facts from your \
         interpretation.\n\
         - You may read the project's files to understand the facts, but write only what the \
         facts support.\n\n",
        WORDS.start(),
        WORDS.end()
    ));
    out.push_str(&format!(
        "Submit it on standard input to `cellix compass brief synthesize`, in this project's \
         folder, as JSON:\n\n\
         cellix compass brief synthesize <<'JSON'\n\
         {{\"version\":2,\"revision\":\"{}\",\"paragraphs\":[\n  \
         {{\"text\":\"First paragraph.\",\"evidence\":[\"counts\",\"decisions-and-trade-offs\"]}},\n  \
         {{\"text\":\"Next paragraph.\",\"evidence\":[\"…\"]}}\n]}}\n\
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
            "Every number you write must appear",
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
        assert!(current(&compass::brief::read(&read), &shown));
        assert_eq!(shown.narrative[0], BODY);

        // A routine change (a to-do) doesn't make it stale.
        crate::todos::add(dir.path(), "Tidy the plots", "you", "you", None, "").unwrap();
        let read = compass::read(&tracked, 10_000);
        assert!(current(
            &compass::brief::read(&read),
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
        assert!(!current(&compass::brief::read(&read), &earlier));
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

    #[test]
    fn numbers_are_read_as_written() {
        assert_eq!(
            numbers("2.5% of 1,200 on 2026-12-06 v0.27.1 at 8h in tmp2x, 0.27.1"),
            ["2.5", "1200", "2026", "12", "6", "0.27.1"]
        );
    }
}
