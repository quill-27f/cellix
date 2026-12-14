//! One noninteractive setup command, then a passive query for live brokers.
//! Run on the machine worker. Never interpret banners or errors as workspaces.
use crate::{Bookmark, Kind, bootstrap, folders};
use std::{io, sync::atomic::AtomicBool, time::Duration};

const LOGIN: &str = "Check your connection and sign-in, then retry machine setup.";
const INVALID: &str = "Cellix returned an invalid workspace list. Check the remote CLI version.";

#[derive(Debug, PartialEq)]
enum Discovery {
    Console,
    Workspaces(Found),
}

/// What a machine said: each running workspace's folder and broker identity,
/// its home folder, and each folder Desktop asked about with its links
/// resolved, all named as the CLI names a workspace's folder.
#[derive(Debug, Default, PartialEq)]
struct Found {
    rows: Vec<(String, String)>,
    home: Option<String>,
    folders: Vec<(String, String)>,
}

pub(super) enum Action {
    None,
    Edit,
    Home,
    Refresh,
}

fn discover(machine: &Bookmark, known: &[String], cancel: &AtomicBool) -> Listing {
    let cmd = folders::batch_command(machine, &bootstrap::sessions_command(known)).ok_or(LOGIN)?;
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

const START: &[u8] = b"\0cellix-sessions-v1\0";
const HOME: &[u8] = b"\0cellix-home-v1\0";
const FOLDER: &[u8] = b"\0cellix-folder-v1\0";

/// One NUL-ended field, as text without control characters.
fn field(bytes: &[u8]) -> Option<(String, &[u8])> {
    let end = bytes.iter().position(|&b| b == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    (!text.chars().any(char::is_control)).then(|| (text.to_owned(), &bytes[end + 1..]))
}

/// After the list's start, `sessions_command` names the machine's home and
/// each folder it was asked about, resolved as the CLI resolves a workspace's.
/// A folder that couldn't be resolved, or isn't absolute, says nothing.
fn frames(mut bytes: &[u8], found: &mut Found) -> Option<usize> {
    let whole = bytes.len();
    loop {
        if let Some(rest) = bytes.strip_prefix(HOME) {
            let (path, rest) = field(rest)?;
            found.home = path.starts_with('/').then_some(path);
            bytes = rest;
        } else if let Some(rest) = bytes.strip_prefix(FOLDER) {
            let (typed, rest) = field(rest)?;
            let (path, rest) = field(rest)?;
            if path.starts_with('/') {
                found.folders.push((typed, path));
            }
            bytes = rest;
        } else {
            return Some(whole - bytes.len());
        }
    }
}

fn parse(bytes: &[u8]) -> Result<Found, String> {
    if bytes.len() > folders::LIMIT {
        return Err("Workspace list too large.".into());
    }
    let start = bytes
        .windows(START.len())
        .position(|v| v == START)
        .ok_or(INVALID)?
        + START.len();
    let mut found = Found::default();
    let json = &bytes[start + frames(&bytes[start..], &mut found).ok_or(INVALID)?..];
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
    found.rows = rows;
    Ok(found)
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
    // The machine's home folder. Home becomes a workspace only when chosen,
    // so a Cellix running there is listed only through a workspace that
    // names it: never as a workspace of its own.
    home: Option<String>,
    // Each folder Desktop knows here, as typed or picked, to the folder the
    // CLI knows it by: through a link, or a home that is one, it's the same.
    folders: std::collections::HashMap<String, String>,
    error: Option<String>,
}

impl Report {
    /// The folder a workspace names, as the machine names it.
    fn resolve(&self, directory: &str) -> Option<String> {
        if let Some(path) = self.folders.get(directory) {
            return Some(path.clone());
        }
        match (directory, self.home.as_deref()) {
            ("~" | "~/", Some(home)) => Some(home.to_owned()),
            (path, Some(home)) if path.starts_with("~/") => {
                Some(format!("{}/{}", home.trim_end_matches('/'), &path[2..]))
            }
            (path, _) if path.starts_with('/') => Some(path.to_owned()),
            _ => None,
        }
    }
}

/// Where a machine's connection stands, for the rows of its workspaces.
pub(super) enum Reach<'a> {
    Checking,
    Failed(&'a str),
    Settled,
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
    pub(super) fn refresh(&mut self, machine: &Bookmark, known: Vec<String>, ctx: &Context) {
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
            let result = discover(&machine, &known, &cancel);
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
                Ok(Discovery::Workspaces(found)) => {
                    report.home = found.home;
                    report.folders = found.folders.into_iter().collect();
                    for (path, id) in found.rows {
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
        let report = self.reports.get(&b.machine_key())?;
        let folder = report.resolve(&b.directory);
        report
            .rows
            .iter()
            .find(|(row, _)| {
                row.same_target(b)
                    || (row.kind == b.kind && Some(&row.directory) == folder.as_ref())
            })
            .map(|(_, id)| id.as_str())
    }

    /// A workspace closed with Stop ended its session: whatever listed it
    /// as running is out of date, and attaching to it would find it gone.
    pub(super) fn forget_runtime(&mut self, id: Option<&str>) {
        if let Some(id) = id {
            for report in self.reports.values_mut() {
                report.rows.retain(|(_, row)| row != id);
            }
        }
    }

    pub(super) fn reach(&self, machine: &Bookmark) -> Reach<'_> {
        match self.reports.get(&machine.machine_key()) {
            Some(Report {
                request: Some(_), ..
            }) => Reach::Checking,
            Some(Report {
                error: Some(message),
                ..
            }) => Reach::Failed(message),
            _ => Reach::Settled,
        }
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
                        let home = report.home.as_ref();
                        let count = report
                            .rows
                            .iter()
                            .filter(|(row, _)| Some(&row.directory) != home)
                            .count();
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
                                action = Action::Refresh;
                            }
                        }
                        if ui.button("Edit machine").clicked() {
                            action = Action::Edit;
                        }
                    });
                });
            });
        action
    }
}
impl Desktop {
    pub(super) fn running_entries(&self) -> Vec<Bookmark> {
        let mut entries = self.running.entries(&self.space, &self.library);
        for (key, report) in &self.remote.reports {
            // A workspace open or saved here is listed once, by the name it
            // was given, however the machine names its folder.
            let named = |path: &str, id: &str| {
                self.tabs.iter().any(|t| t.client.identity() == Some(id))
                    || self
                        .tabs
                        .iter()
                        .map(|t| &t.entry)
                        .chain(&self.library.bookmarks)
                        .any(|b| {
                            b.machine_key() == *key
                                && report.resolve(&b.directory).as_deref() == Some(path)
                        })
            };
            entries.extend(
                report
                    .rows
                    .iter()
                    .filter(|(entry, id)| {
                        Some(&entry.directory) != report.home.as_ref()
                            && !named(&entry.directory, id)
                    })
                    .map(|(entry, _)| entry.clone()),
            );
        }
        entries
    }

