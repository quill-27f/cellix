//! `cellix server` on a workspace's machine, run by Desktop over its own connection there: the
//! CLI beside Desktop here, or on another machine the Cellix Desktop installs there, as its
//! sessions are listed. Restart Workspace Server runs it (#116); #107's list of a machine's
//! servers, and its Stop, run it too.
use crate::{Bookmark, Kind, bootstrap, folders};
use std::io::Read;
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// How long a run on another machine may take: it may install Cellix first, as discovery does,
/// and a restart waits for a hung server to go.
const WAIT: Duration = Duration::from_secs(125);

/// What `cellix server` said: its exit code (`cellix::server_cli::code`), what it printed, and
/// the reason it gave when it failed, its last `cellix server: ` line.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Ran {
    pub code: i32,
    pub out: Vec<u8>,
    pub said: String,
}

/// The exit codes `cellix server` gives, as `cellix::server_cli::code` says them.
pub(super) mod code {
    pub const DONE: i32 = 0;
    pub const NOT_RUNNING: i32 = 3;
    pub const HUNG: i32 = 5;
    /// It runs what can't move to a new server, as an agent's conversation over ACP, and
    /// ending that wasn't confirmed (1.29): what would end is named on standard output.
    pub const STAYING: i32 = 6;
}

/// `cellix server ARGS [FOLDER]` on `machine`.
pub(super) fn command(machine: &Bookmark, args: &[&str], folder: Option<&str>) -> Option<Command> {
    let mut command = match machine.kind {
        Kind::Local => {
            let mut command = Command::new(crate::local_cli());
            // The folder after `--`, so one named like a flag is only ever a folder.
            command
                .arg("server")
                .args(args)
                .args(folder.map(|f| ["--", f]).into_iter().flatten());
            command.stdout(Stdio::piped());
            command
        }
        Kind::Ssh | Kind::Vitrine | Kind::RemoteCommand => {
            folders::batch_command(machine, &bootstrap::server_command(args, folder))?
        }
        Kind::Shell | Kind::Custom => return None,
    };
    // Never a person's input: where it would ask, as a restart of a server that doesn't answer
    // does in a terminal, it says so and ends instead, and Desktop asks.
    command.stdin(Stdio::null());
    Some(command)
}

/// Runs `cellix server ARGS [FOLDER]` as `command` made it for a machine, and gives what it
/// said; the reason it couldn't be run, or reach the machine, otherwise. It may run on a thread
/// of its own; the command is made on the calling thread, where a test's hooks are
/// (`crate::TEST_CLI`).
pub(super) fn run_command(command: Option<Command>) -> Result<Ran, String> {
    let mut command = command.ok_or("Cellix doesn't run servers on this machine.")?;
    // Its reasons go to a file, read once it ends: a pipe nobody read could fill and hold it.
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    command.stderr(errors.try_clone().map_err(|e| e.to_string())?);
    let never = AtomicBool::new(false);
    let (status, out) =
        folders::batch_output(command, &never, WAIT).map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => {
                "The machine didn't answer in time. Check the connection.".to_string()
            }
            _ => "Couldn't reach the machine. Check the connection and sign-in.".to_string(),
        })?;
    let mut text = String::new();
    use std::io::Seek;
    let _ = errors.rewind();
    let _ = errors.read_to_string(&mut text);
    Ok(Ran {
        code: status.code().unwrap_or(-1),
        out,
        said: reason(&text),
    })
}

/// The reason `cellix server` gave, its last line that says one, without its name.
fn reason(errors: &str) -> String {
    errors
        .lines()
        .rev()
        .find_map(|line| line.trim().strip_prefix("cellix server: "))
        .unwrap_or_default()
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It runs where the workspace is: the local CLI, or over the machine's own connection
    /// through the Cellix Desktop installs there, naming the folder as a shell there takes it.
    #[test]
    fn a_server_command_runs_where_the_workspace_is() {
        let local = Bookmark {
            kind: Kind::Local,
            directory: "/work/orchard".into(),
            ..Default::default()
        };
        let local = command(&local, &["restart"], Some("/work/orchard")).unwrap();
        let args: Vec<_> = local
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["server", "restart", "--", "/work/orchard"]);

        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "~/my orchard".into(),
            ..Default::default()
        };
        let far = command(&far, &["restart", "--force"], Some("~/my orchard")).unwrap();
        assert_eq!(far.get_program(), "ssh");
        let script = far
            .get_args()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(script.contains("server"), "{script}");
        assert!(script.contains("--force"), "{script}");
        assert!(script.contains("\"$HOME\"/"), "{script}");
        assert!(
            script.contains("cellix server restart"),
            "the Cellix there must have it, or Desktop's is installed: {script}"
        );

        let shell = Bookmark {
            kind: Kind::Shell,
            ..Default::default()
        };
        assert!(command(&shell, &["restart"], None).is_none());
    }

    /// The folder is always the one word after `--`, however it's spelled: a far bookmark's
    /// folder called `--all` restarted every server on that machine (Codex's restart review, 1).
    /// A Cellix there from before `--` fails on it rather than take it for a flag.
    #[test]
    fn a_folder_named_like_a_flag_is_passed_after_two_dashes() {
        let local = Bookmark {
            kind: Kind::Local,
            directory: "--all".into(),
            ..Default::default()
        };
        let local = command(&local, &["restart"], Some("--all")).unwrap();
        let args: Vec<_> = local
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        assert_eq!(args, ["server", "restart", "--", "--all"]);
        let far = Bookmark {
            kind: Kind::Ssh,
            host: "far".into(),
            directory: "--force".into(),
            ..Default::default()
        };
        let far = command(&far, &["restart"], Some("--force")).unwrap();
        let script = far
            .get_args()
            .last()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        assert!(script.contains("'restart' '--' '--force'"), "{script}");
        for kind in [Kind::Local, Kind::Ssh] {
            let entry = Bookmark {
                kind,
                host: "far".into(),
                directory: "--all".into(),
                ..Default::default()
            };
            let copied = crate::restart::next_step(&entry);
            assert!(copied.contains("restart -- "), "{copied}");
        }
    }

    /// The reason is the CLI's own last line, whatever ssh or an install said before it.
    #[test]
    fn the_reason_is_what_cellix_server_said_last() {
        let said = "Warning: Permanently added 'far' to the list of known hosts.\n\
                    cellix server: the server for /w (process 9) doesn't answer.\n";
        assert_eq!(
            reason(said),
            "the server for /w (process 9) doesn't answer."
        );
        assert_eq!(reason("ssh: connect to host far: Connection refused\n"), "");
    }
}
