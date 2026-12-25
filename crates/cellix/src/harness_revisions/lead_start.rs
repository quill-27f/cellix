//! A local operator can open one idle native lead for a reviewed revision. A broker
//! claims the grant before probing or spawning, so losing a reply cannot open two tabs.
use super::{History, invalid, update};
use crate::ask::Cli;
use crate::hold::Locked;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Seek, Write};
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

/// Held by whoever opens a lead, from before its receipt says so until its host is recorded, and
/// what's in it says how far that came: the token's digest, and once a host is about to be
/// started, `SPAWNING`. The system lets it go with the process, so the next press can tell where
/// nothing was started from where something may have been. A server lets go of its folder before
/// its last launch is over, so holding the folder proves nothing (#347).
pub(crate) struct Opening {
    file: Locked,
    spawning: bool,
}

const SPAWNING: &str = " spawning";
const OPENING_NOW: &str = "a harness lead is being opened right now";
/// How long one that decides a press is waited for: it takes a moment, where an opening may take
/// much longer.
const OPENING_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

impl Opening {
    /// The mark beside the approval record, locked, and what it says. It's Cellix's own: owned by
    /// the person, one file under one name, holding nothing else. Anything else is left as it is,
    /// as by a link it's another file, which was emptied (codex-review).
    fn lock(root: &Path) -> io::Result<(Locked, String)> {
        Self::lock_within(root, OPENING_WAIT)
    }

