//! Folder-only workspace chooser. Browsing never sends text to a workspace PTY.
//! A remote listing runs as a separate noninteractive command on the selected host.
use crate::{Bookmark, Kind, bootstrap};
use egui::{Button, Context, Frame, Key, Modifiers, RichText, ScrollArea, vec2};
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

const GIT_FAILED: &str =
    "Created the folder, but Git could not initialize it. You can still open the folder.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    List,
    Create,
    CreateGit,
}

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

fn local_request(mut machine: Bookmark, action: Action) -> ResultList {
    if action != Action::List {
        // Validate the existing parent first. Never run git in a folder that
        // appeared after the user saw the offer to create it.
        let path = Path::new(&machine.directory);
        let parent = path.parent().ok_or(INVALID)?;
        let name = path.file_name().ok_or(INVALID)?.to_owned();
        machine.directory = parent.display().to_string();
        machine.validate()?;
        let path = Path::new(&machine.directory).join(name);
        std::fs::create_dir(&path).map_err(|e| format!("Couldn’t create folder. {e}"))?;
        if action == Action::CreateGit
            && !Command::new("git")
                .args(["init", "--quiet"])
                .current_dir(&path)
                .output()
                .is_ok_and(|out| out.status.success())
        {
            return Err(GIT_FAILED.into());
        }
        machine.directory = path.display().to_string();
    } else {
        machine.validate()?;
    }
    local_listing(&machine.directory)
}