    /// Ask a machine what's running, with the folders known here on it.
    pub(super) fn refresh_machine(&mut self, machine: &Bookmark, ctx: &Context) {
        let mut known: Vec<String> = Vec::new();
        for b in self
            .tabs
            .iter()
            .map(|t| &t.entry)
            .chain(&self.library.bookmarks)
            .filter(|b| b.machine_key() == machine.machine_key())
        {
            if !known.contains(&b.directory) {
                known.push(b.directory.clone());
            }
        }
        self.remote.refresh(machine, known, ctx);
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
        assert!(
            parse(b"\0cellix-sessions-v1\0[]\n")
                .unwrap()
                .rows
                .is_empty()
        );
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
            export PATH="${0%/*}:/usr/bin:/bin" HOME="${0%/*}"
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
        let home = dir.path().canonicalize().unwrap().display().to_string();
        let known = ["~".to_owned(), "~/missing".to_owned(), "/".to_owned()];
        assert_eq!(
            discover(&machine, &known, &AtomicBool::new(false)).unwrap(),
            Discovery::Workspaces(Found {
                rows: vec![(
                    "/home/Dev $(false)".into(),
                    "1234567890abcdef1234567890abcdef".into()
                )],
                home: Some(home.clone()),
                folders: vec![("~".into(), home), ("/".into(), "/".into())],
            })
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
        let err = discover(&machine, &[], &AtomicBool::new(false)).unwrap_err();
        assert!(err.contains("verification") && !err.contains("private"));
    }
}
