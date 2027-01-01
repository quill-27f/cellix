//! What a watched paper's page needs beside its text, for the windows that lay it out: what its
//! project defines, how it numbers and what its references say. The paper's files stay here
//! (docs/plans/client-drawing.md, section 10).

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::rc::Rc;

use cellix_doc::latex::{self, Project};
use cellix_wire::paper::{Counters, MOST_BYTES, Macro, Paper, Theorem};
use cellix_wire::state::ObjectId;

/// A paper as the App has it now: where it is, and its project as it was last read.
pub(crate) struct Read<'a> {
    pub(crate) path: Option<&'a Path>,
    pub(crate) project: Rc<Project>,
}

fn number(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn counters(now: &latex::Counters) -> Counters {
    let mut theorems: Vec<_> = (now.theorems.iter())
        .map(|(name, n)| (name.clone(), number(*n)))
        .collect();
    theorems.sort_unstable();
    Counters {
        algorithms: number(now.algorithms),
        sections: now.sections.map(number),
        equations: number(now.equations),
        figures: number(now.figures),
        tables: number(now.tables),
        theorems,
        appendix: now.appendix,
    }
}

/// Entries in their order, as many as there's room for.
fn fit<T>(all: Vec<T>, room: &mut usize, cost: impl Fn(&T) -> usize) -> Vec<T> {
    let fits = |entry: &T| {
        let cost = 16 + cost(entry);
        let fits = cost <= *room;
        if fits {
            *room -= cost;
        }
        fits
    };
    let mut fits = fits;
    all.into_iter().take_while(|entry| fits(entry)).collect()
}

fn words(all: &HashMap<String, String>, wanted: impl Fn(&str) -> bool) -> Vec<(String, String)> {
    let mut all: Vec<_> = (all.iter())
        .filter(|(key, _)| wanted(key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    all.sort_unstable();
    all
}

pub(super) fn paper(id: ObjectId, now: &Read) -> Paper {
    let project = &*now.project;
    let folder = now.path.and_then(Path::parent);
    let mut room = MOST_BYTES;
    let counted = |c: &Counters| 64 + c.theorems.iter().map(|t| 16 + t.0.len()).sum::<usize>();
    // Only what this file can take in by a path from its own folder.
    let mut after: Vec<_> = (project.after.iter())
        .filter_map(|(path, end)| {
            let named = path.strip_prefix(folder?).ok()?.to_str()?;
            Some((named.replace('\\', "/"), counters(end)))
        })
        .collect();
    after.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut macros: Vec<_> = (project.macros.iter())
        .map(|(key, m)| {
            let made = Macro {
                name: m.name.clone(),
                arguments: number(m.arguments),
                body: m.body.clone(),
            };
            (key.clone(), made)
        })
        .collect();
    macros.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    let mut theorems: Vec<_> = (project.theorems.iter())
        .map(|(name, t)| Theorem {
            name: name.clone(),
            title: t.title.clone(),
            counter: t.counter.clone(),
            numbered: t.numbered,
        })
        .collect();
    theorems.sort_unstable_by(|a, b| a.name.cmp(&b.name));
    let cited: HashSet<&str> = project.cited.iter().map(String::as_str).collect();
    let pair = |p: &(String, String)| p.0.len() + p.1.len();
    Paper {
        id,
        start: (now.path)
            .and_then(|path| project.starts.get(path))
            .map(counters),
        after: fit(after, &mut room, |(name, c)| name.len() + counted(c)),
        macros: fit(macros, &mut room, |(_, m)| m.name.len() + m.body.len())
            .into_iter()
            .map(|(_, made)| made)
            .collect(),
        theorems: fit(theorems, &mut room, |t| {
            t.name.len() + t.title.len() + t.counter.len()
        }),
        labels: fit(words(&project.labels, |_| true), &mut room, pair),
        cited: fit(project.cited.clone(), &mut room, String::len),
        style: project.style.clone(),
        references: fit(
            words(&project.references, |key| cited.contains(key)),
            &mut room,
            pair,
        ),
        // Every entry, cited or not: one may be cited as it's typed.
        citations: fit(words(&project.citations, |_| true), &mut room, pair),
    }
}

/// What a window holds of it.
#[derive(Debug)]
pub(super) struct Told(Rc<Project>);

/// The paper to send where `told` isn't how it is now.
pub(super) fn changed(id: ObjectId, now: &Read, told: &mut Option<Told>) -> Option<Paper> {
    if let Some(Told(held)) = told {
        if Rc::ptr_eq(held, &now.project) {
            return None;
        }
        let same = **held == *now.project;
        *held = now.project.clone();
        if same {
            return None;
        }
    }
    *told = Some(Told(now.project.clone()));
    Some(paper(id, now))
}
