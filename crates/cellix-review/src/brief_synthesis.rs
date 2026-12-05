//! An attached project lead can choose the emphasis of the Brief. All factual prose
//! and numerical comparisons come from the same materialized findings the user sees.
use crate::compass::{self, Line, Tracked, brief::Brief};
use serde::{Deserialize, Serialize};
use std::io;

pub const MAX_BYTES: usize = 32768;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Selection {
    pub version: u8,
    pub revision: String,
    /// Zero-based indices into the supplied snapshot's findings, in reading order.
    pub findings: Vec<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub revision: String,
    pub by: String,
    pub at: u64,
    pub narrative: Vec<String>,
    pub evidence: Vec<Vec<String>>,
}

pub fn revision(brief: &Brief) -> String {
    // This is a material change detector, never an authorization token. Exclude the
    // read time so identical findings and dispositions don't consume another turn.
    let bytes = serde_json::to_vec(&(
        &brief.summary,
        &brief.findings,
        &brief.comparisons,
        &brief.recommendations,
    ))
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
    format!("brief-v1-{hash:016x}")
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

pub fn current(brief: &Brief, saved: &Saved) -> bool {
    let mut matched = std::collections::BTreeSet::new();
    saved.revision == revision(brief)
        && (1..=5).contains(&saved.narrative.len())
        && saved.evidence.len() == saved.narrative.len()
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
            // Historical data remains in the journal. Only expose its timestamp and
            // revision while its claims cannot be verified against current evidence.
            saved.narrative.clear();
            saved.evidence.clear();
            historical = Some(saved);
        }
    }
    historical
}

pub fn save(tracked: &Tracked, by: &str, selection: Selection) -> io::Result<Saved> {
    let now = crate::todos::now();
    let project = compass::read(tracked, now);
    save_project(&project, by, selection)
}

pub fn save_project(
    project: &compass::Project,
    by: &str,
    selection: Selection,
) -> io::Result<Saved> {
    let now = crate::todos::now();
    let brief = compass::brief::read(project);
    if selection.version != 1 || selection.revision != revision(&brief) {
        return Err(io::Error::other(
            "The evidence or schema changed. Read the current Brief before submitting a synthesis.",
        ));
    }
    if selection.findings.is_empty() || selection.findings.len() > 5 {
        return Err(io::Error::other("Select one to five findings."));
    }
    let mut seen = std::collections::BTreeSet::new();
    let mut saved = Saved {
        revision: selection.revision,
        by: by.chars().take(80).collect(),
        at: now,
        narrative: Vec::new(),
        evidence: Vec::new(),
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
    let data = serde_json::to_string(&saved)?;
    if data.len() > MAX_BYTES {
        return Err(io::Error::other(
            "The selected evidence exceeds the synthesis size limit.",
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