    fn lock_within(root: &Path, wait: std::time::Duration) -> io::Result<(Locked, String)> {
        use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
        let path = super::record_file(&super::Workspace::open(root)?, false)?;
        let path = path.with_extension("opening");
        let mut options = std::fs::OpenOptions::new();
        options
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        let file = cellix_components::private::open_or_make(&mut options, &path)?;
        let until = std::time::Instant::now() + wait;
        loop {
            match file.try_lock() {
                Ok(()) => break,
                Err(std::fs::TryLockError::WouldBlock) if std::time::Instant::now() < until => {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                Err(std::fs::TryLockError::WouldBlock) => return Err(invalid(OPENING_NOW)),
                Err(std::fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        // Unlocked as it's let go of: a process being started here meanwhile has it open still, and
        // the next press was told that a lead is being opened when none was.
        let file = Locked(file);
        let not_ours = || {
            invalid(format!(
                "{} isn't Cellix's own mark, so it was left as it is",
                path.display()
            ))
        };
        let meta = file.metadata()?;
        // SAFETY: geteuid has no preconditions or side effects.
        if !meta.is_file() || meta.uid() != unsafe { libc::geteuid() } || meta.nlink() != 1 {
            return Err(not_ours());
        }
        let mut said = Vec::new();
        (&*file).take(256).read_to_end(&mut said)?;
        let said = String::from_utf8(said).map_err(|_| not_ours())?;
        if !said.is_empty() && !is_digest(said.strip_suffix(SPAWNING).unwrap_or(&said)) {
            return Err(not_ours());
        }
        Ok((file, said))
    }

    /// For the start `token` of `revision`, checked and still the one the record has: one that was
    /// superseded never writes over what's known of the attempt that came after it.
    pub(crate) fn begin(root: &Path, revision: &str, token: &str) -> io::Result<Self> {
        let (file, _) = Self::lock(root)?;
        let digest = digest(token);
        if !(History::read(root)?.lead_starts.get(revision))
            .is_some_and(|r| r.token_hash == digest && r.state == State::Checking)
        {
            return Err(invalid("start was superseded"));
        }
        file.set_len(0)?;
        (&*file).rewind()?;
        (&*file).write_all(digest.as_bytes())?;
        Ok(Self {
            file,
            spawning: false,
        })
    }

    /// Said just before a host is started: refused, none is.
    pub(crate) fn spawns(&mut self) -> io::Result<()> {
        if let Err(e) = (&*self.file).write_all(SPAWNING.as_bytes()) {
            self.never_ran();
            return Err(e);
        }
        self.spawning = true;
        Ok(())
    }

    /// The host is shown never to have run its program, nor to be able to.
    pub(crate) fn never_ran(&mut self) {
        self.spawning = false;
        let _ = self.file.set_len(64);
    }

    pub(crate) fn nothing_ran(&self) -> bool {
        !self.spawning
    }
}

/// The lead being moved to another agent to be started there. Held until that's recorded, so that
/// no lead is opened in between; asked as the person presses, so it waits for nobody.
pub(crate) struct Move {
    _held: Locked,
    said: String,
}

const EARLIER_OPEN: &str = "an earlier revision has a live or unconfirmed native lead";

impl Move {
    pub(crate) fn begin(root: &Path) -> io::Result<Self> {
        let (held, said) = Opening::lock_within(root, std::time::Duration::ZERO)?;
        Ok(Self { _held: held, said })
    }

    /// Whether a start there wouldn't be refused, by the very record the move is written to: it
    /// was refused with the lead moved already, which then led with nothing started.
    pub(crate) fn may(&self, history: &History) -> io::Result<()> {
        history.ensure_running()?;
        if let Some(head) = history.head() {
            startable(history, head)?;
        }
        let boot = boot_id();
        for (revision, receipt) in &history.lead_starts {
            if confirmed_ended(receipt, boot.as_deref()) {
                continue;
            }
            match receipt.state {
                // Cut short before anything was started, as `request` takes it.
                State::Opening if self.said == receipt.token_hash => {}
                State::Opening => return Err(invalid(describe(State::Opening, revision))),
                State::Opened => return Err(invalid(EARLIER_OPEN)),
                State::Requested | State::Checking | State::Blocked => {}
            }
        }
        Ok(())
    }
}

/// What a move that was refused with `why` says in the foot, and what's known of the lead by it
/// where that's that it may be running: `cli` still leads.
pub(crate) fn unmoved(why: &str, cli: Cli) -> (String, Option<crate::harness_setup::LeadIssue>) {
    if why.starts_with("harness paused by") {
        return (
            "Not moved: the harness is paused. Resume it first.".into(),
            None,
        );
    }
    let issue = issue(why, cli);
    if !issue.unsure {
        return (format!("Not moved: {}.", why.trim_end_matches('.')), None);
    }
    let said = if why.contains(OPENING_NOW) {
        "Not moved: a lead is being opened right now. Wait a moment, then try again."
    } else {
        "Not moved: the lead may be running. Look for its harness-lead tab in the Agents tab."
    };
    (said.into(), Some(issue))
}

/// Leaves the approved revision's lead at opening, with nothing to say how far that came.
#[cfg(test)]
pub(crate) fn leave_opening(root: &Path, cli: Cli) {
    update(root, |record| {
        let revision = record.head().unwrap().to_string();
        record.schema_version = record.schema_version.max(8);
        record.lead_starts.insert(
            revision,
            Receipt {
                provider: cli,
                token_hash: digest("another window's"),
                state: State::Opening,
                attempt: 1,
                boot: boot_id(),
                held: None,
                host_directory: None,
                pid: None,
                issue: None,
            },
        );
        Ok(true)
    })
    .unwrap();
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

/// Whether what a start said leaves it open whether a lead runs: it's never said to have failed
/// then.
fn unsure(why: &str) -> bool {
    let open = [
        OPENING_NOW,
        "Launch of harness-lead",
        "Opening the native lead is unconfirmed",
        "broker reply is unconfirmed",
    ];
    open.iter().any(|said| why.contains(said)) || earlier(why)
}

/// Whether what a start said is that a lead from an earlier one may still run.
fn earlier(why: &str) -> bool {
    [
        "already open",
        "termination is unconfirmed",
        "Preflight for harness-lead",
        EARLIER_OPEN,
    ]
    .iter()
    .any(|said| why.contains(said))
}

fn with_retry(why: &str, cli: Cli, again: &str) -> crate::harness_setup::LeadIssue {
    let mut help = None;
    let said = cause(why, cli, &mut help, again);
    let version = env!("CARGO_PKG_VERSION");
    let unsure = unsure(why);
    let raw = why.trim();
    // Those two say no more than what's said here already.
    let told = raw.starts_with("Launch of harness-lead") || raw == OPENING_NOW;
    let why = if raw.is_empty() || told || said.contains(raw) {
        format!("{said} (Cellix {version})")
    } else {
        format!(
            "{said} (Cellix {version}: {})",
            raw.trim_end_matches('.').replace('\n', " ")
        )
    };
    crate::harness_setup::LeadIssue { why, help, unsure }
}

/// The name of the lead's tab, where `why` has it whole, as `name` gives one.
fn named(why: &str) -> Option<&str> {
    let prefix = "harness-lead-";
    let at = why.find(prefix)?;
    let name = why.get(at..at + prefix.len() + 12)?;
    let id = &name.as_bytes()[prefix.len()..];
    id.iter().all(u8::is_ascii_hexdigit).then_some(name)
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
    // First, as the reason it gives can hold any other's words.
    if why.contains("Launch of harness-lead")
        || why.contains("Opening the native lead is unconfirmed")
    {
        *help = Some(LeadHelp::Agents);
        let tab = named(why).map_or("harness-lead tab".into(), |name| format!("tab {name}"));
        return format!(
            "The lead's start wasn't confirmed, and Cellix can't tell whether it runs, so it \
             opens no second one: two leads could do the same work. Look for its {tab} in the \
             Agents tab. If it isn't there, restart the computer, {again}"
        );
    }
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
    if why.contains("so nothing was started") {
        return format!(
            "The workspace was being stopped, so {agent} wasn't started. Wait a moment, {again}"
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
    if why.contains(OPENING_NOW) {
        return format!("A lead is being opened right now. Wait a moment, {again}");
    }
    if earlier(why) {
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
            "Launch of {name} is unconfirmed. Look for its tab in the Agents panel. If it isn't there, restart the computer before you start it again."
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
    // Held until what's decided by it is written, so no lead is opened in between; let go before
    // the broker is asked, which takes it in its turn.
    let (opening, said) = Opening::lock(root)?;
    update(root, |record| {
        eligible(record, revision, cli)?;
        startable(record, revision)?;
        // One cut short before anything was started is as one that never got so far.
        for receipt in record.lead_starts.values_mut() {
            if receipt.state == State::Opening && said == receipt.token_hash {
                receipt.state = State::Blocked;
                receipt.issue = Some("Cellix ended before it was started".into());
            }
        }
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
                if receipt.state == State::Opening && !confirmed_ended(receipt, boot.as_deref()) {
                    return Err(invalid(describe(State::Opening, revision)));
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
        let mut others = (record.lead_starts.iter()).filter(|(rev, receipt)| {
            *rev != revision && !confirmed_ended(receipt, boot.as_deref())
        });
        if let Some((rev, _)) = (others.clone()).find(|(_, r)| r.state == State::Opening) {
            return Err(invalid(describe(State::Opening, rev)));
        }
        if others.any(|(_, receipt)| receipt.state == State::Opened) {
            return Err(invalid(EARLIER_OPEN));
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
    drop(opening);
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
        .map_err(|_| unconfirmed("the workspace broker did not confirm the launch; check its version and the launch receipt"))?
        .map_err(invalid)?;
    let history = History::read(root).map_err(unconfirmed)?;
    if !history.lead_starts.get(revision).is_some_and(|r| {
        r.token_hash == digest(&token) && r.state == State::Opened && r.held.is_some()
    }) {
        return Err(unconfirmed(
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
    blocked_from(State::Checking, root, revision, token, reason)
}

/// The start `token` got as far as opening and is shown to have run nothing (`Opening`): it can
/// be tried again at once.
pub(crate) fn unopened(root: &Path, revision: &str, token: &str, reason: &str) -> io::Result<()> {
    blocked_from(State::Opening, root, revision, token, reason)
}

fn blocked_from(
    from: State,
    root: &Path,
    revision: &str,
    token: &str,
    reason: &str,
) -> io::Result<()> {
    update(root, |record| {
        let receipt = record
            .lead_starts
            .get_mut(revision)
            .filter(|r| r.token_hash == digest(token) && r.state == from)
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

/// `why`, of a start whose lead was launched, or may have been: never said to have failed.
fn unconfirmed(why: impl std::fmt::Display) -> io::Error {
    invalid(format!("Opening the native lead is unconfirmed: {why}"))
}

/// Record the host generation observed at launch. Never infer process identity from terminal text.
/// The lead runs by then, so what fails here leaves it unconfirmed.
pub(crate) fn opened(root: &Path, revision: &str, token: &str, socket: &Path) -> io::Result<()> {
    record_opened(root, revision, token, socket).map_err(unconfirmed)
}

fn record_opened(root: &Path, revision: &str, token: &str, socket: &Path) -> io::Result<()> {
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

    /// A workspace whose lead's receipt is at `state`, and its token.
    fn left_at(
        state: State,
    ) -> (
        (tempfile::TempDir, tempfile::TempDir),
        PathBuf,
        String,
        String,
    ) {
        let (home, dir, root) = super::super::folders::tests::approved();
        let revision = History::read(&root).unwrap().head().unwrap().to_string();
        let token = "a".repeat(64);
        update(&root, |record| {
            record.schema_version = record.schema_version.max(8);
            record.lead_starts.insert(
                revision.clone(),
                Receipt {
                    provider: Cli::Claude,
                    token_hash: digest(&token),
                    state,
                    attempt: 1,
                    boot: boot_id(),
                    held: None,
                    host_directory: None,
                    pid: None,
                    issue: (state == State::Blocked).then(|| "why".into()),
                },
            );
            Ok(true)
        })
        .unwrap();
        ((home, dir), root, revision, token)
    }

    /// The mark of the start `token`, as its broker makes it, with its receipt then at `Opening`.
    fn begun(root: &Path, revision: &str, token: &str) -> Opening {
        let opening = Opening::begin(root, revision, token).unwrap();
        update(root, |record| {
            record.lead_starts.get_mut(revision).unwrap().state = State::Opening;
            Ok(true)
        })
        .unwrap();
        opening
    }

    fn mark(root: &Path) -> PathBuf {
        let workspace = super::super::Workspace::open(root).unwrap();
        super::super::record_file(&workspace, false)
            .unwrap()
            .with_extension("opening")
    }

    fn state(root: &Path, revision: &str) -> State {
        History::read(root).unwrap().lead_starts[revision].state
    }

    /// A lead whose server ended after its receipt said it was opening, and before a host was
    /// started, is opened again by the next press; while another process still opens it, no
    /// press does, however asked (#347).
    #[test]
    fn a_lead_cut_short_before_its_start_can_be_opened_again() {
        let (_dirs, root, revision, token) = left_at(State::Checking);
        let opening = begun(&root, &revision, &token);
        for restart in [false, true] {
            let refused = request(&root, &revision, Cli::Claude, restart).unwrap_err();
            assert!(refused.to_string().contains(OPENING_NOW), "{refused}");
            assert_eq!(state(&root, &revision), State::Opening);
        }
        drop(opening);
        // It goes as far as looking for the broker, which this folder has none of.
        let asked = request(&root, &revision, Cli::Claude, false).unwrap_err();
        assert!(
            asked.to_string().contains("broker is unavailable"),
            "{asked}"
        );
        assert_eq!(state(&root, &revision), State::Requested);
    }

    /// One whose host may have been started isn't opened again, and what's known of it stays for
    /// the next press. So is one an earlier Cellix left, which kept no such mark (#347).
    #[test]
    fn a_lead_that_may_run_is_not_opened_again() {
        for marked in [true, false] {
            let at = if marked {
                State::Checking
            } else {
                State::Opening
            };
            let (_dirs, root, revision, token) = left_at(at);
            if marked {
                begun(&root, &revision, &token).spawns().unwrap();
            }
            for restart in [false, true, false] {
                let refused = request(&root, &revision, Cli::Claude, restart).unwrap_err();
                let issue = issue(&refused.to_string(), Cli::Claude);
                assert!(issue.unsure, "{refused}");
                for words in [
                    "can't tell whether it runs",
                    "Agents tab",
                    "restart the computer",
                ] {
                    assert!(issue.why.contains(words), "{words}: {}", issue.why);
                }
                assert_eq!(state(&root, &revision), State::Opening);
            }
        }
    }

    /// The lead is moved to be started elsewhere only where none is open, being opened or may be:
    /// one cut short before anything was started stands in no way (claude-1).
    #[test]
    fn a_lead_is_moved_only_while_none_may_run() {
        let (_dirs, root, revision, token) = left_at(State::Checking);
        let asked = || Move::begin(&root)?.may(&History::read(&root)?);
        let refused = |words: &str| {
            let (said, issue) = unmoved(&asked().unwrap_err().to_string(), Cli::Claude);
            assert!(said.contains(words), "{words}: {said}");
            assert!(issue.unwrap().unsure, "{words}");
        };
        asked().unwrap();
        let mut opening = begun(&root, &revision, &token);
        refused("being opened right now");
        opening.spawns().unwrap();
        drop(opening);
        refused("may be running");
        std::fs::write(mark(&root), digest(&token)).unwrap();
        asked().unwrap();
        update(&root, |record| {
            let receipt = record.lead_starts.get_mut(&revision).unwrap();
            receipt.state = State::Opened;
            // With no pid, its end can't be told.
            receipt.held = Some("1-2".into());
            receipt.host_directory = Some(crate::hold::folder_of(&root));
            Ok(true)
        })
        .unwrap();
        assert_eq!(state(&root, &revision), State::Opened);
        refused("may be running");
    }

    /// A lead's mark is free as soon as it's let go of, though a process being started then still
    /// has it open: a move, which waits for nobody, was told that a lead is being opened (seen as
    /// `a_lead_is_moved_only_while_none_may_run` failed beside other tests).
    #[test]
    fn a_leads_mark_is_free_once_let_go_though_a_child_has_it_open() {
        let (_dirs, root, revision, token) = left_at(State::Checking);
        let opening = begun(&root, &revision, &token);
        // The same open file, as a child has it between its fork and its exec.
        let _childs = opening.file.try_clone().unwrap();
        assert!(Move::begin(&root).is_err(), "SET-UP: it isn't held");
        drop(opening);
        let moved = Move::begin(&root).map_err(|e| e.to_string()).unwrap();
        let _childs = moved._held.try_clone().unwrap();
        drop(moved);
        Move::begin(&root).map_err(|e| e.to_string()).unwrap();
    }

    /// A pause from another process once the move has begun is seen all the same, by the record
    /// the move is written to: it changes neither the revision nor who leads (codex-review).
    #[test]
    fn a_pause_as_the_lead_is_moved_keeps_it_where_it_was() {
        use super::super::{leadership, run_control};
        let (_dirs, root, revision, _) = left_at(State::Blocked);
        let to = |provider: &str, sequence| leadership::Request {
            expected_sequence: sequence,
            approved_revision: revision.clone(),
            request_id: format!("to-{provider}"),
            action: leadership::Action::Transfer {
                provider: provider.into(),
            },
            reason: "The test's".into(),
        };
        leadership::record(&root, to("claude", 0)).unwrap();
        let begun = Move::begin(&root).unwrap();
        run_control::record(&root, "elsewhere", "Not now", None).unwrap();
        let moved = leadership::record_if(&root, to("codex", 1), |h| begun.may(h));
        let why = moved.unwrap_err().to_string();
        assert_eq!(
            unmoved(&why, Cli::Claude).0,
            "Not moved: the harness is paused. Resume it first."
        );
        let history = History::read(&root).unwrap();
        assert_eq!(
            leadership::status(&history.coordination).lead,
            Some("claude")
        );
    }

    /// A mark that's another file by a link, or that holds what Cellix never wrote, is left as it
    /// is, also where that could be part of one, and nothing is opened by it (codex-review).
    #[test]
    fn a_lead_never_writes_over_a_file_that_isnt_its_mark() {
        for said in [None, Some("mine"), Some("1234"), Some("deadbeef")] {
            let (dirs, root, revision, token) = left_at(State::Checking);
            // By a link even what reads as a mark is another's.
            let linked = digest(&token);
            let (theirs, said) = match said {
                Some(said) => {
                    std::fs::write(mark(&root), said).unwrap();
                    (mark(&root), said)
                }
                None => {
                    let theirs = dirs.0.path().join("theirs");
                    std::fs::write(&theirs, &linked).unwrap();
                    std::fs::hard_link(&theirs, mark(&root)).unwrap();
                    (theirs, linked.as_str())
                }
            };
            let refused = [
                Opening::begin(&root, &revision, &token).err().unwrap(),
                request(&root, &revision, Cli::Claude, true).unwrap_err(),
            ];
            for refused in refused {
                assert!(refused.to_string().contains("left as it is"), "{refused}");
            }
            assert_eq!(std::fs::read_to_string(&theirs).unwrap(), said);
            assert_eq!(state(&root, &revision), State::Checking);
        }
    }

    /// A start that was superseded while it was checked leaves what the later one marked: that
    /// one may run, and nothing else says so (codex-review).
    #[test]
    fn a_superseded_lead_never_writes_over_a_later_ones_mark() {
        let (_dirs, root, revision, token) = left_at(State::Checking);
        // Each alone is refused: another's token, and its own once it's past being checked.
        let other = "b".repeat(64);
        for (at, asks) in [(State::Checking, &other), (State::Opening, &token)] {
            update(&root, |record| {
                record.lead_starts.get_mut(&revision).unwrap().state = at;
                Ok(true)
            })
            .unwrap();
            let said = format!("{}{SPAWNING}", digest(&token));
            std::fs::write(mark(&root), &said).unwrap();
            let refused = Opening::begin(&root, &revision, asks);
            let refused = refused.err().unwrap().to_string();
            assert!(refused.contains("superseded"), "{refused}");
            assert_eq!(std::fs::read_to_string(mark(&root)).unwrap(), said);
        }
    }

    /// A lead that was launched is never said to have failed where that can't be recorded, nor
    /// where the record can't be read once the broker has said yes: why is said, and where to
    /// look (codex-review).
    #[test]
    fn a_launched_lead_whose_record_fails_is_not_said_to_have_failed() {
        use std::io::{BufRead, BufReader};
        use std::os::unix::fs::DirBuilderExt;
        let unsure = |failed: io::Error| {
            let issue = issue(&failed.to_string(), Cli::Claude);
            assert!(issue.unsure, "{failed}");
            assert!(issue.why.contains("can't tell whether it runs"), "{failed}");
            assert_eq!(issue.help, Some(crate::harness_setup::LeadHelp::Agents));
        };
        // Recorded just after the launch.
        let (_dirs, root, revision, token) = left_at(State::Checking);
        begun(&root, &revision, &token).spawns().unwrap();
        std::fs::write(mark(&root).with_extension("json"), "{").unwrap();
        unsure(opened(&root, &revision, &token, &root.join("7-7.sock")).unwrap_err());

        // Read once a broker, stood in for here, has said it opened.
        let (_dirs, root, revision, _) = left_at(State::Blocked);
        let socket = cellix_agent::socket_path(&root);
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(socket.parent().unwrap())
            .unwrap();
        let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
        let record = mark(&root).with_extension("json");
        let broker = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut asked = String::new();
            BufReader::new(&stream).read_line(&mut asked).unwrap();
            assert!(asked.starts_with("harness-start "), "{asked}");
            std::fs::write(record, "{").unwrap();
            writeln!(&stream, "{}", reply(Ok("Opened".into()))).unwrap();
        });
        unsure(request(&root, &revision, Cli::Claude, false).unwrap_err());
        broker.join().unwrap();
        let _ = std::fs::remove_file(socket);
    }

    /// A failure shown to have run nothing lets the revision be tried again at once (#347).
    #[test]
    fn a_lead_that_failed_before_its_start_is_not_left_opening() {
        use std::os::unix::ffi::OsStringExt;
        let (_dirs, root, revision, token) = left_at(State::Checking);
        let prepared = Prepared {
            revision: revision.clone(),
            token,
            cli: Cli::Claude,
            program: crate::harness_discovery::NativeProgram {
                executable: std::ffi::OsString::from_vec(b"/nowhere/\xff".to_vec()).into(),
                search_path: "/usr/bin".into(),
            },
        };
        let refused =
            crate::broker::open_lead_for_test(&root, Default::default(), prepared).unwrap_err();
        assert!(refused.to_string().contains("must be UTF-8"), "{refused}");
        assert_eq!(state(&root, &revision), State::Blocked);
    }

    /// A lead refused because the workspace is being stopped ran nothing, so its revision can be
    /// opened again at once: refused before it's marked as opening, or at its spawn, once a stop
    /// was decided meanwhile (codex-review on #347's gate, 2).
    #[test]
    fn a_lead_refused_as_the_workspace_stops_can_be_opened_again() {
        for decided_at_spawn in [false, true] {
            let (_home, _dir, root) = super::super::folders::tests::approved();
            let revision = History::read(&root).unwrap().head().unwrap().to_string();
            let token = "a".repeat(64);
            update(&root, |record| {
                record.schema_version = record.schema_version.max(8);
                record.lead_starts.insert(
                    revision.clone(),
                    Receipt {
                        provider: Cli::Claude,
                        token_hash: digest(&token),
                        state: State::Checking,
                        attempt: 1,
                        boot: boot_id(),
                        held: None,
                        host_directory: None,
                        pid: None,
                        issue: None,
                    },
                );
                Ok(true)
            })
            .unwrap();
            let state = |root: &Path, revision: &str| {
                History::read(root).unwrap().lead_starts[revision].state
            };
            let ledger = crate::ledger::Ledger::default();
            if decided_at_spawn {
                let (ledger, root, revision) = (ledger.clone(), root.clone(), revision.clone());
                crate::ledger::BEFORE_SPAWN.with(|then| {
                    *then.borrow_mut() = Some(Box::new(move || {
                        assert_eq!(state(&root, &revision), State::Opening);
                        ledger.ends();
                    }));
                });
            } else {
                assert!(ledger.shut(1));
            }
            let prepared = Prepared {
                revision: revision.clone(),
                token,
                cli: Cli::Claude,
                program: crate::harness_discovery::NativeProgram {
                    executable: "/nowhere/claude".into(),
                    search_path: "/usr/bin".into(),
                },
            };
            let refused = crate::broker::open_lead_for_test(&root, ledger.clone(), prepared);
            let refused = refused.unwrap_err().to_string();
            assert!(refused.contains("nothing was started"), "{refused}");
            assert_eq!(
                state(&root, &revision),
                State::Blocked,
                "{decided_at_spawn}"
            );
            assert!(ledger.is_empty(), "it's named as one that may run");
            // Asked again, it goes as far as looking for the broker, which this folder has none of.
            let again = request(&root, &revision, Cli::Claude, false).unwrap_err();
            let again = again.to_string();
            assert!(again.contains("broker is unavailable"), "{again}");
        }
    }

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
        assert!(said.contains("can't tell whether it runs"), "{said}");
        let version = env!("CARGO_PKG_VERSION");
        // Said once, with the tab's own name: a person can have more than one.
        assert!(
            said.contains("Look for its tab harness-lead-0123456789ab in the Agents tab."),
            "{said}"
        );
        assert!(
            said.ends_with(&format!("press Retry. (Cellix {version})")),
            "{said}"
        );
        let said = explain(OPENING_NOW, Cli::Claude);
        assert!(
            said.ends_with(&format!("press Retry. (Cellix {version})")),
            "{said}"
        );
        // A reason of its own is kept.
        let said = explain(&unconfirmed("disk full").to_string(), Cli::Claude);
        assert!(
            said.contains("its harness-lead tab in the Agents tab"),
            "{said}"
        );
        assert!(said.contains("disk full)"), "{said}");
        let said = explain("native_output_unavailable", Cli::Codex);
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
