//! Which jobs may be stopped, and why not where one may not (#381). It's worked out from a reading
//! and what's known of each process, by one function for the row and for the order alike, and any
//! doubt is a no.

use std::path::{Component, Path};

use super::found::cellixs;
use super::stop::{Plan, Seen, Tool, builds, tool};
use super::*;

/// The names of those that run a script, without a version. What one runs can be an agent, and
/// its name says nothing of that.
const INTERPRETERS: [&str; 12] = [
    "bun", "deno", "java", "node", "nodejs", "npm", "npx", "perl", "php", "pypy", "python", "ruby",
];

/// The job under `top`, of the session at `(at, n)`: what a stop of it is agreed to and asks to
/// end, or the first reason there's none. The session's own come before what's wrong with the
/// job, and that before a doubt somewhere else.
pub(super) fn to_stop(
    now: &Reading,
    found: &Found,
    whose: &Owners,
    (at, n): (usize, usize),
    top: &Proc,
    children: &Children,
    clues: &dyn Clues,
) -> Result<Plan, Why> {
    clues.may_stop()?;
    let session = &found.places[at].sessions[n];
    let mine = Whose::Session(at, n);
    // That it's under the session's program now, not that it once was or that something names it.
    let there = now.above(top).any(|over| over.id == session.program);
    let host = session.host.filter(|_| session.proven && there);
    let host = host.ok_or(Why::Unconfirmed)?;
    let line = itself(now, session, children);
    let told = line.last().is_some_and(|last| match &session.kind[..] {
        // A shell's tab, whose jobs are what it runs. Of any other program it isn't known what
        // under it is its own.
        COMMAND => is_shell(&last.name),
        kind => last.name == kind,
    });
    if !told {
        return Err(Why::AgentUnsure);
    }
    let own = under(top, children);
    if own.iter().any(|p| cellixs(p) || !whose.is(p, mine)) {
        return Err(Why::Cellix);
    }
    if line.iter().any(|l| own.iter().any(|p| p.id == l.id)) {
        return Err(Why::AgentUnsure);
    }
    let home = clues.home();
    let mut plan = Plan {
        agreed: Vec::new(),
        builds: Vec::new(),
        ends: Vec::new(),
    };
    for id in [host, session.program] {
        plan.agreed.push(clues.seen(id).ok_or(Why::Doubt)?);
    }
    let mut files = HashMap::new();
    for proc in &own {
        let seen = clues.seen(proc.id).ok_or(Why::Unknown)?;
        let known = tool(&seen.file, home.as_deref()).ok_or_else(|| why_not(&seen.file))?;
        files.insert(proc.id, (seen, known));
    }
    // The build of this job's a compiler is under, with nothing but compilers between the two.
    let build_of = |proc: &Proc| {
        let mut over = Some(proc).filter(|proc| proc.id != top.id);
        while let Some(at) = over.and_then(|proc| now.parent(proc)) {
            let (seen, known) = files.get(&at.id)?;
            if *known != Tool::Compiler {
                return builds(&seen.file).then_some(seen);
            }
            over = Some(at).filter(|at| at.id != top.id);
        }
        None
    };
    for proc in &own {
        let (seen, known) = &files[&proc.id];
        // A build starts one compiler after another: those are agreed to as its group. Any other
        // compiler is a command somebody gave, and named as one.
        let build = (*known == Tool::Compiler).then_some(proc);
        match build.and_then(|proc| build_of(proc)) {
            Some(build) if !plan.builds.contains(build) => plan.builds.push(build.clone()),
            Some(_) => {}
            None => plan.agreed.push(seen.clone()),
        }
        plan.ends.push(seen.clone());
    }
    // What a silent host runs may be under this one, for all that's known.
    let whole = |place: &Place| {
        let proven = place.sessions.iter().all(|session| session.proven);
        place.whole && place.unknown.is_empty() && !place.unproven && proven
    };
    let nobodys = whose
        .whose
        .values()
        .any(|w| matches!(w, Whose::Unknown(_) | Whose::Unplaced));
    let all = found.whole && now.whole && now.unread.is_empty() && !nobodys;
    if !all || !found.places.iter().all(whole) {
        return Err(Why::Doubt);
    }
    Ok(plan)
}

/// What to say of a program that runs `file`, which is no known tool.
fn why_not(file: &Path) -> Why {
    let name = file.file_name().and_then(|name| name.to_str());
    let Some(name) = name else {
        return Why::Unknown;
    };
    let plain = name.to_lowercase();
    let plain = plain.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.' || c == '-');
    if INTERPRETERS.contains(&plain) {
        return Why::Interpreter(plain.to_string());
    }
    // Cargo's tests, and only for the words: they're no known tool either way.
    let built = (file.components()).any(|part| part == Component::Normal("target".as_ref()));
    let tests = file.parent().and_then(Path::file_name);
    if built && tests.is_some_and(|folder| folder == "deps") {
        return Why::Tests;
    }
    Why::Unknown
}

/// What the question says of `plan`: the names of the files that run, each once, in the order
/// they'd be asked, and the builds whose compilers end with them.
pub(super) fn ends(plan: &Plan, offer: u64) -> Ends {
    let names = |of: &mut dyn Iterator<Item = &Seen>| {
        let mut names: Vec<String> = Vec::new();
        for seen in of {
            let name = seen.file.file_name().unwrap_or_default();
            let name = name.to_string_lossy().into_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        names
    };
    let mut named = (plan.ends.iter()).filter(|seen| plan.agreed.contains(seen));
    Ends {
        offer,
        names: names(&mut named),
        compilers_of: names(&mut plan.builds.iter()),
        processes: plan.ends.len(),
    }
}
