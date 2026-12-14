//! Ask Compass: a question about a project, answered by an agent from what Compass reads
//! and the project's own files, so nobody has to ask an agent for the same status again.
//!
//! The question is kept in the project's log as it's asked (`compass_question`). An agent
//! answers it from the Brief's facts, which carry the project's releases, runs, recorded
//! decisions and notes, and from the files it reads, and submits the answer to `cellix
//! compass answer`. It's kept (`compass_answer`) only when it checks as a summary does:
//! every point cites facts by id or the project's files by path, carries no ids or paths
//! itself, and every number it writes is in what it cites, as written there or rounded from
//! it. A number that isn't in a file is refused, with the reason, so the agent can correct
//! it and submit again.
use crate::brief_synthesis::{self, Paragraph};
use crate::compass::{self, Line, brief::Brief};
use serde::{Deserialize, Serialize};
use std::io;
use std::path::Path;

/// The log line a question is kept under, its id the question's.
pub const QUESTION: &str = "compass_question";
/// The log line an answer is kept under, by its question's id.
pub const ANSWER: &str = "compass_answer";
/// The longest question taken, in characters.
pub const QUESTION_MOST: usize = 400;
/// Most points an answer may have.
pub const POINTS_MOST: usize = 8;
/// Fewest and most words an answer may have, over all its points.
pub const WORDS: std::ops::RangeInclusive<usize> = 5..=350;
/// How many questions a project's read carries, newest first.
pub const KEPT: usize = 20;

/// What an agent answering a question is told to do: the rest comes from `cellix compass
/// ask --question <id>`, so the facts and the rules are always the current ones.
pub fn task(id: &str) -> String {
    format!(
        "Answer the person's question about this project for Compass: run `cellix compass ask \
         --question {id}` and do exactly what it says."
    )
}

/// An answer as it's kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answered {
    pub by: String,
    pub at: u64,
    /// The evidence revision it was written from: an answer from an older one says so.
    pub revision: String,
    pub points: Vec<String>,
    /// What each point cites: fact ids or the project's files.
    pub evidence: Vec<Vec<String>>,
}

/// A question asked of Compass, with its answer once one is kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub id: String,
    pub question: String,
    pub by: String,
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answer: Option<Answered>,
}

/// What an agent submits.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Submission {
    /// The question's id, as the prompt gives it.
    pub question: String,
    pub revision: String,
    pub points: Vec<Paragraph>,
}

/// Keeps a question in the project's log, and gives its id.
pub fn ask(root: &Path, question: &str, by: &str) -> io::Result<String> {
    let question = question.split_whitespace().collect::<Vec<_>>().join(" ");
    if question.is_empty() {
        return Err(io::Error::other("Ask a question in words."));
    }
    if question.chars().count() > QUESTION_MOST {
        return Err(io::Error::other(format!(
            "Keep the question under {QUESTION_MOST} characters."
        )));
    }
    let id = crate::todos::mint_id();
    compass::record(
        root,
        &Line {
            kind: QUESTION.into(),
            at: crate::todos::now(),
            id: id.clone(),
            title: question,
            by: if by.trim().is_empty() {
                compass::YOU.into()
            } else {
                by.chars().take(80).collect()
            },
            ..Default::default()
        },
    )?;
    Ok(id)
}

/// The questions in a project's log, newest first, each with its latest answer.
pub fn asked(lines: &[Line]) -> Vec<Asked> {
    let mut all: Vec<Asked> = Vec::new();
    for line in lines {
        match line.kind.as_str() {
            QUESTION if !all.iter().any(|a| a.id == line.id) => all.push(Asked {
                id: line.id.clone(),
                question: line.title.clone(),
                by: line.by.clone(),
                at: line.at,
                answer: None,
            }),
            ANSWER => {
                if let (Some(asked), Ok(answer)) = (
                    all.iter_mut().find(|a| a.id == line.id),
                    serde_json::from_str::<Answered>(&line.why),
                ) {
                    asked.answer = Some(answer);
                }
            }
            _ => {}
        }
    }
    all.reverse();
    all.truncate(KEPT);
    all
}

/// The question `key` names: its id, or a prefix of one that names no other.
pub fn find<'a>(asked: &'a [Asked], key: &str) -> Option<&'a Asked> {
    if let Some(found) = asked.iter().find(|a| a.id == key) {
        return Some(found);
    }
    let mut found = asked.iter().filter(|a| a.id.starts_with(key));
    match (found.next(), found.next()) {
        (Some(one), None) if !key.is_empty() => Some(one),
        _ => None,
    }
}

