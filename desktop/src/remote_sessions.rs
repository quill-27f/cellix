//! One noninteractive setup command, then a passive query for live brokers.
//! Run on the machine worker. Never interpret banners or errors as workspaces.
use crate::{Bookmark, Kind, bootstrap, folders};
use std::{io, sync::atomic::AtomicBool, time::Duration};

const LOGIN: &str = "Check your connection and sign-in, then retry machine setup.";
const INVALID: &str = "Cellix returned an invalid workspace list. Check the remote CLI version.";

fn discover(machine: &Bookmark, cancel: &AtomicBool) -> Result<Vec<(String, String)>, String> {
    let cmd = folders::batch_command(machine, &bootstrap::sessions_command()).ok_or(LOGIN)?;
    // The installer allows 15s for checksums and 90s for the archive, after login.
    let (status, bytes) =
        folders::batch_output(cmd, cancel, Duration::from_secs(125)).map_err(|e| {
            match e.kind() {
                io::ErrorKind::TimedOut => {
                    "Machine setup timed out. Check the connection and retry."
                }
                _ => LOGIN,
            }
        })?;
    match status.code() {
        Some(0) => parse(&bytes),
        Some(69) if machine.kind == Kind::Vitrine => {
            Err("Console only. Choose Add workspace and enter a folder to sign in and set up Cellix. Automatic discovery needs SSH or Vitrine command support.".into())
        }
        Some(78) => Err(install_error(&bytes)),
        _ => Err(LOGIN.into()),
    }
}

fn install_error(bytes: &[u8]) -> String {
    if bytes.ends_with(b"\x1b]777;cellix;1;unsupported\x1b\\") {
        format!(
            "Install Cellix {} manually on this machine.",
            env!("CARGO_PKG_VERSION")
        )
    } else if bytes.ends_with(b"\x1b]777;cellix;1;integrity\x1b\\") {
        "Cellix package verification failed. Check the release and retry.".into()
    } else if bytes.ends_with(b"\x1b]777;cellix;1;version\x1b\\") {
        "The remote CLI lacks workspace discovery. Update Cellix Desktop and retry.".into()
    } else {
        "Cellix install failed. Check GitHub access, curl, tar and sha256sum.".into()
    }
}

fn parse(bytes: &[u8]) -> Result<Vec<(String, String)>, String> {
    const START: &[u8] = b"\0cellix-sessions-v1\0";
    if bytes.len() > folders::LIMIT {
        return Err("Workspace list too large.".into());
    }
    let start = bytes
        .windows(START.len())
        .position(|v| v == START)
        .ok_or(INVALID)?
        + START.len();
    let json = &bytes[start..];
    let end = json.iter().position(|&b| b == b'\n').ok_or(INVALID)?;
    let rows: Vec<(String, String)> = serde_json::from_slice(&json[..end]).map_err(|_| INVALID)?;
    let mut paths = std::collections::HashSet::new();
    for (path, runtime) in &rows {
        if !path.starts_with('/')
            || path.len() > 16384
            || path.chars().any(char::is_control)
            || (path != "/" && path[1..].split('/').any(|p| matches!(p, "" | "." | "..")))
            || !paths.insert(path)
            || runtime.len() != 32
            || !runtime
                .bytes()
                .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
            || runtime.bytes().all(|c| c == b'0')
        {
            return Err(INVALID.into());
        }
    }
    Ok(rows)
}

use crate::{Context, Desktop, Library, Ui, machines::folder_name};
use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::Ordering, mpsc},
    thread,
};
type Listing = Result<Vec<(String, String)>, String>;
struct Request {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<Listing>,
}
impl Drop for Request {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
#[derive(Default)]
struct Report {
    request: Option<Request>,
    rows: Vec<(Bookmark, String)>,
    error: Option<String>,
}
#[derive(Default)]
pub(super) struct Catalog {
    #[cfg(test)]
    pub(super) offline: bool,
    reports: BTreeMap<(u8, String), Report>,
}
impl Catalog {
    pub(super) fn remove(&mut self, machine: &Bookmark) {
        self.reports.remove(&machine.machine_key());
    }
    pub(super) fn refresh(&mut self, machine: &Bookmark, ctx: &Context) {
        #[cfg(test)]
        if self.offline {
            return;
        }
        let report = self.reports.entry(machine.machine_key()).or_default();
        if report.request.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        report.request = Some(Request {
            rx,
            cancel: cancel.clone(),
        });
        report.error = None;
        let ctx = ctx.clone();
        let machine = machine.clone();
        thread::spawn(move || {
            let result = discover(&machine, &cancel);
            let _ = tx.send(result);
            ctx.request_repaint();
        });
    }

    pub(super) fn poll(&mut self, library: &Library, space: &str) {
        for machine in &library.machines {
            let b = machine.entry(space);
            let Some(report) = self.reports.get_mut(&b.machine_key()) else {
                continue;
            };
            let Some(request) = &report.request else {
                continue;
            };
            let result = match request.rx.try_recv() {
                Ok(result) => result,
                Err(mpsc::TryRecvError::Empty) => continue,
                Err(mpsc::TryRecvError::Disconnected) => Err(LOGIN.into()),
            };
            report.request = None;
            report.rows.clear();
            match result {
                Err(message) => report.error = Some(message),
                Ok(rows) => {
                    for (path, id) in rows {
                        let mut entry = b.clone();
                        entry.directory = path;
                        entry.name = folder_name(&entry);
                        report.rows.push((entry, id));
                    }
                }
            }
        }
    }

