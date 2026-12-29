mod browser_cli;
mod harness_cli;
mod mcp;

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

use cellix::Options;

fn workspace_root(dir: Option<&str>) -> std::io::Result<PathBuf> {
    match dir {
        Some(dir) => dunce::canonicalize(dir),
        None => dunce::canonicalize(std::env::current_dir()?),
    }
}

/// `cellix comments [--take] [dir]` and `cellix open <file> [dir]` talk to a running Cellix.
fn client(request: &str, dir: Option<&str>) -> ExitCode {
    match ask(request, dir) {
        Ok(reply) if reply.starts_with("error:") => {
            eprintln!("cellix: {}", reply.trim_start_matches("error: "));
            ExitCode::FAILURE
        }
        Ok(reply) => {
            println!("{reply}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cellix: no running Cellix for this workspace: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cellix reply`: answers comment `id`, as Cellix shows it (`#12`) or bare. A folder can be
/// served by more than one Cellix, this folder's and its repository's; the one that has the
/// comment takes the reply. Where none has it, says which was asked and which comments are
/// open there, so an agent can answer the right one rather than guess.
fn reply(id: &str, text: &str) -> ExitCode {
    let id = id.trim_start_matches('#');
    if id.parse::<u32>().is_err() {
        eprintln!("cellix: {id:?} isn't a comment's number; `cellix threads` lists them");
        return ExitCode::FAILURE;
    }
    let author = std::env::var("CELLIX_AGENT").unwrap_or_else(|_| "Agent".to_string());
    let line = format!("reply {id} {author}\t{}", cellix_agent::escape(text));
    let Ok(root) = workspace_root(None) else {
        eprintln!("cellix: no running Cellix for this workspace");
        return ExitCode::FAILURE;
    };
    let mut candidates = cellix_agent::hook::sockets(&root);
    candidates.dedup();
    let mut missing = Vec::new();
    let mut failed = None;
    for root in &candidates {
        match cellix_agent::request(root, &line) {
            Ok(answer) if answer.starts_with("error: there's no comment") => {
                let open: Vec<String> = cellix_agent::request(root, "threads")
                    .ok()
                    .and_then(|json| serde_json::from_str::<Vec<cellix_review::Thread>>(&json).ok())
                    .unwrap_or_default()
                    .iter()
                    .map(|thread| format!("#{}", thread.id))
                    .collect();
                missing.push((root.clone(), open));
            }
            Ok(answer) if answer.starts_with("error:") => {
                eprintln!("cellix: {}", answer.trim_start_matches("error: "));
                return ExitCode::FAILURE;
            }
            Ok(answer) => {
                println!("{answer}");
                return ExitCode::SUCCESS;
            }
            Err(error) => failed = Some(error),
        }
    }
    if missing.is_empty() {
        let error = failed.map_or_else(String::new, |e| format!(": {e}"));
        eprintln!("cellix: no running Cellix for this workspace{error}");
        return ExitCode::FAILURE;
    }
    for (root, open) in missing {
        let open = if open.is_empty() {
            "none open".to_string()
        } else {
            format!("open ones are {}", open.join(", "))
        };
        eprintln!(
            "cellix: there's no comment #{id} in the Cellix serving {}; its {open}",
            root.display()
        );
    }
    ExitCode::FAILURE
}

/// Asks the Cellix serving this folder. From a subfolder, that's the repository's root.
fn ask(request: &str, dir: Option<&str>) -> std::io::Result<String> {
    let root = workspace_root(dir)?;
    let mut tried = cellix_agent::hook::sockets(&root).into_iter();
    let first = tried.next().unwrap_or(root);
    tried.fold(cellix_agent::request(&first, request), |answer, next| {
        answer.or_else(|_| cellix_agent::request(&next, request))
    })
}

/// `cellix agent …`: agents starting, messaging and waiting for each other, through the
/// Cellix that has this folder open. Prints what it's told, and ends with its code.
fn agent(args: &[&str]) -> ExitCode {
    use cellix_agent::team::{self, Answer, Asked, Caller, code};
    use std::io::IsTerminal;
    match args {
        ["--skill"] => {
            print!("{}", cellix::plugin::agent_guide());
            return ExitCode::SUCCESS;
        }
        [] | ["--help" | "-h" | "help"] => {
            print!("{}", team::usage());
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let stdin = || {
        let mut text = String::new();
        let _ = std::io::stdin().read_to_string(&mut text);
        text
    };
    let call = match team::parse(args, &cwd, stdin) {
        Ok(call) => call,
        Err(e) => {
            eprintln!("cellix agent: {e}");
            return ExitCode::from(code::USAGE);
        }
    };
    let from = Caller::here(
        |name| std::env::var(name).ok(),
        std::io::stdin().is_terminal(),
    );
    let asked = Asked { from, call };
    let line = format!(
        "agent {}",
        serde_json::to_string(&asked).unwrap_or_default()
    );
    let reply = match ask(&line, None) {
        Ok(reply) => reply,
        Err(_) => {
            eprintln!(
                "cellix agent: no Cellix has this folder open. Open it in Cellix (run cellix \
                 here), then try again."
            );
            return ExitCode::FAILURE;
        }
    };
    let answer: Answer = match serde_json::from_str(&reply) {
        Ok(answer) => answer,
        Err(_) => {
            // A Cellix from before `cellix agent` says it doesn't know the request.
            eprintln!(
                "cellix agent: the Cellix that has this folder open doesn't know this command; \
                 quit and start it again to update it"
            );
            return ExitCode::FAILURE;
        }
    };
    match &answer.out {
        serde_json::Value::Null => {}
        serde_json::Value::String(text) => println!("{text}"),
        out => println!("{out}"),
    }
    if !answer.error.is_empty() {
        eprintln!("cellix agent: {}", answer.error);
    }
    ExitCode::from(answer.code)
}

const USAGE: &str = "\
Usage: cellix [--wait] [files]
  cellix --desktop dark|light|auto FOLDER
  cellix --desktop-pick dark|light|auto FOLDER
  cellix --desktop-attach TOKEN dark|light|auto FOLDER
  cellix --desktop-sessions List live workspace folders and broker identities as JSON
  cellix attach --stdio [--armor] [--runtime TOKEN] [--theme dark|light|auto] FOLDER
                            Relay workspace frames over stdin and stdout. With --runtime
                            only an existing server with that identity can answer.
  cellix serve FOLDER       The folder's workspace server, as clients start it

  cellix ls                 What's running in Cellix on this machine, by folder
  cellix server ls [FOLDER] [--json]
                            Each workspace server, or FOLDER's: folder, version, process, windows,
                            agents, memory, CPU and uptime
  cellix server restart [FOLDER | --all] [--force]
                            Starts the server again from the installed Cellix, keeping
                            unsaved edits and running agents; --force ends one that
                            doesn't answer, losing what it hadn't saved
  cellix server stop [FOLDER | --all] [--yes]
                            Ends the server and what runs in it

  cellix agent run [--name N] [--cwd D] <claude|codex|gemini|command> [task]
                            Starts an agent in the side pane and types its task in
  cellix agent send <name> <text> [--wait] [--force]
                            Messages an agent, once the person isn't typing there
  cellix agent read <name>  What an agent last said
  cellix agent wait <name>  Until it stops working; --children all|any for your own
  cellix agent ls           The agents here, as JSON
  cellix agent stop <name>  Ends an agent
  cellix agent --skill      How agents use these, for an agent to read

  cellix threads            The comments on this project, as JSON
  cellix reply <id> <text>  Answers a comment, beside the document
  cellix reply <id> --suggest <text>
                            Offers a rewrite of the words it's about, to accept
  cellix reply <id> --done <text>
                            Says you did what it asks, and what: the reviewer resolves it
  cellix suggest <file> <line> <kind> <quote> <text>
                            Suggests a comment the reviewer can keep or dismiss
  cellix evidence <file> [what it shows]
                            Attaches proof of this turn's work, as a screenshot
  cellix plan <file>        Holds a plan for review, and prints the verdict
  cellix plan send <machine> [--agent claude|codex|gemini] [file]
                            Carries out the last approved plan on another machine, over SSH
  cellix comments [--take]  Review comments, as JSON
  cellix comments --waiting Everything no agent has had yet, a document's comments too
  cellix open <file>        Opens a file in the running Cellix
  cellix open <url>         Shows a web page in the side pane's browser
  cellix browser --help     Drive a browser tab or start a local preview
  cellix todo add <text> [--parent N] [--owner NAME] [--source S] [--active TEXT]
                            A to-do on the workspace's shared list; prints its number
  cellix todo set <N|id|text> <todo|doing|done>
                            Moves one; on a parent, all its children
  cellix todo active|edit|rm <N|id|text> …
                            Sets the form under way, renames, or removes one
  cellix todo describe <N|id|text> [description…]
                            What it's about, as Markdown; N is its number, 12 or #12.
                            With no words, prints it; \"\" takes it away
  cellix todo show <N|id|text> [--json]
                            One to-do: state, owner, sub-tasks and description
  cellix todo owner <N|id|text> <name|you>
                            Who answers for it: the agent it's given to, or you
  cellix todo list [--json]
                            What is left, as words or JSON
  cellix harness --help     Preview and validate a project harness
  cellix mcp serve --workspace DIR [--share-preview]
                           Share a local workspace identity and optional harness preview
  cellix compass [--json]   Where each tracked project stands, and what needs you
  cellix compass track [<folder>] [--research]
                            Tracks a project; untrack stops
  cellix compass note --kind <kind> <sentence> [--why <reason>]
                            Records why the plan changed, for the person to confirm
  cellix compass confirm|dismiss <id>
                            Your yes or no to an agent's note
  cellix review <link>      Reviews a doc that lives elsewhere, read through Claude Code
  cellix setup [claude|codex|gemini|opencode|copilot|cursor|kiro]
                            Connects an agent
  cellix setup --remove     Disconnects Claude Code
  cellix setup <opencode|copilot|cursor|kiro> --remove
                            Disconnects that agent
";

/// `cellix ls`: each folder with something running in Cellix, stopped with the machine and
/// waiting to be resumed, or open as a workspace, in a Cellix that's running or the last one
/// that was. Cellix started at home offers the same list, less what another Cellix has open.
fn list() -> ExitCode {
    let found = cellix::hold::projects_with_activity();
    if found.is_empty() {
        println!("Nothing is running in Cellix on this machine.");
        return ExitCode::SUCCESS;
    }
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let rows: Vec<(String, String, String)> = found
        .iter()
        .map(|(root, activity)| {
            let name = root.file_name().map_or_else(
                || root.display().to_string(),
                |n| n.to_string_lossy().into(),
            );
            let mut what = activity.running.join(", ");
            if activity.running.is_empty() && activity.stopped.is_empty() {
                what.push_str("open, nothing running");
            }
            if !activity.stopped.is_empty() {
                if !what.is_empty() {
                    what.push_str("; ");
                }
                what.push_str(&format!("stopped: {}", activity.stopped.join(", ")));
            }
            let path = match home.as_deref().and_then(|h| root.strip_prefix(h).ok()) {
                Some(rest) => format!("~/{}", rest.display()),
                None => root.display().to_string(),
            };
            (name, what, path)
        })
        .collect();
    let name_width = rows.iter().map(|r| r.0.chars().count()).max().unwrap_or(0);
    let what_width = rows.iter().map(|r| r.1.chars().count()).max().unwrap_or(0);
    for (name, what, path) in rows {
        println!("{name:<name_width$}  {what:<what_width$}  {path}");
    }
    println!("\nRun cellix in one of these folders to pick it up, or cellix at home to choose.");
    ExitCode::SUCCESS
}

/// `cellix plan <file>` holds a plan until the reviewer decides. It exits 0 on approval,
/// printing the plan if it was edited, and 1 when it's sent back, with what to change.
fn plan(file: &str) -> ExitCode {
    let path = std::path::absolute(file).unwrap_or_else(|_| PathBuf::from(file));
    let reply = match ask(&format!("plan {}", path.display()), None) {
        Ok(reply) => reply,
        Err(e) => {
            eprintln!("cellix: no running Cellix for this workspace: {e}");
            return ExitCode::FAILURE;
        }
    };
    let (verdict, text, handed) = cellix_agent::plan_answer(&reply);
    match verdict.as_str() {
        "approve" => {
            println!("Approved.");
            if let Some(text) = text {
                println!("The reviewer edited the plan to read:\n{text}");
            }
            // Its steps went to the harness's roles: what went where, and not to do them too.
            if let Some(handed) = handed {
                println!("{handed}");
            }
            ExitCode::SUCCESS
        }
        "send-back" => {
            println!("Sent back: {}", text.unwrap_or_default());
            ExitCode::FAILURE
        }
        // Approved, to be carried out on another machine: not here.
        "elsewhere" => {
            println!("{}", text.unwrap_or_default());
            ExitCode::FAILURE
        }
        _ => {
            eprintln!("cellix: the plan wasn't reviewed");
            ExitCode::FAILURE
        }
    }
}

/// `cellix plan send <machine> [--agent claude|codex|gemini] [file]`: an approved plan, the
/// last one approved here unless a file is named, carried out on another of the person's
/// machines. The agent starts there in the project's folder, once the folder and the branch
/// are found there, and a Cellix that has this folder open shows it in a tab.
fn plan_send(machine: &str, rest: &[&str]) -> ExitCode {
    use cellix::handoff;
    let mut agent = None;
    let mut file = None;
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match *word {
            "--agent" => agent = words.next().copied(),
            other => file = Some(other),
        }
    }
    let fail = |why: String| {
        eprintln!("cellix: {why}");
        ExitCode::FAILURE
    };
    let Ok(root) = workspace_root(None) else {
        return fail("can't tell which folder this is".into());
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let var = |name: &str| std::env::var(name).ok();
    let known = handoff::machines(home.as_deref().unwrap_or(&root), &var);
    let machine = match handoff::find_machine(machine, &known) {
        Ok(machine) => machine,
        Err(why) => return fail(why),
    };
    let plan = match file {
        Some(file) => PathBuf::from(file),
        None => match handoff::last_approved(&root) {
            Some(plan) => plan,
            None => {
                return fail(
                    "no plan has been approved here yet. Approve one in Cellix, or name its file: \
                     cellix plan send <machine> <file>"
                        .into(),
                );
            }
        },
    };
    let text = match std::fs::read_to_string(&plan) {
        Ok(text) if !text.trim().is_empty() => text,
        Ok(_) => return fail(format!("{} is empty", plan.display())),
        Err(e) => return fail(format!("can't read {}: {e}", plan.display())),
    };
    let chosen = match agent {
        Some(word) => match handoff::agent_named(word) {
            Some((program, _)) => program,
            None => {
                return fail(format!(
                    "{word} can't take a plan there: name claude, codex or gemini"
                ));
            }
        },
        None => handoff::plan_author(&root)
            .filter(|p| handoff::MOVABLE.contains(p))
            .unwrap_or("claude"),
    };
    let mut header = handoff::header(&root, home.as_deref(), chosen, (100, 30));
    header.plan = Some(text);
    let link = handoff::Link::new(machine);
    let name = header.name.clone();
    eprintln!("Sending the plan to {}…", link.machine.name);
    let answer = match link.send(&header, &[]) {
        Ok(answer) => answer,
        Err(why) => return fail(why.to_string()),
    };
    println!(
        "{name} is carrying out the plan on {}, in {}.",
        link.machine.name, header.folder
    );
    for note in &answer.notes {
        println!("{note}");
    }
    let away = handoff::away_of(&link, chosen, &answer);
    match ask(&handoff::show_request(&name, &away), None) {
        Ok(reply) if reply == "ok" => println!("Its tab is open in Cellix here."),
        _ => println!(
            "Watch it from here with: ssh -t {} cellix attach {}\nor open {} on {} in Cellix.",
            link.machine.destination, answer.socket, header.folder, link.machine.name
        ),
    }
    ExitCode::SUCCESS
}

/// `cellix handoff receive|take|changes …`: the other machine's half of a handoff, run there
/// over SSH. Each answers with one line `handoff::MARK` starts.
fn handoff(args: &[&str]) -> ExitCode {
    use cellix::handoff;
    use std::io::Write;
    let answer = match args {
        ["receive"] => handoff::receive(&mut std::io::stdin().lock()),
        ["take", socket] => {
            let mut out = std::io::stdout().lock();
            return match handoff::take_here(std::path::Path::new(socket), &mut out) {
                Ok(()) => ExitCode::SUCCESS,
                Err(_) => ExitCode::FAILURE,
            };
        }
        ["changes", folder, base, summary] => handoff::changes_here(folder, base, summary),
        _ => {
            eprintln!("cellix: handoff is what another machine's Cellix runs here over SSH");
            return ExitCode::from(2);
        }
    };
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{}", answer.line());
    let _ = out.flush();
    if answer.ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// `cellix setup` unpacks the Claude Code plugin and says how to load it. It leaves Claude
/// Code's settings alone, because those are the user's: `--install` is how they ask.
fn setup(install: bool) -> ExitCode {
    if install {
        return match cellix::integrations::install_claude(|name| std::env::var(name).ok()) {
            Ok(()) => {
                println!("Installed. Claude Code now opens Cellix with no flags.");
                if cellix::integrations::on_path("tmux", |name| std::env::var(name).ok()) {
                    println!(
                        "tmux's config now has allow-passthrough and focus-events on, which Claude Code needs to show pictures inside tmux."
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("cellix: could not install: {e}");
                ExitCode::FAILURE
            }
        };
    }
    let Some(folder) = cellix::plugin::install() else {
        eprintln!("cellix: could not write the Claude Code plugin");
        return ExitCode::FAILURE;
    };
    println!("Plugin written to {}", folder.display());
    println!();
    println!("Install it for every Claude Code session, with no flags:");
    println!("  cellix setup --install");
    println!();
    println!("Or try it in one session:");
    println!("  claude --ide --plugin-dir {}", folder.display());
    ExitCode::SUCCESS
}

/// `cellix setup codex` and the others do what their Install buttons in Settings do.
fn setup_agent(agent: &str) -> ExitCode {
    use cellix::integrations;
    let var = |name: &str| std::env::var(name).ok();
    let (done, next) = match agent {
        "codex" => (
            integrations::install_codex(var),
            "Run /hooks once in Codex to trust its hooks.",
        ),
        "opencode" => (
            integrations::install_opencode(var),
            "OpenCode loads it as it starts.",
        ),
        "copilot" => (
            integrations::install_copilot(var),
            "Copilot CLI loads it as it starts.",
        ),
        "cursor" => (
            integrations::install_cursor(var),
            "Cursor's agent loads it as it starts.",
        ),
        "kiro" => return setup_kiro(),
        _ => (
            integrations::install_gemini(var),
            "Restart Gemini CLI to load it.",
        ),
    };
    match done {
        Ok(()) => {
            println!("Installed. {next}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cellix: could not install: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cellix setup kiro` writes Kiro CLI's hooks as the Kiro CLI on the PATH runs them, and says
/// what one too old for them needs, writing nowhere else.
fn setup_kiro() -> ExitCode {
    use cellix::integrations;
    let var = |name: &str| std::env::var(name).ok();
    let version = integrations::kiro_version(var);
    match integrations::install_kiro(var, version) {
        Ok(()) => {
            println!("Installed. {}", integrations::kiro_note(version));
            if version.is_none_or(|(major, _)| major >= 3) {
                println!(
                    "If you've chosen its V2 chat, this turns V3 back on: kiro-cli settings chat.agentEngine v3"
                );
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cellix: could not install: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cellix setup opencode --remove` and the others take back exactly what setup added.
fn remove_agent(agent: &str) -> ExitCode {
    use cellix::integrations;
    let var = |name: &str| std::env::var(name).ok();
    let done = match agent {
        "opencode" => integrations::remove_opencode(var),
        "copilot" => integrations::remove_copilot(var),
        "kiro" => integrations::remove_kiro(var),
        _ => integrations::remove_cursor(var),
    };
    match done {
        Ok(()) => {
            println!("Removed.");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cellix: could not remove: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `cellix hook <kind>` is what the Claude Code plugin calls. It always succeeds, because a
/// failing hook would get in the agent's way.
fn hook(agent: &str, kind: &str) -> ExitCode {
    // An agent run to answer a side question: no hook of Cellix's does anything for it.
    if cellix_agent::hook::side_question() {
        return ExitCode::SUCCESS;
    }
    if agent == "Claude Code" && kind == "session-start" {
        cellix::plugin::refresh();
        // Too late for this session, which has read tmux's options already, but every
        // Claude Code started after in this tmux shows Cellix's pictures.
        let _ = cellix::pane::prepare_tmux(|name| std::env::var(name).ok());
    }
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    // Kiro CLI hands a command hook the prompt in `USER_PROMPT`.
    if agent == "Kiro" && kind == "prompt" {
        let prompt = std::env::var("USER_PROMPT").ok();
        input = cellix_agent::hook::with_prompt(&input, prompt.as_deref());
    }
    if let Some(output) = cellix_agent::hook::handle_for(agent, kind, &input) {
        #[cfg(unix)]
        let output = if kind == "session-start" {
            harness_cli::native_context(&input, output)
        } else {
            output
        };
        println!("{output}");
    }
    ExitCode::SUCCESS
}

/// `cellix checkpoint [label]` marks the start of an agent's turn. It needs no running
/// Cellix, so a script can call it whenever an agent is given a prompt. A prompt's own hook has a way of
/// its own (`cellix_agent::checkpoint`), so every label is a label here.
fn checkpoint(label: &str) -> ExitCode {
    let label = if label.is_empty() {
        "Checkpoint"
    } else {
        label
    };
    // A prompt can be passed too, to log with the checkpoint: the tour's scenes do.
    let prompt: Option<cellix_review::tasks::Event> =
        std::env::var(cellix_review::tasks::EVENT_VAR)
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok());
    let log = std::env::var_os(cellix_review::tasks::ROOT_VAR).map(std::path::PathBuf::from);
    let prompt = log.as_deref().zip(prompt);
    let saved = workspace_root(None)
        .ok()
        .and_then(|root| cellix_review::tasks::checkpoint_prompt(&root, label, prompt));
    match saved {
        Some(turn) => {
            println!("{}", turn.number);
            ExitCode::SUCCESS
        }
        None => {
            eprintln!("cellix: not in a git repository");
            ExitCode::FAILURE
        }
    }
}

const TODO_USAGE: &str = "\
Usage: cellix todo add <text> [--parent N] [--owner NAME] [--source S] [--active TEXT]
                           [--comment FILE:ID] [--priority P]
                                                        prints the new to-do's number
       cellix todo set <N|id|text> [todo|doing|done] [--priority P]
       cellix todo active <N|id|text> <text>
       cellix todo edit <N|id|text> <new text>
       cellix todo describe <N|id|text> [description…]   no words prints it; \"\" clears it
       cellix todo show <N|id|text> [--json]
       cellix todo owner <N|id|text> <name|you>    who answers for it
       cellix todo parent <N|id|text> <M|none>     moves it under M, or to the top
       cellix todo rm <N|id|text>
       cellix todo list [--json]
A to-do is named by its number (12 or #12), its id, or its words exactly.
P is none, low, medium, high or urgent; the list goes by it, highest first.
";

/// The comment a to-do is made from, as `file:id`, once the workspace's threads hold it: a
/// link to a comment that isn't there would open nothing.
fn comment_link(
    root: &std::path::Path,
    value: &str,
) -> Result<cellix_review::todos::CommentLink, String> {
    let (file, id) = value
        .rsplit_once(':')
        .ok_or("--comment wants the comment as FILE:ID")?;
    let comment: u32 = id
        .parse()
        .map_err(|_| format!("{id:?} isn't a comment's number"))?;
    let known = cellix_review::threads::load(root)
        .unwrap_or_default()
        .into_iter()
        // A plan's comments aren't said to be there until its answer has gone out with them.
        .any(|thread| thread.id == comment && thread.file == file && !thread.for_plan);
    if !known {
        return Err(format!("no comment {comment} on {file:?}"));
    }
    Ok(cellix_review::todos::CommentLink {
        file: file.to_string(),
        comment,
    })
}

/// `cellix todo …`: the workspace's shared to-dos, written straight to `.cellix/todos.jsonl`,
/// so an agent keeps them with no Cellix running and the next one shows them. `CELLIX_AGENT`
/// names the owner of what an agent adds; the person's own are `you`.
/// `cellix evidence <file> [what it shows]`: an agent attaches proof of its work, a test's
/// output or a screenshot of the browser, to the turn under way. A copy is kept in the
/// project, and Review lists it beside the changes it's proof of. Needs no running Cellix.
fn evidence(file: &str, note: &str) -> ExitCode {
    let source = std::path::absolute(file).unwrap_or_else(|_| PathBuf::from(file));
    if !source.is_file() {
        eprintln!("cellix evidence: no file at {}", source.display());
        return ExitCode::FAILURE;
    }
    let cwd = match std::env::current_dir().and_then(dunce::canonicalize) {
        Ok(cwd) => cwd,
        Err(e) => {
            eprintln!("cellix evidence: {e}");
            return ExitCode::FAILURE;
        }
    };
    let roots = cellix_agent::hook::workspaces(&cwd);
    let Some(root) = cellix_agent::hook::project_root(&roots) else {
        eprintln!(
            "cellix evidence: not in a project: run it in a git repository, or in a folder \
             Cellix has open"
        );
        return ExitCode::FAILURE;
    };
    let agent = std::env::var("CELLIX_AGENT").unwrap_or_else(|_| "Agent".to_string());
    match cellix_review::tasks::attach_evidence(&root, &source, &agent, note) {
        Ok(kept) => {
            println!(
                "Attached {} to this turn: Review lists it beside the changes",
                kept.display()
            );
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("cellix evidence: could not keep it: {e}");
            ExitCode::FAILURE
        }
    }
}

fn todo(args: &[&str]) -> ExitCode {
    use cellix_review::todos::{self, State};
    if args.is_empty() || matches!(args[0], "--help" | "-h" | "help") {
        print!("{TODO_USAGE}");
        return ExitCode::SUCCESS;
    }
    let cwd = match std::env::current_dir().and_then(dunce::canonicalize) {
        Ok(cwd) => cwd,
        Err(e) => {
            eprintln!("cellix todo: {e}");
            return ExitCode::FAILURE;
        }
    };
    let roots = cellix_agent::hook::workspaces(&cwd);
    let Some(root) = cellix_agent::hook::project_root(&roots) else {
        eprintln!(
            "cellix todo: not in a project: run it in a git repository, or in a folder Cellix \
             has open"
        );
        return ExitCode::FAILURE;
    };
    // Flags stand among the words, each with its value; `--json` takes none.
    let (mut owner, mut source, mut active, mut parent, mut comment, mut json) =
        (None, None, None, None, None, false);
    let mut priority = None;
    let mut rest = Vec::new();
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || match words.next() {
            Some(value) => Some(value),
            None => {
                eprintln!("cellix todo: {word} wants a value");
                None
            }
        };
        match word {
            "--json" => json = true,
            "--owner" => match value() {
                Some(v) => owner = Some(v),
                None => return ExitCode::FAILURE,
            },
            "--source" => match value() {
                Some(v) => source = Some(v),
                None => return ExitCode::FAILURE,
            },
            "--active" => match value() {
                Some(v) => active = Some(v),
                None => return ExitCode::FAILURE,
            },
            "--parent" => match value() {
                Some(v) => parent = Some(v),
                None => return ExitCode::FAILURE,
            },
            "--comment" => match value() {
                Some(v) => comment = Some(v),
                None => return ExitCode::FAILURE,
            },
            "--priority" => match value() {
                Some(v) => match todos::Priority::parse(v) {
                    Some(p) => priority = Some(p),
                    None => {
                        eprintln!("cellix todo: {v:?} isn't none, low, medium, high or urgent");
                        return ExitCode::FAILURE;
                    }
                },
                None => return ExitCode::FAILURE,
            },
            other => rest.push(other),
        }
    }
    let mut items = todos::list(&root);
    // A log from before numbers gets them as it's read, written back once.
    if todos::keep_numbers(&root, &items).unwrap_or(false) {
        items = todos::list(&root);
    }
    let found = |key: &str| todos::find(&items, key).map(|item| item.id.clone());
    let owner = owner.map(str::to_string).unwrap_or_else(|| {
        std::env::var("CELLIX_AGENT")
            .ok()
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "you".to_string())
    });
    let source = source.map(str::to_string).unwrap_or_else(|| {
        if owner == "you" {
            "you".to_string()
        } else {
            format!("agent:{owner}")
        }
    });
    let result = match rest.as_slice() {
        ["add", text @ ..] if !text.is_empty() => {
            let parent = match parent {
                Some(key) => match todos::find(&items, key) {
                    Some(item) if item.parent.is_none() => Some(item.id.clone()),
                    Some(_) => {
                        eprintln!("cellix todo: a sub-task can't have sub-tasks");
                        return ExitCode::FAILURE;
                    }
                    None => {
                        eprintln!("cellix todo: no to-do matches {key:?}");
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            let comment = match comment {
                Some(value) => match comment_link(&root, value) {
                    Ok(link) => Some(link),
                    Err(e) => {
                        eprintln!("cellix todo: {e}");
                        return ExitCode::FAILURE;
                    }
                },
                None => None,
            };
            let text = text.join(" ");
            let active = active.unwrap_or("");
            todos::add_new(
                &root,
                todos::New {
                    text: &text,
                    owner: &owner,
                    source: &source,
                    parent: parent.as_deref(),
                    active,
                    description: "",
                    comment,
                    priority: priority.unwrap_or_default(),
                },
            )
            .map(|id| {
                // Its number, as the log reads it now: what the list and the person call it,
                // and what every other verb takes. Another writer's add at the same moment
                // may have taken the number this one asked for.
                match todos::number_of(&root, &id) {
                    Some(number) => println!("{number}"),
                    None => println!("{id}"),
                }
            })
        }
        // A priority by itself, or with a state.
        ["set", key] if priority.is_some() => match found(key) {
            Some(id) => todos::prioritize(&root, &id, priority.unwrap_or_default()),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["set", key, name] => match (found(key), State::parse(name)) {
            (Some(id), Some(state)) => {
                todos::set(&root, &id, state).and_then(|()| match priority {
                    Some(p) => todos::prioritize(&root, &id, p),
                    None => Ok(()),
                })
            }
            (None, _) => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
            (_, None) => {
                eprintln!("cellix todo: {name:?} isn't todo, doing or done");
                return ExitCode::FAILURE;
            }
        },
        ["active", key, text @ ..] if !text.is_empty() => match found(key) {
            Some(id) => todos::active(&root, &id, &text.join(" ")),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["edit", key, text @ ..] if !text.is_empty() => match found(key) {
            Some(id) => todos::edit(&root, &id, &text.join(" ")),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        // With no words, what it's about is read, not taken away: an agent reading a to-do
        // with `describe N` cleared the person's description (to-do #125). An empty argument,
        // `describe N ""`, takes it away.
        ["describe", key] => match todos::find(&items, key) {
            Some(item) => {
                println!("{}", item.description);
                Ok(())
            }
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["show", key] => match todos::find(&items, key) {
            Some(item) => {
                if json {
                    let children: Vec<&todos::Item> = (items.iter())
                        .filter(|i| i.parent.as_deref() == Some(item.id.as_str()))
                        .collect();
                    let shown = serde_json::json!({"item": item, "children": children});
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&shown).unwrap_or_default()
                    );
                } else {
                    print!("{}", shown_todo(item, &items));
                }
                Ok(())
            }
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["describe", key, text @ ..] => match found(key) {
            Some(id) => todos::describe(&root, &id, &text.join(" ")),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["owner", key, name @ ..] if !name.is_empty() => match found(key) {
            Some(id) => todos::own(&root, &id, &name.join(" ")),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["parent", key, target] => {
            let Some(id) = found(key) else {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            };
            let parent = match *target {
                "none" | "top" => None,
                key => match todos::find(&items, key) {
                    Some(item) => Some(item.id.clone()),
                    None => {
                        eprintln!("cellix todo: no to-do matches {key:?}");
                        return ExitCode::FAILURE;
                    }
                },
            };
            todos::reparent(&root, &id, parent.as_deref())
        }
        ["rm", key] => match found(key) {
            Some(id) => todos::remove(&root, &id),
            None => {
                eprintln!("cellix todo: no to-do matches {key:?}");
                return ExitCode::FAILURE;
            }
        },
        ["list"] => {
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&items).unwrap_or_default()
                );
            } else {
                print_todos(&items);
            }
            Ok(())
        }
        _ => {
            eprint!("{TODO_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cellix todo: {e}");
            ExitCode::FAILURE
        }
    }
}

/// One to-do as `cellix todo show` says it: its number and words, its state, owner and
/// priority, its sub-tasks, and what it's about.
fn shown_todo(item: &cellix_review::todos::Item, items: &[cellix_review::todos::Item]) -> String {
    let mut out = format!("#{} {}\n", item.number, item.text);
    out.push_str(&format!(
        "State: {} · Owner: {} · Priority: {}\n",
        item.effective.name(),
        item.owner,
        item.priority.name()
    ));
    let children: Vec<&cellix_review::todos::Item> = (items.iter())
        .filter(|i| i.parent.as_deref() == Some(item.id.as_str()))
        .collect();
    if !children.is_empty() {
        out.push_str("Sub-tasks:\n");
        for child in children {
            out.push_str(&format!(
                "  #{} [{}] {}\n",
                child.number,
                child.effective.name(),
                child.text
            ));
        }
    }
    if item.description.trim().is_empty() {
        out.push_str("No description.\n");
    } else {
        out.push_str(&format!("Description:\n{}\n", item.description.trim_end()));
    }
    out
}

/// The list as words, one to-do a line, children two spaces in: its mark, its words, how far
/// a parent has got, its owner when that isn't the person, and what it's doing.
fn print_todos(items: &[cellix_review::todos::Item]) {
    use cellix_review::todos::{self, State};
    if items.is_empty() {
        println!("No to-dos.");
        return;
    }
    let mark = |state: State| match state {
        State::Todo => "\u{2610}",
        State::Doing => "\u{25d0}",
        State::Done => "\u{2611}",
    };
    // How much it matters, before its words, where it was said.
    let rank = |item: &cellix_review::todos::Item| {
        if item.priority.is_none() {
            String::new()
        } else {
            format!("[{}] ", item.priority.name())
        }
    };
    let tail = |item: &cellix_review::todos::Item| {
        let owner = if item.owner.is_empty() || item.owner == todos::YOU {
            String::new()
        } else {
            format!("  ({})", item.owner)
        };
        let active = if item.state == State::Doing && !item.active.is_empty() {
            format!("  \u{2014} {}", item.active)
        } else {
            String::new()
        };
        format!("{owner}{active}")
    };
    // Highest priority first, as the view lists them, and as they were made among equals.
    let mut tops: Vec<&cellix_review::todos::Item> = todos::top_level(items).collect();
    tops.sort_by_key(|item| std::cmp::Reverse(item.priority));
    for top in tops {
        let mut children: Vec<&cellix_review::todos::Item> =
            todos::children(items, &top.id).collect();
        children.sort_by_key(|item| std::cmp::Reverse(item.priority));
        let progress = if children.is_empty() {
            String::new()
        } else {
            let done = children
                .iter()
                .filter(|child| child.state == State::Done)
                .count();
            format!("  {done}/{}", children.len())
        };
        println!(
            "{}  #{:<4} {}{}{}{}",
            mark(todos::effective(top, items)),
            top.number,
            rank(top),
            top.text,
            progress,
            tail(top)
        );
        for child in children {
            println!(
                "   {}  #{:<4} {}{}{}",
                mark(child.state),
                child.number,
                rank(child),
                child.text,
                tail(child)
            );
        }
    }
}

const COMPASS_USAGE: &str = "\
Usage: cellix compass [--json]
       cellix compass brief [<folder>] [--research] [--json]
       cellix compass brief prompt [<folder>]
       cellix compass brief synthesize [<tracked-folder>] < summary.json
       cellix compass track [<folder>] [--research] [--finished]
       cellix compass untrack [<folder>]
       cellix compass note --kind <kind> <one plain sentence> [--why <reason>]
                           [--before <words> --after <words>]
                           [--at <yyyy-mm-dd|commit>] [--from <commit|file[:line]>]
       cellix compass confirm <id>
       cellix compass dismiss <id>
       cellix compass ask <question> | --question <id>
       cellix compass answer < answer.json
       cellix compass why <file> [--json]
       cellix compass --skill

Compass shows where each tracked project stands: it reads commits, releases, the changelog,
decision, progress and status files, to-dos, and a research project's runs and paper. A note
records only what can't be read there, with its reason. Kinds: change, decision, reversed,
dropped, paused, added, paper, run. An agent's note waits for the person's yes. Numbers come
only from files: a run writes its metrics to runs/<name>/results.json, never into a note.
A note found in the project's history goes at the day it happened with --at, a date or a
commit (whose date is used), and says where it was found with --from.

Ask keeps a question about the project and prints what an agent answering it is told: the
facts Compass reads, the rules, and how to submit with `answer`, which keeps the answer only
when every point cites facts or the project's files and every number is in what it cites.
Why lists the decisions taken where they were made (a plan approved, an answer to an
agent's question) whose work changed a file.
";

/// The folder a command is about: the one given, else this one; in a repository, its root.
fn compass_folder(given: Option<&str>) -> std::io::Result<PathBuf> {
    let folder = workspace_root(given)?;
    let roots = cellix_agent::hook::workspaces(&folder);
    Ok(roots.get(1).or(roots.first()).cloned().unwrap_or(folder))
}

/// The project a note is in, as `cellix todo` finds it: none outside a repository or a
/// folder Cellix has open.
fn compass_project() -> Result<PathBuf, String> {
    let cwd = workspace_root(None).map_err(|e| e.to_string())?;
    let roots = cellix_agent::hook::workspaces(&cwd);
    cellix_agent::hook::project_root(&roots).ok_or_else(|| {
        "not in a project: run it in a git repository, or in a folder Cellix has open".to_string()
    })
}

/// `cellix compass …`: the tracked projects, read in parallel and printed plainly or as
/// JSON; tracking, which lives in the person's settings file; and the notes in a project's
/// `.cellix/compass.jsonl`, which an agent writes and only the person confirms or dismisses.
fn compass(args: &[&str]) -> ExitCode {
    use cellix_review::compass::{self, Kind, NewNote, NoteKind};
    let fail = |message: &str| {
        eprintln!("cellix compass: {message}");
        ExitCode::FAILURE
    };
    let agent = std::env::var("CELLIX_AGENT")
        .ok()
        .filter(|name| !name.trim().is_empty());
    // Flags stand among the words, each with its value; `--json`, `--research` and
    // `--finished` take none.
    let (mut kind, mut why, mut before, mut after) = (None, None, None, None);
    let (mut when, mut from) = (None, None);
    let mut question: Option<String> = None;
    let (mut json, mut research, mut finished) = (false, false, false);
    let mut rest = Vec::new();
    let mut words = args.iter().copied();
    while let Some(word) = words.next() {
        let mut value = || words.next().map(str::to_string);
        match word {
            "--json" => json = true,
            "--research" => research = true,
            "--finished" => finished = true,
            "--kind" | "--why" | "--before" | "--after" | "--at" | "--from" | "--question" => {
                let Some(given) = value() else {
                    return fail(&format!("{word} wants a value"));
                };
                match word {
                    "--kind" => kind = Some(given),
                    "--why" => why = Some(given),
                    "--before" => before = Some(given),
                    "--at" => when = Some(given),
                    "--from" => from = Some(given),
                    "--question" => question = Some(given),
                    _ => after = Some(given),
                }
            }
            word => rest.push(word),
        }
    }
    match rest.as_slice() {
        ["--help" | "-h" | "help"] => {
            print!("{COMPASS_USAGE}");
            ExitCode::SUCCESS
        }
        ["--skill"] => {
            print!("{}", cellix::compass::guide());
            ExitCode::SUCCESS
        }
        [] => {
            let tracking = cellix::compass::load();
            if tracking.tracked.is_empty() {
                if json {
                    println!("[]");
                } else {
                    println!(
                        "Nothing tracked yet. Track this project with `cellix compass track`, \
                         or a research one with `cellix compass track --research`."
                    );
                }
                return ExitCode::SUCCESS;
            }
            let now = cellix_review::todos::now();
            let projects: Vec<compass::Project> = std::thread::scope(|scope| {
                let reads: Vec<_> = tracking
                    .tracked
                    .iter()
                    .map(|tracked| scope.spawn(move || cellix::compass::read_project(tracked, now)))
                    .collect();
                // A read that failed costs only its own project.
                reads
                    .into_iter()
                    .filter_map(|read| read.join().ok())
                    .collect()
            });
            if json {
                let all: Vec<serde_json::Value> = projects
                    .iter()
                    .map(|project| {
                        let mut value = serde_json::to_value(project).unwrap_or_default();
                        // What a window is sent beside the project isn't part of the listing.
                        if let Some(fields) = value.as_object_mut() {
                            fields.remove("commit_times");
                            fields.remove("stands_read");
                        }
                        let since = tracking
                            .seen(&project.root)
                            .map(|seen| compass::since(project, seen));
                        value["since_you_looked"] = serde_json::json!(since);
                        value
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&all).unwrap_or_default());
                return ExitCode::SUCCESS;
            }
            for (at, project) in projects.iter().enumerate() {
                if at > 0 {
                    println!();
                }
                print_project(project, tracking.seen(&project.root));
            }
            // The person looked; an agent reading it didn't. The looks land in the
            // latest shared record, whatever changed while this listing was being read.
            if agent.is_none() {
                let roots: Vec<std::path::PathBuf> = projects
                    .iter()
                    .map(|project| project.root.clone())
                    .collect();
                if let Err(e) = cellix::compass::look_cli(&roots) {
                    eprintln!("cellix compass: couldn't keep when you looked: {e}");
                }
            }
            ExitCode::SUCCESS
        }
        ["brief", "synthesize", folder @ ..] if folder.len() <= 1 => {
            use cellix_review::brief_synthesis;
            use std::io::Read;
            let root = match compass_folder(folder.first().copied()) {
                Ok(root) => root,
                Err(e) => return fail(&e.to_string()),
            };
            let tracking = cellix::compass::load();
            let Some(tracked) = tracking.tracked.iter().find(|t| t.folder == root) else {
                return fail("Track this workspace before saving a synthesis.");
            };
            let mut data = Vec::new();
            if let Err(e) = std::io::stdin()
                .take(brief_synthesis::MAX_BYTES as u64 + 1)
                .read_to_end(&mut data)
            {
                return fail(&e.to_string());
            }
            if data.len() > brief_synthesis::MAX_BYTES {
                return fail("Selection exceeds 32 KiB.");
            }
            let selection = match brief_synthesis::parse(&data) {
                Ok(s) => s,
                Err(e) => return fail(&e.to_string()),
            };
            let project = cellix::compass::read_project(tracked, cellix_review::todos::now());
            match brief_synthesis::save_project(
                &project,
                agent.as_deref().unwrap_or(compass::YOU),
                selection,
            ) {
                Ok(saved) => {
                    println!("{}", saved.revision);
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        // Ask Compass: a question kept in the project's log, and what an agent answering it
        // is told. An agent asked for status or a why in a chat runs it too, and answers
        // from what it gives.
        ["ask", words @ ..] => {
            use cellix_review::compass_ask;
            let root = match compass_folder(None) {
                Ok(root) if root.is_dir() => root,
                Ok(_) => return fail("The workspace folder does not exist."),
                Err(e) => return fail(&e.to_string()),
            };
            let tracking = cellix::compass::load();
            let Some(tracked) = tracking.tracked.into_iter().find(|t| t.folder == root) else {
                return fail("Track this workspace before asking Compass about it.");
            };
            let id = match (&question, words.is_empty()) {
                (Some(id), true) => id.clone(),
                (None, false) => {
                    let by = agent.as_deref().unwrap_or(compass::YOU);
                    match compass_ask::ask(&root, &words.join(" "), by) {
                        Ok(id) => id,
                        Err(e) => return fail(&e.to_string()),
                    }
                }
                _ => return fail("Ask a question in words, or name one with --question <id>."),
            };
            let project = cellix::compass::read_project(&tracked, cellix_review::todos::now());
            let Some(asked) = compass_ask::find(&project.asked, &id) else {
                return fail(&format!("No question has the id “{id}”."));
            };
            let brief = compass::brief::read(&project);
            print!("{}", compass_ask::prompt(&project, &brief, asked));
            ExitCode::SUCCESS
        }
        ["answer"] => {
            use cellix_review::compass_ask;
            use std::io::Read;
            let root = match compass_folder(None) {
                Ok(root) => root,
                Err(e) => return fail(&e.to_string()),
            };
            let tracking = cellix::compass::load();
            let Some(tracked) = tracking.tracked.iter().find(|t| t.folder == root) else {
                return fail("Track this workspace before answering for Compass.");
            };
            let mut data = Vec::new();
            let most = cellix_review::brief_synthesis::MAX_BYTES as u64;
            if let Err(e) = std::io::stdin().take(most + 1).read_to_end(&mut data) {
                return fail(&e.to_string());
            }
            if data.len() as u64 > most {
                return fail("The answer is over 32 KiB: keep it short.");
            }
            let project = cellix::compass::read_project(tracked, cellix_review::todos::now());
            match compass_ask::save(&project, agent.as_deref().unwrap_or(compass::YOU), &data) {
                Ok(_) => {
                    println!("Compass kept the answer: the person reads it on the Brief.");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        // Why a file is as it is: the decisions taken where they were made whose work
        // changed it.
        ["why", file] => {
            let root = match compass_folder(None) {
                Ok(root) => root,
                Err(e) => return fail(&e.to_string()),
            };
            let path = std::path::Path::new(file);
            let full = if path.is_absolute() {
                path.to_path_buf()
            } else {
                std::env::current_dir().unwrap_or_default().join(path)
            };
            let base = dunce::canonicalize(&root).unwrap_or(root.clone());
            let relative = dunce::canonicalize(&full)
                .ok()
                .and_then(|f| f.strip_prefix(&base).ok().map(|p| p.to_path_buf()))
                .map_or_else(
                    || file.to_string(),
                    |p| p.to_string_lossy().replace('\\', "/"),
                );
            let found = compass::why(&root, &relative);
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&found).unwrap_or_default()
                );
                return ExitCode::SUCCESS;
            }
            if found.is_empty() {
                println!(
                    "No decision recorded where it was made is linked to {relative}. Ask \
                     Compass from its Brief, or `cellix compass ask \"Why is {relative} like this?\"`."
                );
                return ExitCode::SUCCESS;
            }
            for note in found {
                let day = compass::brief::ymd(note.at);
                let state = if note.confirmed {
                    "on the record"
                } else {
                    "waiting for your yes"
                };
                println!("{day}  {}  ({state}, {})", note.title, note.id);
                if !note.why.is_empty() {
                    println!("    Why: {}", note.why);
                }
                if !note.commits.is_empty() {
                    println!("    Commits: {}", note.commits.join(", "));
                }
            }
            ExitCode::SUCCESS
        }
        ["brief", "prompt", folder @ ..] if folder.len() <= 1 => {
            // What an agent writing the Brief's summary is told, with the current facts.
            let root = match compass_folder(folder.first().copied()) {
                Ok(root) if root.is_dir() => root,
                Ok(_) => return fail("The workspace folder does not exist."),
                Err(e) => return fail(&e.to_string()),
            };
            let tracking = cellix::compass::load();
            let Some(tracked) = tracking.tracked.into_iter().find(|t| t.folder == root) else {
                return fail("Track this workspace before writing its summary.");
            };
            let project = cellix::compass::read_project(&tracked, cellix_review::todos::now());
            let brief = compass::brief::read(&project);
            print!(
                "{}",
                cellix_review::brief_synthesis::prompt(&project, &brief)
            );
            ExitCode::SUCCESS
        }
        ["brief", folder @ ..] if folder.len() <= 1 => {
            let root = match compass_folder(folder.first().copied()) {
                Ok(root) if root.is_dir() => root,
                Ok(_) => return fail("The workspace folder does not exist."),
                Err(e) => return fail(&e.to_string()),
            };
            let tracking = cellix::compass::load();
            let tracked = tracking
                .tracked
                .into_iter()
                .find(|t| t.folder == root)
                .unwrap_or_else(|| {
                    compass::Tracked::new(
                        root,
                        if research {
                            Kind::Research
                        } else {
                            Kind::Product
                        },
                    )
                });
            let project = cellix::compass::read_project(&tracked, cellix_review::todos::now());
            let brief = compass::brief::read(&project);
            if json {
                println!(
                    "{}",
                    serde_json::json!({"project":project.name, "revision":cellix_review::brief_synthesis::revision(&brief),
                    "last_synthesis":project.brief_synthesis, "brief":brief,
                    "recommendation_states":project.brief_states})
                );
            } else {
                println!("{}\n{}", project.name, brief.summary);
                for finding in brief.findings {
                    println!(
                        "\n{} · {}\n{}",
                        finding.title, finding.provenance, finding.detail
                    );
                    if !finding.evidence.is_empty() {
                        println!("{}", finding.evidence.join(", "));
                    }
                }
                println!("\nRecommended next actions");
                let mut shown = false;
                for action in brief.recommendations {
                    if project.brief_states.contains_key(&action.id) {
                        continue;
                    }
                    println!("• {} — {}", action.title, action.reason);
                    shown = true;
                }
                if !shown {
                    println!("No new evidence-backed recommendations.");
                }
            }
            ExitCode::SUCCESS
        }
        ["track", folder @ ..] if folder.len() <= 1 => {
            let folder = match compass_folder(folder.first().copied()) {
                Ok(folder) => folder,
                Err(e) => return fail(&e.to_string()),
            };
            let kind = if research {
                Kind::Research
            } else {
                Kind::Product
            };
            match cellix::compass::track_cli(&folder, kind, finished) {
                Ok(()) => {
                    let what = if research {
                        "a research project"
                    } else {
                        "a project"
                    };
                    println!(
                        "Tracking {} as {what}. `cellix compass` shows where it stands.",
                        folder.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        ["untrack", folder @ ..] if folder.len() <= 1 => {
            let folder = match compass_folder(folder.first().copied()) {
                Ok(folder) => folder,
                Err(e) => return fail(&e.to_string()),
            };
            match cellix::compass::untrack_cli(&folder) {
                Ok(true) => {
                    println!("No longer tracking {}.", folder.display());
                    ExitCode::SUCCESS
                }
                Ok(false) => fail(&format!("{} isn't tracked", folder.display())),
                Err(e) => fail(&e.to_string()),
            }
        }
        ["note", sentence @ ..] => {
            let Some(name) = kind else {
                return fail(
                    "a note wants --kind: change, decision, reversed, dropped, paused, added, \
                     paper or run",
                );
            };
            let Some(kind) = NoteKind::parse(&name) else {
                return fail(&format!(
                    "{name:?} isn't change, decision, reversed, dropped, paused, added, paper \
                     or run"
                ));
            };
            let title = sentence.join(" ");
            if title.trim().is_empty() {
                return fail("a note wants one plain sentence saying what happened");
            }
            let root = match compass_project() {
                Ok(root) => root,
                Err(e) => return fail(&e),
            };
            // A note found in the history goes at the day it happened: a date, or a commit's.
            // A commit given with no other source is where it was found.
            let mut at = None;
            if let Some(given) = &when {
                let Some((time, commit)) = compass::when_of(&root, given) else {
                    return fail(&format!(
                        "--at {given:?} is neither a date (yyyy-mm-dd) nor a commit here"
                    ));
                };
                // A date stands at its noon: the day it starts is what mustn't be to come.
                if time.saturating_sub(compass::DAY / 2) > cellix_review::todos::now() {
                    return fail(&format!("--at {given:?} is after today"));
                }
                at = Some(time);
                if from.is_none() {
                    from = commit;
                }
            }
            // An agent started for a catch-up has it named in its environment, so each note
            // it writes is reviewed with the rest.
            let catch_up = std::env::var(compass::CATCH_UP_VAR)
                .ok()
                .filter(|id| !id.trim().is_empty() && agent.is_some());
            let new = NewNote {
                title,
                why: why.unwrap_or_default(),
                by: agent.clone().unwrap_or_else(|| compass::YOU.to_string()),
                before,
                after,
                at,
                from,
                catch_up,
                ..NewNote::default()
            };
            match compass::note(&root, kind, new) {
                Ok(id) if agent.is_some() => {
                    println!("{id}");
                    println!("Noted. It waits for the person's yes.");
                    ExitCode::SUCCESS
                }
                Ok(id) => {
                    println!("{id}");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        [verb @ ("confirm" | "dismiss"), key] => {
            if agent.is_some() {
                return fail(&format!(
                    "only the person can {verb} a note; ask them to run `cellix compass {verb} \
                     {key}`"
                ));
            }
            let root = match compass_project() {
                Ok(root) => root,
                Err(e) => return fail(&e),
            };
            let done = if *verb == "confirm" {
                compass::confirm(&root, key)
            } else {
                compass::dismiss(&root, key)
            };
            match done {
                Ok(_) if *verb == "confirm" => {
                    println!("Confirmed.");
                    ExitCode::SUCCESS
                }
                Ok(_) => {
                    println!("Dismissed.");
                    ExitCode::SUCCESS
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        _ => {
            eprint!("{COMPASS_USAGE}");
            ExitCode::FAILURE
        }
    }
}

/// One project as words: its name and state, where it stands, what needs the person, what
/// changed since they last looked, and what's off about how it's kept.
fn print_project(project: &cellix_review::compass::Project, seen: Option<u64>) {
    use cellix_review::compass::NeedKind;
    println!("{} · {}", project.name, project.status.words());
    println!("  {}", project.where_it_stands);
    match &project.harness {
        Some(cellix_review::compass::HarnessReport::Approved { runtime, .. }) => {
            println!(
                "  Approved harness {}. {}",
                runtime.revision,
                runtime.draft.detail()
            );
            if let Some(event) = runtime.recent_coordination.last() {
                println!("  {}. {}", event.change, event.reason);
            }
            if let Some(outcome) = runtime.recent_outcomes.first() {
                println!(
                    "  Accepted outcome (historical): {}. Evidence: {}",
                    outcome.title,
                    outcome.paths().join(", ")
                );
            }
        }
        Some(cellix_review::compass::HarnessReport::ApprovalUnavailable) => {
            println!("  The workspace approval record could not be verified.");
        }
        _ => {}
    }
    if !project.needs_you.is_empty() {
        println!("  Needs you:");
        for need in &project.needs_you {
            match need.kind {
                NeedKind::Confirm => println!(
                    "  - {} (cellix compass confirm {} or dismiss it)",
                    need.title,
                    need.id.get(..6).unwrap_or(&need.id)
                ),
                NeedKind::Decide => println!("  - {}", need.title),
                NeedKind::Review => println!(
                    "  - {} (Compass in Cellix's sidebar reviews them together)",
                    need.title
                ),
            }
        }
    }
    if let Some(seen) = seen {
        let since = cellix_review::compass::since(project, seen);
        println!("  Since you last looked: {}", since.join(" "));
    }
    for flag in &project.flags {
        println!("  Note: {}", flag.plain);
    }
}

/// Where this Cellix was started with a thin PATH, as launchd and a command run over SSH give,
/// and nothing that started it asked the login shell for its: asks it, once, and runs with
/// what it says merged in, and says in `shell_path::VAR` what came of it, for what it starts
/// and for where agents are listed (`cellix::shell_path`).
#[cfg(unix)]
fn take_shell_path() {
    use cellix::shell_path;
    let path = std::env::var_os("PATH");
    let said = std::env::var_os(shell_path::VAR);
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let own = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf));
    let shell = shell_path::login_shell();
    let wanted = shell_path::wanted(
        (path.as_deref(), said.as_deref()),
        home.as_deref(),
        own.as_deref(),
        &shell,
        shell_path::WAIT,
    );
    if let Some((path, said)) = wanted {
        // SAFETY: called first in main, before any other thread exists.
        unsafe {
            std::env::set_var("PATH", path);
            std::env::set_var(shell_path::VAR, said);
        }
    }
}

fn main() -> ExitCode {
    let code = start();
    // The notebook kernels let go as it left are gone before it is.
    for words in cellix::settle_kernels() {
        eprintln!("cellix: {words}");
    }
    code
}

fn start() -> ExitCode {
    // Capture this before argument parsing and the shell path probe. The
    // process test already times spawn, bind and Welcome on its own clock.
    let entered = std::time::SystemTime::now();
    // Settings and the agents' folders are found under HOME, which Windows sets only inside
    // Git Bash. Elsewhere it's the profile folder, which is where the agents keep theirs.
    #[cfg(windows)]
    if std::env::var_os("HOME").is_none()
        && let Some(profile) = std::env::var_os("USERPROFILE")
    {
        // SAFETY: the first thing main does, before any other thread exists.
        unsafe { std::env::set_var("HOME", profile) };
    }
    // The input trace's file, taken before any other thread exists: what this starts doesn't
    // inherit it, but its server.
    cellix::input_trace::take();
    // Before anything is kept: Cellix's own folders are the person's alone (0.40.1).
    cellix::private::fence();
    // The folder pages were written to before 0.40.1, in the shared temporary one, closed to
    // everyone else where it's this user's own; nothing in it is deleted.
    cellix::private::close_old(&std::env::temp_dir().join("cellix-pages"));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    // A server whose program an upgrade took away is asked to step down, so it writes its
    // workspace's state, before anything here would signal it.
    #[cfg(unix)]
    cellix_agent::route::step_down_with(cellix::server::step_down);
    match words.as_slice() {
        ["--version" | "-V"] => {
            println!("cellix {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        ["session-host", socket] => {
            cellix::apart::take_label();
            let served = cellix::hold::serve(std::path::Path::new(socket));
            cellix::apart::release();
            return match served {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("cellix: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        // Older windows launch the server by the broker's old name.
        // `--after`: a server `cellix server restart --start` starts, to take the folder once
        // the one that holds it goes.
        ["serve" | "workspace-broker", root] | ["serve", "--after", root] => {
            let after = words.len() == 3;
            if let Some(start) = std::env::var("CELLIX_LAUNCH_NS_FOR_TEST")
                .ok()
                .and_then(|v| v.parse::<u128>().ok())
            {
                let delta = entered
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
                    .saturating_sub(start);
                eprintln!("{} to main {:.3} ms", words[0], delta as f64 / 1e6);
            }
            #[cfg(unix)]
            take_shell_path();
            cellix::apart::take_label();
            // For tests: a start slowed past what a client once waited, and one that ends as
            // it starts.
            if let Some(ms) = std::env::var("CELLIX_SERVE_DELAY_FOR_TEST")
                .ok()
                .and_then(|v| v.parse().ok())
            {
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            let ran = if std::env::var_os("CELLIX_SERVE_FAIL_FOR_TEST").is_some() {
                Err(std::io::Error::other(
                    "ending as it starts, as the test asked",
                ))
            } else {
                let wait = after.then_some(cellix::server::AFTER);
                #[cfg(unix)]
                cellix::hold::log_server_panics(std::path::Path::new(root));
                cellix::server::run_after(std::path::Path::new(root), wait)
            };
            cellix::apart::release();
            return match ran {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("cellix: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        // Desktop's bridge to the folder's server: nothing but frames on stdout.
        ["attach", "--stdio", rest @ ..] => {
            let Some(args) = cellix::bridge::parse(rest) else {
                eprintln!(
                    "cellix: attach --stdio [--armor] [--runtime TOKEN] [--theme dark|light|auto] FOLDER"
                );
                return ExitCode::from(2);
            };
            #[cfg(unix)]
            take_shell_path();
            return ExitCode::from(cellix::bridge::run(&args));
        }
        ["server", rest @ ..] => return cellix::server_cli::command(rest),
        ["checkpoint", label @ ..] => return checkpoint(&label.join(" ")),
        [cellix_agent::checkpoint::SERVE] => {
            cellix_agent::checkpoint::serve(|| workspace_root(None).ok());
            return ExitCode::SUCCESS;
        }
        ["agent", rest @ ..] => return agent(rest),
        ["harness", rest @ ..] => return harness_cli::command(rest),
        ["todo", rest @ ..] => return todo(rest),
        ["compass", rest @ ..] => return compass(rest),
        ["mcp", args @ ..] => return mcp::command(args),
        ["--desktop-sessions"] => {
            #[cfg(unix)]
            match cellix::hold::desktop_sessions() {
                Ok(sessions) => println!("{}", serde_json::json!(sessions)),
                Err(err) => {
                    eprintln!("cellix: {err}");
                    return ExitCode::FAILURE;
                }
            }
            #[cfg(not(unix))]
            println!("[]");
            return ExitCode::SUCCESS;
        }
        // For Desktop's Machine page. An older Cellix refuses the word after the one it knows,
        // where a word of its own would be a file to open.
        ["--desktop-sessions", "machine"] => {
            return match cellix::machine::lines() {
                Ok(()) => ExitCode::SUCCESS,
                Err(err) => {
                    eprintln!("cellix: {err}");
                    ExitCode::FAILURE
                }
            };
        }
        ["ls"] => return list(),
        ["hook", kind] => return hook("Claude Code", kind),
        ["hook", "--agent", agent, kind] => return hook(agent, kind),
        // Claude Code run for a side question loads the mod too, which would start a pane. So
        // does a Claude Code that Cellix itself runs, in its side pane or a terminal of its:
        // Cellix is already on screen there, and a second one inside it can't show.
        ["pane"] if cellix_agent::hook::side_question() || cellix_agent::hook::held() => {
            return ExitCode::SUCCESS;
        }
        ["pane"] => {
            return match std::env::current_dir()
                .and_then(|d| cellix::pane::run(&dunce::canonicalize(d)?))
            {
                Ok(()) => ExitCode::SUCCESS,
                Err(e) => {
                    eprintln!("cellix: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        ["setup"] => return setup(false),
        ["setup", "--install" | "claude"] => return setup(true),
        [
            "setup",
            agent @ ("codex" | "gemini" | "opencode" | "copilot" | "cursor" | "kiro"),
        ] => {
            return setup_agent(agent);
        }
        [
            "setup",
            agent @ ("opencode" | "copilot" | "cursor" | "kiro"),
            "--remove",
        ] => {
            return remove_agent(agent);
        }
        ["setup", "--remove"] => {
            return match cellix::integrations::remove_claude(|name| std::env::var(name).ok()) {
                Ok(()) => {
                    println!("Removed. Claude Code no longer loads Cellix.");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("cellix: could not remove: {e}");
                    ExitCode::FAILURE
                }
            };
        }
        ["pane-send", input] => return client(&format!("pane {input}"), None),
        ["comments", "--take", rest @ ..] => return client("take", rest.first().copied()),
        ["comments", "--waiting", rest @ ..] => return client("waiting", rest.first().copied()),
        ["comments", rest @ ..] => return client("comments", rest.first().copied()),
        ["--help" | "-h" | "help"] => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        ["threads"] => return client("threads", None),
        ["plan", "send", machine, rest @ ..] => return plan_send(machine, rest),
        ["plan", "send"] => {
            eprintln!("cellix: which machine? cellix plan send <machine> [file]");
            return ExitCode::from(2);
        }
        ["plan", file] => return plan(file),
        ["handoff", rest @ ..] => return handoff(rest),
        #[cfg(unix)]
        ["attach", socket] => {
            return ExitCode::from(
                u8::try_from(cellix::handoff::attach(std::path::Path::new(socket))).unwrap_or(1),
            );
        }
        ["reply", id, "--suggest", text @ ..] if !text.is_empty() => {
            // A rewrite of the words the comment is about, which the reviewer can apply.
            return reply(id, &format!("Rewrite: {}", text.join(" ")));
        }
        ["reply", id, "--done", text @ ..] => {
            // Done as asked: the card says so, and the reviewer resolves it or says it isn't.
            return reply(id, &cellix_review::threads::addressed(&text.join(" ")));
        }
        ["reply", id, text @ ..] if !text.is_empty() => return reply(id, &text.join(" ")),
        ["evidence", file, note @ ..] => return evidence(file, &note.join(" ")),
        ["suggest", file, line, kind, quote, text @ ..] if !text.is_empty() => {
            let author = std::env::var("CELLIX_AGENT").unwrap_or_else(|_| "Agent".to_string());
            let json = serde_json::json!({
                "file": file,
                "line": line.parse::<usize>().unwrap_or(1),
                "kind": kind,
                "quote": quote,
                "text": text.join(" "),
                "author": author,
            });
            return client(&format!("suggest {json}"), None);
        }
        ["browser", args @ ..] => return browser_cli::run(args),
        // A web page's address goes as it is, to the side pane's browser.
        ["open", url, rest @ ..] if url.starts_with("http://") || url.starts_with("https://") => {
            return client(&format!("open {url}"), rest.first().copied());
        }
        ["open", file, rest @ ..] => {
            let path = std::path::absolute(file).unwrap_or_else(|_| PathBuf::from(file));
            return client(&format!("open {}", path.display()), rest.first().copied());
        }
        // The running Cellix has its agent read the doc, and opens it when it's read.
        ["review", link, rest @ ..] => {
            return client(&format!("review {link}"), rest.first().copied());
        }
        _ => {}
    }
    let mut options = Options::default();
    let desktop = match words.as_slice() {
        [mode @ ("--desktop" | "--desktop-pick"), theme, folder] => {
            options.desktop_pick = *mode == "--desktop-pick";
            Some((*theme, *folder, None))
        }
        ["--desktop-attach", id, theme, folder]
            if id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) =>
        {
            Some((*theme, *folder, Some(id.to_string())))
        }
        [
            "--desktop" | "--desktop-pick" | "--desktop-attach" | "--desktop-sessions",
            ..,
        ] => return ExitCode::from(2),
        _ => None,
    };
    let embedded = desktop.is_some();
    // Desktop's Cellix, here or over SSH, finds and starts agents with the PATH the person's
    // terminal has, which neither Finder nor a command run over SSH gives it.
    #[cfg(unix)]
    if embedded {
        take_shell_path();
    }
    if let Some((theme, folder, runtime)) = desktop {
        if !matches!(theme, "dark" | "light" | "auto") || !std::path::Path::new(folder).is_dir() {
            eprint!("\x1b]777;cellix;1;folder-unavailable\x1b\\");
            return ExitCode::from(78);
        }
        options.desktop = Some(theme.into());
        options.runtime = runtime;
        options.paths.push(folder.into());
    } else {
        for word in words {
            match word {
                "--wait" => options.wait = true,
                path => options.paths.push(PathBuf::from(path)),
            }
        }
    }
    let attaching = options.runtime.is_some();
    let ran = cellix::run(options);
    // The gits it read with end with it: each runs in a group of its own, which a terminal's
    // hang-up never reaches (the Compass test's second tab, 0.39).
    cellix_review::end_helpers();
    match ran {
        Err(e) if embedded => {
            // A fresh launch never asked for a particular runtime. Failure to
            // open its terminal or contact its server says nothing about whether
            // a previously running session has ended.
            let reason = cellix::bridge::startup_failure(e.kind(), attaching);
            eprint!("\x1b]777;cellix;1;{reason}\x1b\\");
            ExitCode::from(78)
        }
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("cellix: {e}");
            ExitCode::FAILURE
        }
    }
}

// Every test build stands in a home of its own (#166).
#[cfg(test)]
#[path = "../../test_env.rs"]
mod test_env;