/// Whether an answer holds up: one to `POINTS_MOST` points, within `WORDS`, each citing
/// facts or the project's files, with no ids or paths in its words and every number in what
/// it cites.
pub fn check(brief: &Brief, root: &Path, points: &[(String, Vec<String>)]) -> Result<(), String> {
    if points.is_empty() || points.len() > POINTS_MOST {
        return Err(format!("Answer in one to {POINTS_MOST} points."));
    }
    let words: usize = points
        .iter()
        .map(|(text, _)| text.split_whitespace().count())
        .sum();
    if !WORDS.contains(&words) {
        return Err(format!(
            "The answer has {words} words; write {} to {}.",
            WORDS.start(),
            WORDS.end()
        ));
    }
    for (text, evidence) in points {
        brief_synthesis::check_block(brief, Some(root), text, evidence)?;
    }
    Ok(())
}

/// Checks a submitted answer against the project as it reads now, and keeps it.
pub fn save(project: &compass::Project, by: &str, data: &[u8]) -> io::Result<Answered> {
    let submission: Submission = serde_json::from_slice(data).map_err(|e| {
        io::Error::other(format!(
            "Give {{\"question\", \"revision\", \"points\": [{{\"text\", \"evidence\"}}]}} as \
             the prompt says: {e}"
        ))
    })?;
    let lines = compass::load(&project.root);
    let asked = asked(&lines);
    let Some(question) = find(&asked, &submission.question) else {
        return Err(io::Error::other(format!(
            "No question has the id “{}”.",
            submission.question
        )));
    };
    let brief = compass::brief::read(project);
    let revision = brief_synthesis::revision(&brief);
    if submission.revision != revision {
        return Err(io::Error::other(format!(
            "The evidence changed. Run `cellix compass ask --question {}` again and answer \
             from what it gives.",
            question.id
        )));
    }
    let points: Vec<(String, Vec<String>)> = submission
        .points
        .into_iter()
        .map(|p| {
            let mut seen = std::collections::BTreeSet::new();
            let evidence = p.evidence.into_iter().filter(|e| seen.insert(e.clone()));
            (p.text.trim().to_string(), evidence.collect())
        })
        .collect();
    check(&brief, &project.root, &points).map_err(io::Error::other)?;
    let answered = Answered {
        by: by.chars().take(80).collect(),
        at: crate::todos::now(),
        revision,
        points: points.iter().map(|(t, _)| t.clone()).collect(),
        evidence: points.into_iter().map(|(_, e)| e).collect(),
    };
    let data = serde_json::to_string(&answered)?;
    if data.len() > brief_synthesis::MAX_BYTES {
        return Err(io::Error::other(
            "The answer is over 32 KiB: keep it short.",
        ));
    }
    compass::record(
        &project.root,
        &Line {
            kind: ANSWER.into(),
            at: answered.at,
            id: question.id.clone(),
            by: answered.by.clone(),
            why: data,
            ..Default::default()
        },
    )?;
    Ok(answered)
}