    pub(super) fn identity(&self, b: &Bookmark) -> Option<&str> {
        self.reports
            .get(&b.machine_key())?
            .rows
            .iter()
            .find(|(row, _)| row.same_target(b))
            .map(|(_, id)| id.as_str())
    }

    pub(super) fn status(&mut self, ui: &mut Ui, machine: &Bookmark) -> bool {
        let Some(report) = self.reports.get(&machine.machine_key()) else {
            return ui.button("Edit machine").clicked();
        };
        let (text, button) = if report.request.is_some() {
            (
                "Checking Cellix and looking for running workspaces…".into(),
                None,
            )
        } else if let Some(message) = &report.error {
            (message.clone(), Some("Retry"))
        } else {
            let count = report.rows.len();
            let noun = if count == 1 {
                "workspace"
            } else {
                "workspaces"
            };
            (
                format!(
                    "Cellix {}  ·  {count} running {noun}",
                    env!("CARGO_PKG_VERSION")
                ),
                Some("Refresh"),
            )
        };
        ui.add_space(10.);
        let (retry, edit) = egui::Frame::NONE
            .inner_margin(10)
            .corner_radius(8)
            .fill(ui.visuals().window_fill())
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().interact_size.y = 30.;
                ui.horizontal_wrapped(|ui| {
                    if button.is_none() {
                        ui.spinner();
                    }
                    ui.label(text);
                    ui.spacing_mut().item_spacing.x = 8.;
                    (
                        button.is_some_and(|label| ui.button(label).clicked()),
                        ui.button("Edit machine").clicked(),
                    )
                })
                .inner
            })
            .inner;
        if retry {
            self.refresh(machine, ui.ctx());
        }
        edit
    }
}
impl Desktop {
    pub(super) fn running_entries(&self) -> Vec<Bookmark> {
        let mut entries = self.running.entries(&self.space, &self.library);
        for report in self.remote.reports.values() {
            entries.extend(report.rows.iter().map(|(entry, _)| entry.clone()));
        }
        entries
    }
}

#[cfg(feature = "visual")]
impl Catalog {
    pub(super) fn preview(&mut self, host: &Bookmark) {
        let mut b = host.clone();
        b.directory = "/home/dev/orchard".into();
        b.name = folder_name(&b);
        self.reports
            .entry(host.machine_key())
            .or_default()
            .rows
            .push((b, "a".repeat(32)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_verified_session_lists_can_be_resumed() {
        let id = "a".repeat(32);
        let frame = |path: &str, runtime: &str| {
            format!(
                "banner\0cellix-sessions-v1\0{}\n",
                serde_json::json!([[path, runtime]])
            )
        };
        let row = frame("/a b", &id);
        assert!(parse(row.trim_end().as_bytes()).is_err());
        assert!(parse(b"[]\n").is_err());
        assert!(parse(b"\0cellix-sessions-v1\0[]\n").unwrap().is_empty());
        for path in ["relative", "/tmp/../unsafe", "/bad\nname", "//ambiguous"] {
            assert!(parse(frame(path, &id).as_bytes()).is_err());
        }
        for runtime in ["short".into(), "0".repeat(32), "X".repeat(32)] {
            assert!(parse(frame("/work", &runtime).as_bytes()).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn connector_uses_matching_cli_and_preserves_literal_project_names() {
        let dir = tempfile::tempdir().unwrap();
        bootstrap::tests::executable(
            dir.path(),
            "connector",
            r#"
            [ "$#" = 1 ] || exit 91
            echo "Welcome"
            export PATH="${0%/*}:/usr/bin:/bin"
            exec sh -c "$1"
        "#,
        );
        bootstrap::tests::executable(
            dir.path(),
            "cellix",
            &format!(
                r#"
            case "$1" in
                --version) echo 'cellix {}' ;;
                --help) echo 'cellix --desktop-attach TOKEN'; echo 'cellix --desktop-sessions' ;;
                --desktop-sessions) [ "$#" = 1 ] || exit 91
                    echo '[["/home/Dev $(false)","1234567890abcdef1234567890abcdef"]]' ;;
                *) exit 92 ;;
            esac
        "#,
                env!("CARGO_PKG_VERSION")
            ),
        );
        let machine = Bookmark {
            host: dir.path().join("connector").display().to_string(),
            kind: Kind::RemoteCommand,
            ..Default::default()
        };
        assert_eq!(
            discover(&machine, &AtomicBool::new(false)).unwrap(),
            [(
                "/home/Dev $(false)".into(),
                "1234567890abcdef1234567890abcdef".into()
            )]
        );
        bootstrap::tests::executable(
            dir.path(),
            "connector",
            r#"
            echo "private diagnostic"
            printf '\033]777;cellix;1;integrity\033\\'
            exit 78
        "#,
        );
        let err = discover(&machine, &AtomicBool::new(false)).unwrap_err();
        assert!(err.contains("verification") && !err.contains("private"));
    }
}
