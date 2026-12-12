//! One noninteractive setup command, then a passive query for live brokers.
//! Run on the machine worker. Never interpret banners or errors as workspaces.
use crate::{Bookmark, Kind, bootstrap, folders};
use std::{io, sync::atomic::AtomicBool, time::Duration};

const LOGIN: &str = "Check your connection and sign-in, then retry machine setup.";
const INVALID: &str = "Cellix returned an invalid workspace list. Check the remote CLI version.";

#[derive(Debug, PartialEq)]
enum Discovery {
    Console,
    Workspaces(Vec<(String, String)>),
}

pub(super) enum Action {
    None,
    Edit,
    Home,
}

fn discover(machine: &Bookmark, cancel: &AtomicBool) -> Listing {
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
    classify(machine.kind, status.code(), &bytes)
}

fn classify(kind: Kind, code: Option<i32>, bytes: &[u8]) -> Listing {
    match code {
        Some(0) => parse(bytes).map(Discovery::Workspaces),
        Some(69) if kind == Kind::Vitrine => Ok(Discovery::Console),
        Some(78) => Err(install_error(bytes)),
        _ => Err(LOGIN.into()),
    }
}

fn install_error(bytes: &[u8]) -> String {
    if bytes.ends_with(b"\x1b]777;cellix;1;unpublished\x1b\\") {
        format!(
            "Cellix {} isn’t available to download yet. Retry after publication.",
            env!("CARGO_PKG_VERSION")
        )
    } else if bytes.ends_with(b"\x1b]777;cellix;1;unsupported\x1b\\") {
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
type Listing = Result<Discovery, String>;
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
    console: bool,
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
            report.console = false;
            match result {
                Err(message) => report.error = Some(message),
                Ok(Discovery::Console) => report.console = true,
                Ok(Discovery::Workspaces(rows)) => {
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

    pub(super) fn status(&mut self, ui: &mut Ui, machine: &Bookmark) -> Action {
        let Some(report) = self.reports.get(&machine.machine_key()) else {
            return if ui.button("Edit machine").clicked() {
                Action::Edit
            } else {
                Action::None
            };
        };
        let mut action = Action::None;
        let mut refresh = false;
        ui.add_space(10.);
        egui::Frame::NONE
            .inner_margin(14)
            .corner_radius(10)
            .fill(ui.visuals().window_fill())
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().interact_size.y = 30.;
                    ui.spacing_mut().item_spacing = egui::vec2(8., 8.);
                    if report.request.is_some() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label("Checking Cellix and looking for running workspaces…");
                        });
                        return;
                    }
                    let button = if let Some(message) = &report.error {
                        ui.label(message);
                        "Retry"
                    } else if report.console {
                        ui.strong("Vitrine console");
                        ui.weak("Use Add workspace to browse or create folders after signing in.");
                        "Open Cellix in Home"
                    } else {
                        let count = report.rows.len();
                        let noun = if count == 1 {
                            "workspace"
                        } else {
                            "workspaces"
                        };
                        ui.label(format!(
                            "Cellix {}  ·  {count} running {noun}",
                            env!("CARGO_PKG_VERSION")
                        ));
                        "Refresh"
                    };
                    ui.add_space(2.);
                    ui.horizontal_wrapped(|ui| {
                        let mut primary = egui::Button::new(button);
                        if report.console {
                            primary = primary.fill(ui.visuals().selection.bg_fill);
                        }
                        if ui.add(primary).clicked() {
                            if report.console {
                                action = Action::Home;
                            } else {
                                refresh = true;
                            }
                        }
                        if ui.button("Edit machine").clicked() {
                            action = Action::Edit;
                        }
                    });
                });
            });
        if refresh {
            self.refresh(machine, ui.ctx());
        }
        action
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
    pub(super) fn preview(&mut self, host: &Bookmark, console: bool) {
        if console {
            self.reports.entry(host.machine_key()).or_default().console = true;
            return;
        }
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
    fn console_is_a_connection_mode_and_actions_sit_below_the_message() {
        use egui::{Pos2, RawInput, Rect, Shape, vec2};
        assert_eq!(
            classify(Kind::Vitrine, Some(69), b""),
            Ok(Discovery::Console)
        );
        assert!(classify(Kind::Ssh, Some(69), b"").is_err());
        let machine = Bookmark {
            kind: Kind::Vitrine,
            host: "Linux".into(),
            ..Default::default()
        };
        for console in [true, false] {
            let mut catalog = Catalog::default();
            let report = catalog.reports.entry(machine.machine_key()).or_default();
            report.console = console;
            if !console {
                report.error = Some("Connection interrupted. Check your connection and sign-in, then retry machine setup.".into());
            }
            let ctx = Context::default();
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(365., 350.))),
                    ..Default::default()
                },
                |ui| {
                    catalog.status(ui, &machine);
                },
            );
            frame.textures_delta.clear();
            let labels: BTreeMap<_, _> = frame
                .shapes
                .iter()
                .filter_map(|s| match &s.shape {
                    Shape::Text(t) => {
                        Some((t.galley.text(), t.galley.rect.translate(t.pos.to_vec2())))
                    }
                    _ => None,
                })
                .collect();
            let primary = labels[if console {
                "Open Cellix in Home"
            } else {
                "Retry"
            }];
            let edit = labels["Edit machine"];
            let body = labels.iter().find(|(t, _)| t.len() > 40).unwrap().1;
            assert!(primary.top() > body.bottom() && primary.right() < edit.left());
            assert!((primary.center().y - edit.center().y).abs() <= 1.);
            assert_eq!(labels.contains_key("Retry"), !console);
            assert!(!labels.keys().any(|t| t.contains("SSH")));
        }
    }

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
            Discovery::Workspaces(vec![(
                "/home/Dev $(false)".into(),
                "1234567890abcdef1234567890abcdef".into()
            )])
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
