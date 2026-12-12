//! Folder-only workspace chooser. Browsing never sends text to a workspace PTY.
//! A remote listing runs as a separate noninteractive command on the selected host.
use crate::{Bookmark, Kind, bootstrap};
use egui::{Button, Context, Frame, Key, RichText, ScrollArea, vec2};
use std::{
    io::{self, Read},
    path::Path,
    process::{Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

pub(super) const LIMIT: usize = 2 * 1024 * 1024;
const MAX_ENTRIES: usize = 20_000;
const LOGIN: &str = "Can’t browse this machine. Check your connection or enter a folder and open it through the normal login.";
const INVALID: &str = "Enter a folder path without control characters.";

struct Listing {
    directory: String,
    names: Vec<String>,
}
type ResultList = Result<Listing, String>;

fn valid(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control)
}
fn local_listing(path: &str) -> ResultList {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(path)
        .map_err(|e| e.to_string())?
        .flatten()
    {
        if entry.path().is_dir()
            && let Ok(name) = entry.file_name().into_string()
            && valid(&name)
        {
            names.push(name);
            if names.len() > MAX_ENTRIES {
                return Err("Too many folders. Enter a more specific path.".into());
            }
        }
    }
    Ok(Listing {
        directory: path.into(),
        names,
    })
}

// A shell positional parameter carries the path. Only the script is shell code.
// Frame the listing so startup banners cannot become selectable entries. Empty
// names end the list; NUL cannot occur in a POSIX pathname.
fn remote_command(machine: &Bookmark) -> Result<Command, String> {
    const SCRIPT: &str = r#"CDPATH=
case "$1" in /*) dir=$1 ;; *) dir=./$1 ;; esac
cd "$dir" || exit 44
[ -r . ] && [ -x . ] || exit 44
printf "\000cellix-folders-v1\000%s\000" "$PWD"
for entry in ./* ./.[!.]* ./..?*; do
    [ -d "$entry" ] && printf "%s\000" "${entry#./}"
done
printf "\000""#;
    let script = format!(
        "exec sh -c '{SCRIPT}' cellix-folders {}",
        bootstrap::remote_path(&machine.directory)
    );
    batch_command(machine, &script).ok_or_else(|| LOGIN.into())
}

// Folder browsing and machine setup use a separate, noninteractive command.
// Neither operation can fall back to writing into a console.
pub(super) fn batch_command(machine: &Bookmark, script: &str) -> Option<Command> {
    let mut cmd = match machine.kind {
        Kind::Ssh | Kind::Vitrine => bootstrap::transport(
            &machine.host,
            machine.kind == Kind::Vitrine,
            bootstrap::Purpose::Folders,
            script,
        )?,
        Kind::RemoteCommand if Path::new(&machine.host).is_absolute() => {
            let mut command = Command::new(&machine.host);
            command.arg(script);
            command
        }
        _ => return None,
    };
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    Some(cmd)
}

fn parse_listing(bytes: &[u8]) -> ResultList {
    const START: &[u8] = b"\0cellix-folders-v1\0";
    if bytes.len() > LIMIT {
        return Err("Too many folders. Enter a more specific path.".into());
    }
    let start = bytes
        .windows(START.len())
        .position(|v| v == START)
        .ok_or(LOGIN)?
        + START.len();
    let mut records = bytes[start..].split(|b| *b == 0);
    let directory = std::str::from_utf8(records.next().ok_or(LOGIN)?).map_err(|_| LOGIN)?;
    if !directory.starts_with('/') || !valid(directory) {
        return Err(LOGIN.into());
    }
    let mut names = Vec::new();
    for item in records {
        if item.is_empty() {
            if !bytes[start..].windows(2).any(|s| s == b"\0\0") {
                break;
            }
            return Ok(Listing {
                directory: directory.into(),
                names,
            });
        }
        if let Ok(name) = std::str::from_utf8(item)
            && valid(name)
            && !name.contains('/')
            && !matches!(name, "." | "..")
        {
            names.push(name.into());
            if names.len() > MAX_ENTRIES {
                return Err("Too many folders. Enter a more specific path.".into());
            }
        }
    }
    Err(LOGIN.into())
}

fn remote_listing(machine: &Bookmark, cancel: &AtomicBool) -> ResultList {
    let (status, bytes) = batch_output(remote_command(machine)?, cancel, Duration::from_secs(12))
        .map_err(|err| match err.kind() {
        io::ErrorKind::TimedOut => {
            "Folder request timed out. Try again or enter the path directly.".into()
        }
        _ => err.to_string(),
    })?;
    match status.code() {
        Some(69) if machine.kind == Kind::Vitrine => Err(
            "Enable SSH in this guest to browse folders. Open the machine for interactive sign-in."
                .into(),
        ),
        Some(44) => Err("Folder not found or permission denied.".into()),
        Some(0) => parse_listing(&bytes),
        _ => Err(LOGIN.into()),
    }
}

pub(super) fn batch_output(
    mut command: Command,
    cancel: &AtomicBool,
    timeout: Duration,
) -> io::Result<(ExitStatus, Vec<u8>)> {
    let mut child = command.spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let read = stdout.take((LIMIT + 1) as u64).read_to_end(&mut bytes);
        let _ = tx.send(read.map(|_| bytes));
    });
    let deadline = Instant::now() + timeout;
    let mut result = None;
    loop {
        if cancel.load(Ordering::Relaxed) || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(io::ErrorKind::TimedOut.into());
        }
        if result.is_none() {
            result = rx.try_recv().ok();
        }
        match child.try_wait() {
            Ok(Some(status)) if result.is_some() => return Ok((status, result.unwrap()?)),
            Err(err) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err);
            }
            _ => thread::sleep(Duration::from_millis(25)),
        }
    }
}

struct Pending {
    cancel: Arc<AtomicBool>,
    rx: mpsc::Receiver<ResultList>,
}
impl Drop for Pending {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

pub struct FolderPicker {
    machine: Bookmark,
    path: String,
    listing: Option<Listing>,
    pending: Option<Pending>,
    error: Option<String>,
    hidden: bool,
    closed: bool,
}

impl FolderPicker {
    pub fn new(mut machine: Bookmark) -> Self {
        if machine.kind == Kind::Shell {
            machine.kind = Kind::Local;
        }
        let mut this = Self {
            path: machine.directory.clone(),
            machine,
            listing: None,
            pending: None,
            error: None,
            hidden: false,
            closed: false,
        };
        if this.path.is_empty() {
            this.path = this.home();
        }
        this.browse(this.path.clone());
        this
    }

    pub fn closed(&self) -> bool {
        self.closed
    }
    fn local(&self) -> bool {
        self.machine.kind == Kind::Local
    }
    fn home(&self) -> String {
        if self.local() {
            directories::BaseDirs::new()
                .map(|d| d.home_dir().display().to_string())
                .unwrap_or_default()
        } else {
            "~".into()
        }
    }

    fn bookmark(&self) -> Result<Bookmark, String> {
        let mut b = self.machine.clone();
        if b.kind == Kind::Custom {
            return Err("Choose a workspace connection to browse folders.".into());
        }
        if self.path.trim().is_empty() || !valid(&self.path) {
            return Err(INVALID.into());
        }
        b.directory = self.path.clone();
        b.name = crate::machines::folder_name(&b);
        b.validate()?;
        Ok(b)
    }
    fn browse(&mut self, path: String) {
        self.pending = None;
        self.listing = None;
        self.error = None;
        self.path = path;
        let mut machine = self.machine.clone();
        machine.directory = self.path.clone();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(Pending { cancel, rx });
        thread::spawn(move || {
            let result = (|| {
                if machine.name.trim().is_empty() {
                    machine.name = "Workspace".into();
                }
                machine.validate()?;
                let mut list = if machine.kind == Kind::Local {
                    local_listing(&machine.directory)?
                } else {
                    remote_listing(&machine, &stop)?
                };
                list.names.sort_by_cached_key(|s| s.to_lowercase());
                Ok(list)
            })();
            let _ = tx.send(result);
        });
    }
    fn poll(&mut self) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let result = match pending.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err("Folder request interrupted.".into()),
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Ok(list) => {
                self.path = list.directory.clone();
                self.listing = Some(list);
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn parent(&self) -> Option<String> {
        if self.local() {
            Path::new(&self.path).parent()?.to_str().map(String::from)
        } else {
            let (parent, _) = self.path.trim_end_matches('/').rsplit_once('/')?;
            Some(if parent.is_empty() {
                "/".into()
            } else {
                parent.into()
            })
        }
    }

    pub fn show(&mut self, ctx: &Context) -> Option<Bookmark> {
        if self.closed {
            return None;
        }
        self.poll();
        let mut open = None;
        let mut browse = None;
        let frame = Frame::window(&ctx.global_style())
            .inner_margin(18)
            .corner_radius(12);
        let response = egui::Modal::new(egui::Id::unique("workspace-folder"))
            .frame(frame)
            .show(ctx, |ui| {
                let size = ctx.content_rect().size();
                ui.set_width((size.x - 72.).clamp(240., 530.));
                ui.label(RichText::new("Open folder").size(19.).strong());
                ui.add(
                    egui::Label::new(RichText::new(self.machine.destination()).weak()).truncate(),
                );
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        crate::style::single_line(&mut self.path)
                            .desired_width((ui.available_width() - 66.).max(60.))
                            .margin(egui::Margin::symmetric(8, 7))
                            .hint_text("Folder path"),
                    );
                    if edit.changed() {
                        self.pending = None;
                        self.listing = None;
                        self.error = None;
                    }
                    if ui.button("Go").clicked()
                        || edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                    {
                        browse = Some(self.path.clone());
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Home").clicked() {
                        browse = Some(self.home());
                    }
                    let parent = self.parent();
                    if ui
                        .add_enabled(parent.is_some(), Button::new("Up"))
                        .clicked()
                    {
                        browse = parent;
                    }
                    ui.checkbox(&mut self.hidden, "Show hidden folders");
                });
                let height = (size.y - 280.).clamp(70., 305.);
                Frame::new()
                    .fill(ui.visuals().panel_fill)
                    .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
                    .corner_radius(8)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_min_size(vec2(ui.available_width(), height));
                        if self.pending.is_some() {
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.weak("Loading folders…");
                            });
                            ctx.request_repaint_after(Duration::from_millis(40));
                        } else if let Some(error) = &self.error {
                            ui.label(RichText::new(error).color(ui.visuals().warn_fg_color));
                        } else if let Some(list) = &self.listing {
                            let entries: Vec<_> = list
                                .names
                                .iter()
                                .filter(|s| self.hidden || !s.starts_with('.'))
                                .collect();
                            if entries.is_empty() {
                                ui.weak("No visible subfolders");
                            }
                            ScrollArea::vertical()
                                .id_salt(&list.directory)
                                .max_height(height)
                                .show_rows(ui, 27., entries.len(), |ui, range| {
                                    for index in range {
                                        let name = entries[index];
                                        ui.horizontal(|ui| {
                                            let (r, _) = ui.allocate_exact_size(
                                                vec2(18., 18.),
                                                egui::Sense::hover(),
                                            );
                                            let accent = ui.visuals().hyperlink_color;
                                            ui.painter().rect_filled(
                                                egui::Rect::from_min_size(
                                                    r.min + vec2(1., 3.),
                                                    vec2(8., 6.),
                                                ),
                                                2,
                                                accent,
                                            );
                                            ui.painter().rect_filled(
                                                egui::Rect::from_min_size(
                                                    r.min + vec2(1., 6.),
                                                    vec2(16., 10.),
                                                ),
                                                2,
                                                accent,
                                            );
                                            if ui
                                                .add(
                                                    Button::new(name.as_str())
                                                        .frame(false)
                                                        .truncate()
                                                        .min_size(vec2(ui.available_width(), 27.)),
                                                )
                                                .clicked()
                                            {
                                                browse = Some(if self.local() {
                                                    Path::new(&list.directory)
                                                        .join(name)
                                                        .display()
                                                        .to_string()
                                                } else {
                                                    format!(
                                                        "{}/{}",
                                                        list.directory.trim_end_matches('/'),
                                                        name
                                                    )
                                                });
                                            }
                                        });
                                    }
                                });
                        } else {
                            ui.weak("Press Enter to browse this folder.");
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    if ui.button("Cancel").clicked() {
                        self.closed = true;
                    }
                    let manual = !self.local() && self.listing.is_none();
                    let title = if manual {
                        "Open through login"
                    } else {
                        "Open folder"
                    };
                    let button = Button::new(RichText::new(title).color(ui.visuals().panel_fill))
                        .fill(ui.visuals().hyperlink_color);
                    if ui
                        .add_enabled(
                            !self.path.trim().is_empty() && self.pending.is_none(),
                            button,
                        )
                        .clicked()
                    {
                        match self.bookmark() {
                            Ok(b) => {
                                open = Some(b);
                                self.closed = true;
                            }
                            Err(error) => self.error = Some(error),
                        }
                    }
                });
            });
        if response.should_close() {
            self.closed = true;
        }
        if self.closed {
            self.pending = None;
        } else if let Some(path) = browse {
            self.browse(path);
        }
        open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, RawInput, Rect, Shape};
    use std::fs;

    fn wait(picker: &mut FolderPicker) {
        let start = Instant::now();
        while picker.pending.is_some() {
            picker.poll();
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(picker.error.is_none(), "{:?}", picker.error);
    }

    #[test]
    fn only_directories_are_shown_and_clicking_opens_the_selected_folder() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("Sample project");
        fs::create_dir(&child).unwrap();
        fs::create_dir(dir.path().join(".hidden")).unwrap();
        fs::write(dir.path().join("ignore.txt"), "text").unwrap();
        let mut picker = FolderPicker::new(Bookmark {
            space: "Research".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        });
        wait(&mut picker);
        assert_eq!(
            picker.listing.as_ref().unwrap().names,
            [".hidden", "Sample project"]
        );
        let ctx = Context::default();
        let frame = |picker: &mut FolderPicker, events| {
            let mut selected = None;
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(680., 440.))),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |_| {
                if let Some(b) = picker.show(&ctx) {
                    selected = Some(b);
                }
            });
            out.textures_delta.clear();
            let labels = out
                .shapes
                .into_iter()
                .filter_map(|s| match s.shape {
                    Shape::Text(t) => Some((
                        t.galley.text().to_owned(),
                        t.pos + t.galley.rect.center().to_vec2(),
                    )),
                    _ => None,
                })
                .collect::<std::collections::HashMap<_, _>>();
            (labels, selected)
        };
        let click = |picker: &mut FolderPicker, text: &str| {
            frame(picker, vec![]);
            let (labels, _) = frame(picker, vec![]);
            assert!(!labels.contains_key("ignore.txt") && !labels.contains_key(".hidden"));
            let pos = labels[text];
            let mut selected = None;
            for pressed in [true, false] {
                selected = frame(
                    picker,
                    vec![
                        Event::PointerMoved(pos),
                        Event::PointerButton {
                            pos,
                            button: PointerButton::Primary,
                            pressed,
                            modifiers: Modifiers::NONE,
                        },
                    ],
                )
                .1;
            }
            selected
        };
        assert!(click(&mut picker, "Sample project").is_none());
        wait(&mut picker);
        let b = click(&mut picker, "Open folder").unwrap();
        assert_eq!(b.name, "Sample project");
        assert_eq!(b.space, "Research");
        assert_eq!(Path::new(&b.directory), child.canonicalize().unwrap());
        assert!(picker.closed());
    }

    #[cfg(unix)]
    #[test]
    fn connector_lists_literal_directory_without_opening_a_terminal() {
        let dir = tempfile::tempdir().unwrap();
        let child = dir.path().join("O'Neil $(false) $HOME");
        fs::create_dir(&child).unwrap();
        fs::create_dir(child.join("Source code")).unwrap();
        fs::write(child.join("README.md"), "ignored").unwrap();
        bootstrap::tests::executable(
            dir.path(),
            "connector",
            r#"test "$#" = 1 || exit 2
echo 'Login banner'
exec sh -c "$1""#,
        );
        let machine = Bookmark {
            name: "Server".into(),
            kind: Kind::RemoteCommand,
            space: "Work".into(),
            directory: child.display().to_string(),
            host: dir.path().join("connector").display().to_string(),
            keepalive: Some(35),
        };
        let mut picker = FolderPicker::new(machine.clone());
        wait(&mut picker);
        assert_eq!(picker.listing.as_ref().unwrap().names, ["Source code"]);
        let b = picker.bookmark().unwrap();
        assert_eq!(b.name, "O'Neil $(false) $HOME");
        assert_eq!(b.host, machine.host);
        assert_eq!(b.kind, machine.kind);
        assert_eq!(b.keepalive, Some(35));
        assert_eq!(b.space, "Work");
    }

    #[test]
    fn ssh_browsing_is_noninteractive_and_rejects_truncated_or_unsafe_names() {
        let b = Bookmark {
            kind: Kind::Ssh,
            host: "work".into(),
            directory: "~/Project files".into(),
            ..Default::default()
        };
        let command = remote_command(&b).unwrap();
        let args: Vec<_> = command.get_args().collect();
        assert!(args.contains(&std::ffi::OsStr::new("BatchMode=yes")));
        assert!(args.contains(&std::ffi::OsStr::new("StrictHostKeyChecking=yes")));
        assert_eq!(args[args.len() - 2], "work");
        assert!(
            args.last()
                .unwrap()
                .to_string_lossy()
                .ends_with(r#""$HOME"/'Project files'"#)
        );
        assert!(parse_listing(b"\0cellix-folders-v1\0/work\0partial\0").is_err());
        let listings =
            parse_listing(b"\0cellix-folders-v1\0/work\0..\0../other\0ctrl\n\0good\0\0").unwrap();
        assert_eq!(listings.names, ["good"]);
    }
}
