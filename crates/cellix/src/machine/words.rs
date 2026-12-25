//! What a job is called on screen: what it runs, and nothing it was given. A command line can
//! hold a password, a key or an address, so nothing of one is shown but a program's name, words
//! from the lists here, and the plain name of a script.

/// What programs are told to do, by words that say no more than that.
const TOLD: [(&str, &[&str]); 12] = [
    (
        "cargo",
        &[
            "bench", "build", "check", "clippy", "doc", "fmt", "install", "nextest", "run", "test",
        ],
    ),
    (
        "git",
        &[
            "clone", "commit", "fetch", "gc", "merge", "pull", "push", "rebase", "status",
        ],
    ),
    (
        "docker",
        &["build", "compose", "exec", "pull", "push", "run"],
    ),
    (
        "podman",
        &["build", "compose", "exec", "pull", "push", "run"],
    ),
    ("npm", &["ci", "install", "run", "start", "test"]),
    ("pnpm", &["build", "dev", "install", "run", "start", "test"]),
    ("yarn", &["build", "dev", "install", "run", "start", "test"]),
    ("bun", &["build", "install", "run", "test"]),
    ("go", &["build", "generate", "run", "test", "vet"]),
    ("uv", &["pip", "run", "sync"]),
    ("next", &["build", "dev", "start"]),
    ("vite", &["build", "dev", "preview"]),
];

/// Those whose `run` is given the name of a script the project keeps.
const SCRIPTED: [&str; 4] = ["npm", "pnpm", "yarn", "bun"];

/// What runs a script it's given first.
const INTERPRETERS: [&str; 12] = [
    "node", "deno", "bun", "ruby", "perl", "php", "sh", "bash", "zsh", "dash", "fish", "ksh",
];

/// More of a name than this says nothing more.
const LONGEST: usize = 40;

/// What a process is called that has the name `name` and was started with `args`, its program
/// first.
pub fn of(name: &str, args: &[String]) -> String {
    // npm and others write what they run over their own first argument, as one.
    let title: Vec<String> = (args.first().into_iter())
        .flat_map(|first| first.split_whitespace())
        .map(str::to_string)
        .collect();
    if title.len() > 1 && TOLD.iter().any(|(program, _)| *program == title[0]) {
        return told(&title[0], &title[1..]).unwrap_or_else(|| title[0].clone());
    }
    let program = program(name, args.first());
    let rest = args.get(1..).unwrap_or_default();
    told(&program, rest)
        .or_else(|| script(&program, rest))
        .unwrap_or(program)
}

/// The program's own name: the system's, or the whole of it where the system cut it short.
fn program(name: &str, first: Option<&String>) -> String {
    let name = name.trim_start_matches('-');
    let whole = (first.and_then(|first| plain(first))).filter(|whole| whole.starts_with(name));
    let shown = whole.unwrap_or_else(|| name.to_string());
    shown.chars().filter(|c| !c.is_control()).collect()
}

/// `program` and what it's told to do, by the first thing it's given that is no option: a word
/// from its list, or the program alone.
fn told(program: &str, rest: &[String]) -> Option<String> {
    let (_, words) = TOLD.iter().find(|(name, _)| *name == program)?;
    let at = rest.iter().position(|a| !a.starts_with(['-', '+']))?;
    let word = words.iter().find(|word| **word == rest[at])?;
    // Only what comes right after: past an option, it could be that option's value.
    let script = (rest.get(at + 1))
        .filter(|_| *word == "run" && SCRIPTED.contains(&program))
        .filter(|script| is_script_name(script));
    Some(match script {
        Some(script) => format!("{program} {word} {script}"),
        None => format!("{program} {word}"),
    })
}

/// An interpreter and the file name of the script it was given first, or the module Python was.
fn script(program: &str, rest: &[String]) -> Option<String> {
    let python = program.to_ascii_lowercase().starts_with("python");
    if !python && !INTERPRETERS.contains(&program) {
        return None;
    }
    let first = rest.first()?;
    if python && first == "-m" {
        let module = plain(rest.get(1)?)?;
        return Some(format!("{program} -m {module}"));
    }
    if first.starts_with('-') {
        return None;
    }
    Some(format!("{program} {}", plain(first)?))
}

/// The file name `path` ends in, where all of it is a plain path: no address, no setting, and
/// nothing that a name of a file seldom has.
fn plain(path: &str) -> Option<String> {
    if path.contains("://") || path.contains(['=', '@', '?']) {
        return None;
    }
    let name = path.rsplit('/').next()?;
    let fine = |c: char| c.is_alphanumeric() || "._-+".contains(c);
    let shown = !name.is_empty() && name.chars().count() <= LONGEST && name.chars().all(fine);
    shown.then(|| name.to_string())
}

/// Whether `name` can be a script's in a project's list: `dev`, `test:unit`.
fn is_script_name(name: &str) -> bool {
    let fine = |c: char| c.is_ascii_alphanumeric() || "-_:".contains(c);
    !name.starts_with('-') && name.len() <= LONGEST && !name.is_empty() && name.chars().all(fine)
}