// A shell positional parameter carries the path. Only the script is shell code.
// Frame the listing so startup banners cannot become selectable entries. Empty
// names end the list; NUL cannot occur in a POSIX pathname. The folder is
// named with its links resolved, as the CLI names a running workspace's, so
// one opened from here is the same workspace its machine lists as running.
fn remote_command(machine: &Bookmark, action: Action) -> Result<Command, String> {
    let create = match action {
        Action::List => "",
        Action::Create => r#"mkdir "$dir" || exit 45"#,
        Action::CreateGit => {
            r#"mkdir "$dir" || exit 45
(cd "$dir" && git init --quiet) || exit 46"#
        }
    };
    const SCRIPT: &str = r#"CDPATH=
case "$1" in /*) dir=$1 ;; *) dir=./$1 ;; esac"#;
    const LIST: &str = r#"cd "$dir" || exit 44
[ -r . ] && [ -x . ] || exit 44
printf "\000cellix-folders-v1\000%s\000" "$(pwd -P)"
for entry in ./* ./.[!.]* ./..?*; do
    [ -d "$entry" ] && printf "%s\000" "${entry#./}"
done
printf "\000""#;
    let script = format!(
        "exec sh -c '{SCRIPT}\n{create}\n{LIST}' cellix-folders {}",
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

fn remote_listing(machine: &Bookmark, action: Action, cancel: &AtomicBool) -> ResultList {
    let (status, bytes) = batch_output(
        remote_command(machine, action)?,
        cancel,
        Duration::from_secs(12),
    )
    .map_err(|err| match err.kind() {
        io::ErrorKind::TimedOut => {
            "Folder request timed out. Try again or enter the path directly.".into()
        }
        _ => err.to_string(),
    })?;
    match status.code() {
        Some(45) => Err("Couldn’t create folder. Check the name and parent permissions.".into()),
        Some(46) => Err(GIT_FAILED.into()),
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
    action: Action,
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
    directory: String,
    selection: Option<usize>,
    focus: bool,
    git: bool,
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
            directory: String::new(),
            selection: None,
            focus: true,
            git: false,
            machine,
            listing: None,
            pending: None,
            error: None,
            hidden: false,
            closed: false,
        };
        if this.path.is_empty() {
            this.path = this.home();
            this.machine.directory = this.path.clone();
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

    fn separator(&self, c: char) -> bool {
        c == '/' || (self.local() && std::path::is_separator(c))
    }

    fn parts(&self) -> (&str, &str) {
        if self.path == "~" {
            return ("~/", "");
        }
        let end = self.path.rfind(|c| self.separator(c)).map_or(0, |i| i + 1);
        self.path.split_at(end)
    }

    fn join(&self, dir: &str, name: &str) -> String {
        if name.is_empty() {
            dir.into()
        } else if self.local() {
            Path::new(dir).join(name).display().to_string()
        } else {
            format!("{}/{}", dir.trim_end_matches('/'), name)
        }
    }

    // Relative searches start at the machine’s original folder. Keep the text
    // as typed, even when a remote listing resolves "~" to an absolute path.
    fn base(&self, typed: &str) -> String {
        if typed == "~" {
            self.home()
        } else if let Some(rest) = typed
            .strip_prefix('~')
            .and_then(|s| s.strip_prefix(|c| self.separator(c)))
        {
            self.join(&self.home(), rest)
        } else if typed.starts_with('/') || self.local() && Path::new(typed).is_absolute() {
            typed.into()
        } else {
            self.join(&self.machine.directory, typed)
        }
    }

    fn target(&self) -> String {
        let dir = self
            .listing
            .as_ref()
            .map_or(&self.directory, |l| &l.directory);
        self.join(dir, self.parts().1)
    }

    fn bookmark(&self) -> Result<Bookmark, String> {
        self.bookmark_for(self.target())
    }

    fn bookmark_for(&self, directory: String) -> Result<Bookmark, String> {
        let mut b = self.machine.clone();
        if b.kind == Kind::Custom {
            return Err("Choose a workspace connection to browse folders.".into());
        }
        if self.path.trim().is_empty() || !valid(&self.path) {
            return Err(INVALID.into());
        }
        b.directory = directory;
        b.name = crate::machines::folder_name(&b);
        b.validate()?;
        Ok(b)
    }

    fn browse(&mut self, mut path: String) {
        if !path.ends_with(|c| self.separator(c)) {
            path.push(if self.local() {
                std::path::MAIN_SEPARATOR
            } else {
                '/'
            });
        }
        self.path = path;
        self.focus = true;
        self.refresh();
    }

    fn refresh(&mut self) {
        self.selection = None;
        self.git = false;
        self.error = None;
        if self.path.chars().any(char::is_control) {
            self.pending = None;
            self.listing = None;
            self.error = Some(INVALID.into());
            return;
        }
        let directory = self.base(self.parts().0);
        // Typing the last component only filters the existing or in-flight
        // listing. Changing parents drops the old receiver and cancels its job.
        if self.directory == directory && (self.listing.is_some() || self.pending.is_some()) {
            return;
        }
        self.directory = directory;
        self.request(self.directory.clone(), Action::List);
    }

    fn request(&mut self, directory: String, action: Action) {
        self.listing = None;
        self.error = None;
        let mut machine = self.machine.clone();
        machine.directory = directory;
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, rx) = mpsc::channel();
        self.pending = Some(Pending { cancel, rx, action });
        thread::spawn(move || {
            let result = (|| {
                if machine.name.trim().is_empty() {
                    machine.name = "Workspace".into();
                }
                let mut list = if machine.kind == Kind::Local {
                    local_request(machine, action)?
                } else {
                    machine.validate()?;
                    remote_listing(&machine, action, &stop)?
                };
                list.names.sort_by_cached_key(|s| s.to_lowercase());
                Ok(list)
            })();
            let _ = tx.send(result);
        });
    }

    fn poll(&mut self) -> Option<Bookmark> {
        let pending = self.pending.as_ref()?;
        let result = match pending.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Err("Folder request interrupted.".into()),
            Ok(result) => result,
        };
        let created = pending.action != Action::List;
        self.pending = None;
        match result {
            Ok(list) if created => match self.bookmark_for(list.directory) {
                Ok(bookmark) => {
                    self.closed = true;
                    return Some(bookmark);
                }
                Err(error) => self.error = Some(error),
            },
            Ok(list) => self.listing = Some(list),
            Err(error) => self.error = Some(error),
        }
        None
    }

    fn parent(&self) -> Option<String> {
        let dir = self
            .listing
            .as_ref()
            .map_or(&self.directory, |l| &l.directory);
        if self.local() {
            Path::new(dir).parent()?.to_str().map(String::from)
        } else {
            let (parent, _) = dir.trim_end_matches('/').rsplit_once('/')?;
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
        if let Some(created) = self.poll() {
            return Some(created);
        }
        let creating = self
            .pending
            .as_ref()
            .is_some_and(|p| p.action != Action::List);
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
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Open workspace").size(19.).strong());
                    ui.add(
                        egui::Label::new(RichText::new(self.machine.destination()).weak())
                            .truncate(),
                    );
                });
                if creating {
                    ui.disable();
                }
                let id = ui.scope_id().with("folder-path");
                if !ui.is_sizing_pass() && std::mem::take(&mut self.focus) {
                    ui.memory_mut(|m| m.request_focus(id));
                    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
                    let end = egui::text::CCursor::new(self.path.chars().count());
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(ctx, id);
                }
                let key = |k| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, k));
                let focused = !creating && ui.memory(|m| m.has_focus(id));
                let tab = focused && key(Key::Tab);
                let up = focused && key(Key::ArrowUp);
                let down = focused && key(Key::ArrowDown);
                let enter = focused && key(Key::Enter);
                let field = crate::style::single_line(&mut self.path)
                    .id(id)
                    .lock_focus(true)
                    .desired_width(f32::INFINITY)
                    .margin(egui::Margin::symmetric(18, 7))
                    .hint_text("Type a path or folder name")
                    .show(ui);
                // Keep the actual path and cursor positions intact. Mark any
                // clipped end in the margin outside the editable text.
                let clip = field.text_clip_rect;
                let start = field.galley_pos.x;
                let end = start + field.galley.size().x;
                for (clipped, x) in [
                    (start < clip.left() - 1., clip.left() - 9.),
                    (end > clip.right() + 1., clip.right() + 9.),
                ] {
                    if clipped {
                        ui.painter().text(
                            egui::pos2(x, clip.center().y),
                            egui::Align2::CENTER_CENTER,
                            "…",
                            egui::FontId::proportional(12.),
                            ui.visuals().weak_text_color(),
                        );
                    }
                }
                let edit = field.response;
                if edit.changed() {
                    self.refresh();
                }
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
                    if ui.checkbox(&mut self.hidden, "Show hidden").changed() {
                        self.selection = None;
                    }
                    ui.weak("Tab to complete  ·  Enter to open");
                });

                let (prefix, name) = self.parts();
                let query = name.to_lowercase();
                let entries: Vec<_> = self
                    .listing
                    .iter()
                    .flat_map(|list| &list.names)
                    .filter(|s| self.hidden || name.starts_with('.') || !s.starts_with('.'))
                    .filter(|s| query.is_empty() || s.to_lowercase().starts_with(&query))
                    .collect();
                let new_folder = self.listing.is_some()
                    && !matches!(name, "" | "." | "..")
                    && !name.trim().is_empty()
                    && !name.ends_with(' ')
                    && !name.contains(['<', '>', ':', '"', '|', '?', '*', '\\'])
                    && name.len() <= 255
                    && !entries.iter().any(|entry| entry.as_str() == name);
                let last = entries.len().saturating_sub(1);
                let mut selection = self.selection.or_else(|| (!name.is_empty()).then_some(0));
                if down {
                    selection = Some(selection.map_or(0, |i| (i + 1).min(last)));
                } else if up {
                    selection = selection.and_then(|i| i.checked_sub(1));
                }
                if tab && let Some(entry) = entries.get(selection.unwrap_or(0)) {
                    browse = Some(format!("{prefix}{entry}"));
                }
                let height = (size.y - 235.).clamp(70., 305.);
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
                                ui.weak(if creating {
                                    "Creating folder…"
                                } else {
                                    "Loading folders…"
                                });
                            });
                            ctx.request_repaint_after(Duration::from_millis(40));
                        } else if let Some(error) = &self.error {
                            ui.label(RichText::new(error).color(ui.visuals().warn_fg_color));
                        } else if entries.is_empty() {
                            ui.weak(if new_folder {
                                "No matching folders. Create this folder to open it."
                            } else if name.is_empty() {
                                "No visible subfolders. Type a name to create one."
                            } else {
                                "No matching folders."
                            });
                        } else {
                            let mut scroll = ScrollArea::vertical()
                                .id_salt(&self.directory)
                                .max_height(height);
                            if edit.changed() || up || down {
                                let row = 28. + ui.spacing().item_spacing.y;
                                scroll = scroll.vertical_scroll_offset(
                                    (selection.unwrap_or(0) as f32 * row - height / 2.).max(0.),
                                );
                            }
                            scroll.show_rows(ui, 28., entries.len(), |ui, range| {
                                for index in range {
                                    let entry = entries[index];
                                    let selected = Some(index) == selection;
                                    let row = Button::selectable(selected, entry.as_str())
                                        .shortcut_text(if selected { "Tab" } else { "" })
                                        .truncate()
                                        .min_size(vec2(ui.available_width(), 28.));
                                    if ui.add(row).clicked() {
                                        browse = Some(format!("{prefix}{entry}"));
                                    }
                                }
                            });
                        }
                    });

                let manual = !self.local() && self.listing.is_none() && self.pending.is_none();
                let available = self.pending.is_none() && !self.path.trim().is_empty();
                let selected = selection.and_then(|i| entries.get(i)).and_then(|entry| {
                    self.listing
                        .as_ref()
                        .map(|list| self.join(&list.directory, entry))
                });
                self.selection = selection;
                let can_open = available && (!new_folder || selected.is_some());
                let mut create = false;
                let mut accept = false;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().interact_size.y = 30.;
                    if ui.button("Cancel").clicked() {
                        self.closed = true;
                    }
                    if new_folder {
                        ui.checkbox(&mut self.git, "Initialize Git");
                    }
                    let ink = ui.visuals().panel_fill;
                    let accent = ui.visuals().hyperlink_color;
                    let primary = |title| Button::new(RichText::new(title).color(ink)).fill(accent);
                    if new_folder {
                        create = ui.add(primary("Create and open")).clicked();
                    }
                    if !new_folder || selected.is_some() {
                        let title = if manual {
                            "Open through login"
                        } else {
                            "Open folder"
                        };
                        let button = if new_folder {
                            Button::new(title)
                        } else {
                            primary(title)
                        };
                        accept = ui.add_enabled(can_open, button).clicked();
                    }
                });
                if create {
                    self.request(
                        self.target(),
                        if self.git {
                            Action::CreateGit
                        } else {
                            Action::Create
                        },
                    );
                } else if can_open && (accept || enter) {
                    match selected.map_or_else(|| self.bookmark(), |path| self.bookmark_for(path)) {
                        Ok(b) => {
                            open = Some(b);
                            self.closed = true;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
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
            assert!(picker.poll().is_none());
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        assert!(picker.error.is_none(), "{:?}", picker.error);
    }

    fn render(
        ctx: &Context,
        picker: &mut FolderPicker,
        events: Vec<Event>,
    ) -> (
        std::collections::HashMap<String, egui::Pos2>,
        Option<Bookmark>,
    ) {
        let mut selected = None;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(680., 440.))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |_| {
            if let Some(b) = picker.show(ctx) {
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
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn create_and_open(ctx: &Context, picker: &mut FolderPicker) -> Bookmark {
        let (labels, _) = render(ctx, picker, vec![]);
        let pos = labels["Create and open"];
        for pressed in [true, false] {
            let (_, selected) = render(
                ctx,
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
            );
            if let Some(selected) = selected {
                return selected;
            }
        }
        let start = Instant::now();
        loop {
            assert!(picker.error.is_none(), "{:?}", picker.error);
            assert!(start.elapsed() < Duration::from_secs(5));
            if let Some(b) = render(ctx, picker, vec![]).1 {
                return b;
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn typing_filters_then_tab_enters_the_selected_folder_and_create_is_explicit() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Notes", "Source", "Source tools"] {
            fs::create_dir(dir.path().join(name)).unwrap();
        }
        let mut picker = FolderPicker::new(Bookmark {
            space: "Research".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        });
        wait(&mut picker);
        let ctx = Context::default();
        render(&ctx, &mut picker, vec![]);
        render(&ctx, &mut picker, vec![]);
        let (labels, _) = render(&ctx, &mut picker, vec![Event::Text("so".into())]);
        assert!(!labels.contains_key("Notes"));
        assert!(labels.contains_key("Source") && labels.contains_key("Source tools"));
        assert!(picker.pending.is_none());
        render(&ctx, &mut picker, vec![key(Key::ArrowDown)]);
        render(&ctx, &mut picker, vec![key(Key::Tab)]);
        wait(&mut picker);
        let parent = dir.path().join("Source tools");
        assert_eq!(Path::new(&picker.path), parent);
        let new = parent.join("New workspace");
        render(&ctx, &mut picker, vec![Event::Text("New workspace".into())]);
        assert!(render(&ctx, &mut picker, vec![key(Key::Enter)]).1.is_none());
        assert!(!new.exists());
        let bookmark = create_and_open(&ctx, &mut picker);
        assert!(new.is_dir());
        assert!(!new.join(".git").exists());
        assert_eq!(Path::new(&bookmark.directory), new.canonicalize().unwrap());
        assert_eq!(bookmark.name, "New workspace");
        assert_eq!(bookmark.space, "Research");
    }

    #[test]
    fn an_existing_directory_never_gets_git_initialized() {
        let dir = tempfile::tempdir().unwrap();
        let machine = Bookmark {
            space: "Research".into(),
            name: "Existing".into(),
            directory: dir.path().display().to_string(),
            ..Default::default()
        };
        assert!(local_request(machine, Action::CreateGit).is_err());
        assert!(!dir.path().join(".git").exists());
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
        let frame = |picker: &mut FolderPicker, events| render(&ctx, picker, events);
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

        let ctx = Context::default();
        render(&ctx, &mut picker, vec![]);
        render(&ctx, &mut picker, vec![]);
        let name = "O'Neil $(false) $HOME";
        render(&ctx, &mut picker, vec![Event::Text(name.into())]);
        let target = child.join(name);
        assert!(!target.exists());
        let opened = create_and_open(&ctx, &mut picker);
        assert!(target.is_dir());
        // Named as the CLI names it, with the temporary folder's link resolved.
        assert_eq!(Path::new(&opened.directory), target.canonicalize().unwrap());
        assert_eq!(opened.host, machine.host);
    }

    #[test]
    fn ssh_browsing_is_noninteractive_and_rejects_truncated_or_unsafe_names() {
        let b = Bookmark {
            kind: Kind::Ssh,
            host: "work".into(),
            directory: "~/Project files".into(),
            ..Default::default()
        };
        let command = remote_command(&b, Action::List).unwrap();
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
