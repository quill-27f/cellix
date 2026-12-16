//! A local operator can open one idle native lead for a reviewed revision. A broker
//! claims the grant before probing or spawning, so losing a reply cannot open two tabs.
use super::{History, invalid, update};
use crate::ask::Cli;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum State {
    Requested,
    Checking,
    Blocked,
    Opening,
    Opened,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Receipt {
    provider: Cli,
    token_hash: String,
    state: State,
    attempt: u32,
    boot: Option<String>,
    held: Option<String>,
    host_directory: Option<PathBuf>,
    pid: Option<i32>,
    issue: Option<String>,
}

pub(crate) fn name(revision: &str) -> String {
    format!("harness-lead-{}", &revision[..12])
}

fn digest(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

fn eligible(history: &History, revision: &str, cli: Cli) -> io::Result<()> {
    history.ensure_running()?;
    if history.head() != Some(revision) {
        return Err(invalid("the active harness revision changed; reopen setup"));
    }
    let proposal = &history.revision(revision)?.proposal;
    if !matches!(cli, Cli::Claude | Cli::Codex) {
        return Err(invalid("select the native Claude or Codex lead"));
    }
    if super::leadership::initial_sequence(history, cli.program())?.is_some()
        && let Some(preference) = &proposal.strategy.preferred_lead
        && Cli::from_setting(preference) != Some(cli)
    {
        return Err(invalid(
            "the selected provider differs from the approved lead preference",
        ));
    }
    Ok(())
}

/// Whether this start can open the lead: one whose model the harness pins it can't check, so
/// that lead is opened by hand. Who leads is recorded before this, so a lead opened by hand
/// is given work all the same: with nobody recorded, Manage harness sent the person back to
/// a start that could only refuse.
fn startable(history: &History, revision: &str) -> io::Result<()> {
    if history
        .revision(revision)?
        .proposal
        .strategy
        .has_model_pin()
    {
        return Err(invalid(
            "this start path cannot verify the approved model pin; open the exact native configuration manually",
        ));
    }
    Ok(())
}

/// Why the lead didn't start, as the person reads it where they asked for it: the cause in
/// plain words and what to do next, then what the start itself said and which Cellix said
/// it. A lead that didn't start on a remote Linux machine was reported in the person's words
/// only, and the cause was never found: the words a report copies now carry both.
pub fn explain(why: &str, cli: Cli) -> String {
    issue(why, cli).why
}

pub(crate) fn issue(why: &str, cli: Cli) -> crate::harness_setup::LeadIssue {
    with_retry(why, cli, "then press Retry.")
}

pub(crate) fn at_approval(why: &str, cli: Cli) -> crate::harness_setup::LeadIssue {
    with_retry(why, cli, "then retry in Manage harness.")
}

fn with_retry(why: &str, cli: Cli, again: &str) -> crate::harness_setup::LeadIssue {
    let mut help = None;
    let said = cause(why, cli, &mut help, again);
    let version = env!("CARGO_PKG_VERSION");
    let raw = why.trim();
    let why = if raw.is_empty() || said.contains(raw) {
        format!("{said} (Cellix {version})")
    } else {
        format!(
            "{said} (Cellix {version}: {})",
            raw.trim_end_matches('.').replace('\n', " ")
        )
    };
    crate::harness_setup::LeadIssue { why, help }
}

/// Keep each remedy with the diagnosis that offers it.
fn cause(
    why: &str,
    cli: Cli,
    help: &mut Option<crate::harness_setup::LeadHelp>,
    again: &str,
) -> String {
    use crate::harness_setup::LeadHelp;
    let program = cli.program();
    let agent = crate::harness_setup::agent_name(program);
    let by_hand = format!(
        "Or open the lead by hand, from the Project lead role in the Agents tab: the harness \
         records {agent} as its lead either way, so work you assign reaches it."
    );
    if why.contains("override conflicts with subscription-only launch") {
        *help = Some(LeadHelp::Terminal);
        let key = why
            .split_once(" is set")
            .map_or("An API key or endpoint variable", |(key, _)| key);
        return format!(
            "{key} is set where Cellix runs, and Cellix starts the harness lead only on your \
             {agent} subscription sign-in, never on an API key, token or other endpoint. Unset \
             it in the shell you open Cellix from and open Cellix again, {again} {by_hand}"
        );
    }
    if why.contains("subscription login was not confirmed") {
        *help = Some(LeadHelp::Terminal);
        let check = match cli {
            Cli::Codex => "`codex login status` must say ChatGPT",
            _ => "`claude auth status` must say claude.ai",
        };
        return format!(
            "{check}. If you aren’t signed in with a subscription, run {program} to sign in, {again}"
        );
    }
    if why.contains("native_cli_unavailable") {
        *help = Some(LeadHelp::Terminal);
        return format!(
            "Cellix couldn't find {program} on the PATH it was opened with, outside this \
             project. Install it or put it on that PATH and open Cellix again, {again}"
        );
    }
    if why.contains("native_config_location_untrusted") {
        *help = Some(LeadHelp::Terminal);
        return format!(
            "{agent}'s settings folder is inside this project, where the project's own files \
             could change how its lead runs. Keep HOME and {agent}'s settings outside the \
             project, {again}"
        );
    }
    if why.contains("model pin") {
        *help = Some(LeadHelp::Agents);
        return format!(
            "The approved harness pins {agent}'s model, which this start can't check. Open the \
             lead by hand, from the Project lead role in the Agents tab, with that model: the \
             harness records {agent} as its lead, so work you assign reaches it."
        );
    }
    if why.contains("harness paused") {
        return format!("The harness is paused. Resume it under Work above, {again}");
    }
    if why.contains("disabled in Cellix settings") {
        *help = Some(LeadHelp::Settings);
        return format!("{agent} is turned off in Cellix's settings. Turn it on, {again}");
    }
    if why.contains("marked unavailable") {
        return format!(
            "{agent} is marked unavailable for this harness. Mark it available under Who \
             leads, {again}"
        );
    }
    if why.contains("differs from the current project lead")
        || why.contains("differs from the approved lead preference")
        || why.contains("existing launch is for")
    {
        return format!(
            "The harness's lead is another agent than {agent}. Move the lead under Who leads, \
             {again}"
        );
    }
    if why.contains("already open")
        || why.contains("termination is unconfirmed")
        || why.contains("Launch of harness-lead")
        || why.contains("Preflight for harness-lead")
        || why.contains("live or unconfirmed native lead")
        || why.contains("Opening the native lead is unconfirmed")
    {
        *help = Some(LeadHelp::Agents);
        return format!(
            "A lead from an earlier start may still be running. Find its harness-lead tab in \
             the Agents tab: use it, or close it and {again}"
        );
    }
    if why.contains("broker is unavailable") || why.contains("broker reply is unconfirmed") {
        return format!(
            "Cellix's workspace broker didn't answer. Close this workspace and open it again, \
             {again}"
        );
    }
    // A probe's own code, one word in snake case: what running the program to read its
    // sign-in came to.
    let raw = !why.is_empty() && why.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    if raw {
        *help = Some(LeadHelp::Terminal);
        return format!(
            "Cellix couldn't read {agent}'s sign-in. Check that {program} runs here and is \
             signed in with a subscription, {again}"
        );
    }
    format!("{}. Fix that, {again}", why.trim_end_matches('.'))
}

pub(super) fn validate(record: &History) -> io::Result<()> {
    for (revision, receipt) in &record.lead_starts {
        record.revision(revision)?;
        if receipt.provider == Cli::Gemini
            || !is_digest(&receipt.token_hash)
            || receipt.attempt == 0
            || (receipt.state == State::Opened) != receipt.held.is_some()
            || receipt.held.is_some() != receipt.host_directory.is_some()
            || receipt.host_directory.as_ref().is_some_and(|p| {
                !p.is_absolute()
                    || p.file_name() != crate::hold::folder_of(&record.workspace.path).file_name()
                    || p.components()
                        .any(|c| matches!(c, std::path::Component::ParentDir))
            })
            || receipt
                .pid
                .is_some_and(|p| p <= 0 || receipt.state != State::Opened)
            || (receipt.state == State::Blocked) != receipt.issue.is_some()
            || receipt
                .issue
                .as_deref()
                .is_some_and(|s| s.chars().count() > 256 || s.chars().any(char::is_control))
            || receipt
                .boot
                .as_deref()
                .is_some_and(|uuid| !valid_boot_id(uuid))
            || receipt.held.as_ref().is_some_and(|s| {
                s.is_empty() || s.len() > 64 || !s.bytes().all(|c| c.is_ascii_digit() || c == b'-')
            })
        {
            return Err(invalid("invalid native lead start receipt"));
        }
    }
    Ok(())
}

pub(crate) fn is_digest(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn describe(state: State, revision: &str) -> String {
    let name = name(revision);
    match state {
        State::Requested => format!("{name} awaits the workspace broker."),
        State::Blocked => format!("The last preflight for {name} stopped before launch."),
        State::Checking => {
            format!("Preflight for {name} is unconfirmed. Inspect the workspace before recovery.")
        }
        State::Opening => format!(
            "Launch of {name} is unconfirmed. Inspect the existing session and broker before recovery."
        ),
        State::Opened => format!(
            "The broker recorded opening {name}. Consult the Agents panel for current readiness. It was given its role as its first turn."
        ),
    }
}

/// A machine boot ID is a stronger recovery witness than wall-clock timestamps.
fn valid_boot_id(uuid: &str) -> bool {
    uuid.len() == 36
        && uuid.bytes().enumerate().all(|(i, b)| {
            if matches!(i, 8 | 13 | 18 | 23) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
}

fn boot_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    let value = {
        let output = std::process::Command::new("/usr/sbin/sysctl")
            .args(["-n", "kern.bootsessionuuid"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        String::from_utf8(output.stdout).ok()?
    };
    #[cfg(target_os = "linux")]
    let value = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    let value = String::new();
    let uuid = value.trim();
    valid_boot_id(uuid).then(|| uuid.to_ascii_lowercase())
}

fn confirmed_ended(receipt: &Receipt, boot: Option<&str>) -> bool {
    if !matches!(receipt.state, State::Opening | State::Opened) {
        return false;
    }
    if matches!((receipt.boot.as_deref(), boot), (Some(old), Some(current)) if old != current) {
        return true;
    }
    let Some(pid) = receipt.pid.filter(|&pid| pid > 0) else {
        return false;
    };
    // Signal zero makes a presence check only. PID reuse conservatively leaves the
    // old receipt in place until the process exits or a later boot is observed.
    // The host drains its final output and reports EXITED after the native process
    // terminates. Wait for its socket to retire so an immediate approved restart
    // cannot collide with the original session still present in the broker.
    let (Some(held), Some(folder)) = (&receipt.held, &receipt.host_directory) else {
        return false;
    };
    let socket = folder.join(format!("{held}.sock"));
    let retired =
        std::fs::symlink_metadata(socket).is_err_and(|e| e.kind() == io::ErrorKind::NotFound);
    retired
        && (unsafe { libc::kill(pid, 0) }) == -1
        && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

impl History {
    pub fn has_lead_start(&self) -> bool {
        self.head()
            .is_some_and(|head| self.lead_starts.contains_key(head))
    }
}

pub fn inspect(root: &Path) -> io::Result<serde_json::Value> {
    let record = History::read(root)?;
    let revision = record.head().ok_or_else(|| invalid("no active harness"))?;
    let receipt = record.lead_starts.get(revision).map(|r| serde_json::json!({"provider":r.provider,"attempt":r.attempt,"state":r.state, "issue":r.issue, "held_generation":r.held,"termination_confirmed": confirmed_ended(r, boot_id().as_deref())}));
    Ok(serde_json::json!({"revision":revision,"session":name(revision),"launch":receipt}))
}

/// The caller must display the reviewed proposal and obtain terminal consent first.
pub fn request(root: &Path, revision: &str, cli: Cli, restart: bool) -> io::Result<String> {
    let observed = History::read(root)?;
    eligible(&observed, revision, cli)?;
    // Who leads is recorded before anything that would stop only this start.
    if let Some(expected_sequence) = super::leadership::initial_sequence(&observed, cli.program())?
    {
        use super::leadership::{Action, Request};
        super::leadership::record(
            root,
            Request {
                expected_sequence,
                approved_revision: revision.to_owned(),
                request_id: format!("initial-lead-{}-{}", &revision[..12], cli.program()),
                action: Action::Transfer {
                    provider: cli.program().to_owned(),
                },
                reason: "The operator selected this native lead in the activation survey.".into(),
            },
        )?;
    }
    startable(&observed, revision)?;
    let mut random = [0; 32];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut random)?;
    let token = format!("{:x}", Sha256::digest(random));
    let mut prior = None;
    let boot = boot_id();
    update(root, |record| {
        eligible(record, revision, cli)?;
        startable(record, revision)?;
        let mut attempt = 1;
        if let Some(receipt) = record.lead_starts.get(revision) {
            attempt = receipt
                .attempt
                .checked_add(1)
                .ok_or_else(|| invalid("launch attempt limit reached"))?;
            if !matches!(receipt.state, State::Requested | State::Blocked) {
                if !restart {
                    if confirmed_ended(receipt, boot.as_deref()) {
                        return Err(invalid(format!(
                            "The previous lead ended. Type restart {} to open a new session.",
                            cli.program()
                        )));
                    }
                    if receipt.provider != cli {
                        return Err(invalid(format!(
                            "The existing launch is for {}. Inspect its session before opening a different provider.",
                            receipt.provider.program()
                        )));
                    }
                    prior = Some(receipt.state);
                    return Ok(false);
                }
                if receipt.state != State::Checking && !confirmed_ended(receipt, boot.as_deref()) {
                    return Err(invalid(
                        "previous lead termination is unconfirmed; inspect its tab and broker",
                    ));
                }
            }
        } else if restart {
            return Err(invalid("no previous start to recover"));
        }
        if record.lead_starts.iter().any(|(rev, receipt)| {
            rev != revision
                && matches!(receipt.state, State::Opening | State::Opened)
                && !confirmed_ended(receipt, boot.as_deref())
        }) {
            return Err(invalid(
                "an earlier revision has a live or unconfirmed native lead",
            ));
        }
        record.schema_version = record.schema_version.max(8);
        record.lead_starts.insert(
            revision.into(),
            Receipt {
                provider: cli,
                token_hash: digest(&token),
                state: State::Requested,
                attempt,
                boot,
                held: None,
                host_directory: None,
                pid: None,
                issue: None,
            },
        );
        Ok(true)
    })?;
    if let Some(prior) = prior {
        let status = describe(prior, revision);
        return if prior == State::Opened {
            Ok(status)
        } else {
            Err(invalid(status))
        };
    }
    let line = format!("harness-start {revision} {token}");
    let reply = cellix_agent::request(root, &line).map_err(|e| {
        if matches!(e.kind(), io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused) {
            invalid("The workspace broker is unavailable. Open this workspace in Cellix and repeat setup to start the approved lead.")
        } else {
            invalid("The broker reply is unconfirmed. Inspect the Agents panel or repeat setup to check the durable launch receipt.")
        }
    })?;
    let message = serde_json::from_str::<Result<String, String>>(&reply)
        .map_err(|_| invalid("the workspace broker did not confirm the launch; check its version and the launch receipt"))?
        .map_err(invalid)?;
    let history = History::read(root)?;
    if !history.lead_starts.get(revision).is_some_and(|r| {
        r.token_hash == digest(&token) && r.state == State::Opened && r.held.is_some()
    }) {
        return Err(invalid(
            "no matching durable host receipt; inspect the workspace before recovery",
        ));
    }
    Ok(message)
}

pub(crate) fn reply(answer: io::Result<String>) -> String {
    serde_json::json!(answer.map_err(|e| e.to_string())).to_string()
}

pub(crate) struct Prepared {
    pub revision: String,
    pub token: String,
    pub cli: Cli,
    pub program: crate::harness_discovery::NativeProgram,
}

fn enabled(root: &Path, cli: Cli) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let user = crate::settings::Settings::user_file()
        .ok_or_else(|| invalid("missing user settings path"))?;
    for file in [
        super::no_follow(&user),
        super::local_file(root, c"settings.json"),
    ] {
        let file = match file {
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            other => other?,
        };
        if file.metadata()?.nlink() != 1 {
            return Err(invalid("settings must be a regular file with one link"));
        }
        let settings: crate::settings::Settings =
            serde_json::from_slice(&super::bounded(file, 1024 * 1024)?)?;
        if settings
            .disabled_agents
            .iter()
            .any(|id| id == cli.program())
        {
            return Err(invalid("the native agent is disabled in Cellix settings"));
        }
    }
    Ok(())
}

/// The broker connection thread performs the bounded account check before passing
/// the prepared executable to the desk. A disconnected desk never received a launch.
pub(crate) fn prepare(
    root: &Path,
    grant: &str,
    send: impl FnOnce(Prepared) -> io::Result<()>,
) -> io::Result<()> {
    let (revision, token) = grant
        .split_once(' ')
        .filter(|(r, t)| is_digest(r) && is_digest(t))
        .ok_or_else(|| invalid("invalid lead grant"))?;
    let record = History::read(root)?;
    if !record.lead_starts.get(revision).is_some_and(|receipt| {
        receipt.state == State::Requested && receipt.token_hash == digest(token)
    }) {
        return Err(invalid("no matching unused operator grant"));
    }
    let cli = transition(root, revision, token, State::Requested, State::Checking)?;
    let preflight = || -> io::Result<()> {
        enabled(root, cli)?;
        let program = crate::harness_discovery::subscription_program(root, cli)?;
        send(Prepared {
            revision: revision.to_owned(),
            token: token.to_owned(),
            cli,
            program,
        })
    };
    if let Err(e) = preflight() {
        blocked(root, revision, token, &e.to_string())?;
        return Err(e);
    }
    Ok(())
}

pub(crate) fn blocked(root: &Path, revision: &str, token: &str, reason: &str) -> io::Result<()> {
    update(root, |record| {
        let receipt = record
            .lead_starts
            .get_mut(revision)
            .filter(|r| r.token_hash == digest(token) && r.state == State::Checking)
            .ok_or_else(|| invalid("start was superseded"))?;
        receipt.state = State::Blocked;
        receipt.issue = Some(
            reason
                .chars()
                .filter(|c| !c.is_control())
                .take(256)
                .collect(),
        );
        Ok(true)
    })
}

pub(crate) fn transition(
    root: &Path,
    revision: &str,
    token: &str,
    from: State,
    to: State,
) -> io::Result<Cli> {
    let mut provider = None;
    update(root, |record| {
        let receipt = record
            .lead_starts
            .get(revision)
            .ok_or_else(|| invalid("no approved start request"))?;
        if !is_digest(token) || receipt.token_hash != digest(token) || receipt.state != from {
            return Err(invalid("incorrect or already used start grant"));
        }
        if matches!(to, State::Checking | State::Opening) {
            eligible(record, revision, receipt.provider)?;
            startable(record, revision)?;
            if to == State::Opening {
                enabled(root, receipt.provider)?;
            }
        }
        provider = Some(receipt.provider);
        record.lead_starts.get_mut(revision).unwrap().state = to;
        Ok(true)
    })?;
    provider.ok_or_else(|| invalid("missing start provider"))
}

/// Record the host generation observed at launch. Never infer process identity from terminal text.
pub(crate) fn opened(root: &Path, revision: &str, token: &str, socket: &Path) -> io::Result<()> {
    let held = socket
        .file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| invalid("missing host generation"))?
        .to_owned();
    let folder = dunce::canonicalize(
        socket
            .parent()
            .ok_or_else(|| invalid("missing host directory"))?,
    )?;
    let pid = super::no_follow(&socket.with_extension("pid"))
        .and_then(|f| super::bounded(f, 32))
        .ok()
        .and_then(|b| std::str::from_utf8(&b).ok()?.trim().parse::<i32>().ok())
        .filter(|&p| p > 0);
    update(root, |record| {
        let receipt = record
            .lead_starts
            .get_mut(revision)
            .filter(|r| r.token_hash == digest(token) && r.state == State::Opening)
            .ok_or_else(|| invalid("the launch receipt changed"))?;
        receipt.held = Some(held);
        receipt.host_directory = Some(folder);
        receipt.pid = pid;
        receipt.state = State::Opened;
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each way a start fails is said as its cause and the next step: the variable that's set
    /// by name, a broker that didn't answer as that (it read as an earlier lead still running,
    /// from its word "unconfirmed"), a probe's code with what was being read, and anything
    /// else as it came, with how to try again.
    #[test]
    fn a_failed_start_says_its_cause_and_the_next_step() {
        let said = explain(
            "CLAUDE_CODE_OAUTH_TOKEN is set: provider credential or endpoint override conflicts \
             with subscription-only launch",
            Cli::Claude,
        );
        assert!(
            said.starts_with("CLAUDE_CODE_OAUTH_TOKEN is set where Cellix runs"),
            "{said}"
        );
        assert!(said.contains("Unset it"), "{said}");
        let said = explain(
            "The broker reply is unconfirmed. Inspect the Agents panel or repeat setup to check \
             the durable launch receipt.",
            Cli::Codex,
        );
        assert!(said.contains("workspace broker didn't answer"), "{said}");
        let said = explain(
            "Launch of harness-lead-0123456789ab is unconfirmed. Inspect the existing session.",
            Cli::Claude,
        );
        assert!(said.contains("may still be running"), "{said}");
        let said = explain("native_output_unavailable", Cli::Codex);
        let version = env!("CARGO_PKG_VERSION");
        assert!(
            said.starts_with("Cellix couldn't read Codex's sign-in. Check that codex runs")
                && said.ends_with(&format!("(Cellix {version}: native_output_unavailable)")),
            "{said}"
        );
        let said = explain("a native subscription login was not confirmed", Cli::Codex);
        assert!(said.contains("`codex login status`"), "{said}");
        let said = explain("something new.", Cli::Claude);
        assert_eq!(
            said,
            format!("something new. Fix that, then press Retry. (Cellix {version})")
        );
    }

    /// A start explained in plain words still carries what it said, and which Cellix said it,
    /// so a report copied from another machine has the cause: the remote lead that didn't
    /// start was only ever described.
    #[test]
    fn a_failed_start_keeps_its_own_words_and_the_version_for_a_report() {
        let version = env!("CARGO_PKG_VERSION");
        let said = explain(
            "The broker reply is unconfirmed. Inspect the Agents panel or repeat setup to check \
             the durable launch receipt.",
            Cli::Codex,
        );
        assert!(said.contains("workspace broker didn't answer"), "{said}");
        assert!(
            said.ends_with(&format!(
                "(Cellix {version}: The broker reply is unconfirmed. Inspect the Agents panel \
                 or repeat setup to check the durable launch receipt)"
            )),
            "{said}"
        );
        // On one line, however many the start's own words had.
        let said = explain(
            "native_cli_unavailable\ncodex: not found in /usr/local/bin:/usr/bin",
            Cli::Codex,
        );
        assert!(said.starts_with("Cellix couldn't find codex"), "{said}");
        assert!(
            said.ends_with(&format!(
                "(Cellix {version}: native_cli_unavailable codex: not found in \
                 /usr/local/bin:/usr/bin)"
            )),
            "{said}"
        );
    }
}