/// What an agent answering `question` is told: what to answer from, the rules Compass
/// checks, how to submit, and the facts with their ids.
pub fn prompt(project: &compass::Project, brief: &Brief, question: &Asked) -> String {
    let revision = brief_synthesis::revision(brief);
    let mut out = format!(
        "The person asked Compass about {}: “{}”\n\n\
         Answer it for them, as you would if they had asked you in a chat, but only from \
         evidence: the facts below, which Compass reads from the project's commits, releases, \
         changelog, decision and progress files, notes and runs, and the project's own files \
         (its plans, progress notes, reviews, results), which you should read where the \
         question needs them. For \"why\", give the reason recorded where the decision was \
         made, and say plainly when no reason was recorded. For \"where are we\", say what's \
         done, what's under way and what's next against the plan.\n\n\
         The rules (Compass checks them, and refuses an answer that breaks one):\n\
         - One to {POINTS_MOST} points of plain prose, no markdown, {} to {} words in all. \
         The first point answers the question in a sentence or two.\n\
         - Each point cites what it rests on: ids of the facts below, or paths of the \
         project's files you read, relative to its folder (such as docs/PLAN.md), one to \
         twelve.\n\
         - Every number you write must be in what that point cites, as written there or \
         rounded from it. Never estimate, compute or invent a number, a date or a result: if \
         it isn't in a file, say it isn't recorded.\n\
         - No ids, hashes or file paths in the prose: the citations carry them.\n\
         - Say what's unconfirmed or unknown. Tell facts from your interpretation.\n\n\
         Submit it on standard input, in this project's folder:\n\n\
         cellix compass answer <<'JSON'\n\
         {{\"question\":\"{}\",\"revision\":\"{revision}\",\n \
         \"points\":[{{\"text\":\"The answer, plainly.\",\"evidence\":[\"counts\",\"docs/PLAN.md\"]}}]}}\n\
         JSON\n\n\
         If it's refused, the error says why: fix that and submit again. If it says the \
         evidence changed, run `cellix compass ask --question {}` again. Once it's accepted, \
         say so in one line; the person reads the answer in Compass.\n\n",
        project.name,
        question.question,
        WORDS.start(),
        WORDS.end(),
        question.id,
        question.id,
    );
    out.push_str("Facts (id: text):\n");
    for fact in &brief.facts {
        out.push_str(&format!(
            "- {}: {}\n",
            fact.id,
            fact.text.replace('\n', " ")
        ));
    }
    // A decision taken where it was made is linked to what the work after it changed, so a
    // question about why a file is as it is can be answered from it.
    let linked: Vec<&compass::Event> = project
        .events
        .iter()
        .filter(|e| !e.files.is_empty() || !e.commits.is_empty())
        .collect();
    if !linked.is_empty() {
        out.push_str(
            "\nWhat the work after each decision changed (by the decision's fact id; read \
             the files and cite them too):\n",
        );
        for event in linked {
            let mut said = format!("- note:{}:", event.id);
            if !event.files.is_empty() {
                said.push_str(&format!(" files {}", event.files.join(", ")));
            }
            if !event.commits.is_empty() {
                said.push_str(&format!("; commits {}", event.commits.join(", ")));
            }
            out.push_str(&said);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compass::{Kind, Tracked};

    fn project(root: &Path) -> compass::Project {
        compass::read(&Tracked::new(root, Kind::Product), crate::todos::now())
    }

    /// A question is kept as it's asked; an answer is kept only when every point cites
    /// facts or the project's files and every number is in what it cites, and then it's
    /// read back with its question. A number not in a file is refused, saying which.
    #[test]
    fn an_answer_cites_the_projects_facts_and_files_and_refuses_a_number_not_in_them() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(
            root.join("docs/PLAN.md"),
            "# Plan\n\n## M8.7 Sync\n\nSync is 3 of 5 steps done; the retry loop is next.\n",
        )
        .unwrap();
        let id = ask(root, "  Where are we on M8.7? ", "you").unwrap();
        let read = project(root);
        let brief = compass::brief::read(&read);
        let revision = brief_synthesis::revision(&brief);
        let asked = asked(&compass::load(root));
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].question, "Where are we on M8.7?");
        assert!(asked[0].answer.is_none());
        let prompt = prompt(&read, &brief, &asked[0]);
        assert!(prompt.contains("Where are we on M8.7?"), "{prompt}");
        assert!(
            prompt.contains(&revision) && prompt.contains("counts:"),
            "{prompt}"
        );

        let submit = |text: &str, evidence: &[&str]| {
            let data = serde_json::json!({"question": id, "revision": revision,
                "points": [{"text": text, "evidence": evidence}]});
            save(&read, "Claude Code", data.to_string().as_bytes())
        };
        // Seven isn't in the plan.
        let refused = submit(
            "Sync is 7 of 5 steps done, and the retry loop is next.",
            &["docs/PLAN.md"],
        )
        .unwrap_err()
        .to_string();
        assert!(refused.contains("“7”"), "{refused}");
        // Uncited.
        assert!(submit("Sync is well along, with the retry loop next.", &[]).is_err());
        // An id in the prose.
        assert!(submit("See docs/PLAN.md for where sync is.", &["docs/PLAN.md"]).is_err());
        let answered = submit(
            "Sync is 3 of 5 steps done, and the retry loop is next.",
            &["docs/PLAN.md"],
        )
        .unwrap();
        assert_eq!(answered.by, "Claude Code");
        let asked = super::asked(&compass::load(root));
        let answer = asked[0].answer.as_ref().expect("kept with its question");
        assert_eq!(answer.points, answered.points);
        assert_eq!(answer.evidence, vec![vec!["docs/PLAN.md".to_string()]]);
        // An answer to a question nobody asked, or from older evidence, isn't kept.
        let data = serde_json::json!({"question": "nope", "revision": revision,
            "points": [{"text": "Sync is next.", "evidence": ["counts"]}]});
        assert!(save(&read, "x", data.to_string().as_bytes()).is_err());
        let data = serde_json::json!({"question": id, "revision": "brief-v2-old",
            "points": [{"text": "Sync is next in line.", "evidence": ["counts"]}]});
        let stale = save(&read, "x", data.to_string().as_bytes())
            .unwrap_err()
            .to_string();
        assert!(stale.contains("evidence changed"), "{stale}");
        assert!(ask(root, "   ", "you").is_err());
    }
}
