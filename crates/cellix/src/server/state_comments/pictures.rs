//! Each window asks for the pictures named on the current document's cards.
//! Decode off the server loop and put pixels ahead of the delta naming them.
use super::App;
use crate::rendered::Figure;
use cellix_wire::{
    Link, ServerMsg,
    comments::{INSPECT_SINCE, Inspection, PICTURES_MOST, PICTURES_SINCE, Thumbnail},
    ledger,
};
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant, SystemTime};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Source {
    name: String,
    path: PathBuf,
    stamp: Option<SystemTime>,
    bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Request {
    enlarged: bool,
    cell: (u32, u32),
    files: Vec<Source>,
}

type Answer = (Request, Vec<(String, Figure)>);

#[derive(Default)]
pub(crate) struct Previews {
    names: Vec<String>,
    can_inspect: bool,
    enlarged: bool,
    last: Option<Instant>,
    desired: Request,
    ready: Option<Answer>,
    decoding: Option<Receiver<Answer>>,
    budget: usize,
    sent: ledger::Sent,
    messages: Vec<ServerMsg>,
}

impl std::fmt::Debug for Previews {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Previews")
            .field("names", &self.names)
            .finish_non_exhaustive()
    }
}

impl Previews {
    pub fn new(minor: u16, link: Link) -> Self {
        if minor < PICTURES_SINCE {
            return Self::default();
        }
        let budget = if link == Link::Remote {
            ledger::REMOTE_BUDGET
        } else {
            ledger::LOCAL_BUDGET
        } / 8;
        Self {
            budget,
            can_inspect: minor >= INSPECT_SINCE,
            sent: ledger::Sent::with_budget(budget),
            ..Self::default()
        }
    }

    pub fn watch(&mut self, names: Vec<String>, enlarged: bool) -> Result<(), String> {
        if self.budget == 0
            || (enlarged && (!self.can_inspect || names.len() != 1))
            || names.len() > PICTURES_MOST
            || names.iter().any(|name| name.len() > 2048)
        {
            return Err("Cannot show those comment pictures".into());
        }
        if names != self.names || enlarged != self.enlarged {
            self.enlarged = enlarged;
            self.names = names;
            self.last = None;
        }
        Ok(())
    }

    pub fn inspection(&self) -> Inspection {
        if !self.enlarged {
            return Inspection::Closed;
        }
        let Some(file) = self.desired.files.first() else {
            return Inspection::Missing(self.names[0].clone());
        };
        // Loading is window-local. Once a result arrives it either has pixels,
        // or we can explain why only the file details are available.
        if self.desired.cell.0 > 0 && self.ready.is_none() && self.decoding.is_some() {
            return Inspection::Closed;
        }
        Inspection::File {
            name: file.name.clone(),
            bytes: file.bytes,
        }
    }

    pub fn poll(&mut self) -> bool {
        if let Some(worker) = &self.decoding {
            match worker.try_recv() {
                Ok(answer) => {
                    self.decoding = None;
                    if answer.0 == self.desired {
                        self.ready = Some(answer);
                    }
                    return true;
                }
                Err(TryRecvError::Disconnected) => self.decoding = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        // While visible, notice files replaced in place as well as edited comments.
        !self.names.is_empty()
            && (self.enlarged || self.desired.cell.0 > 0)
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
    }

    pub fn take_bitmaps(&mut self) -> Vec<ServerMsg> {
        std::mem::take(&mut self.messages)
    }

    pub fn show(&mut self, app: &App) -> Vec<Thumbnail> {
        if self.budget == 0 {
            return Vec::new();
        }
        let measure = app.measure();
        let cell = measure
            .cell_pixels()
            .filter(|_| !measure.in_cells())
            .unwrap_or_default();
        if self
            .last
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(1))
            || cell != self.desired.cell
        {
            self.last = Some(Instant::now());
            let mut files = Vec::new();
            if (self.enlarged || (cell.0 > 0 && cell.1 > 0))
                && !self.names.is_empty()
                && let Ok(root) = app.workspace.root().canonicalize()
            {
                files.extend(self.names.iter().filter_map(|name| source(&root, name)));
            }
            self.desired = Request {
                cell,
                files,
                enlarged: self.enlarged,
            };
        }
        if self
            .ready
            .as_ref()
            .is_none_or(|(request, _)| *request != self.desired)
        {
            self.ready = None;
            if cell.0 > 0 && cell.1 > 0 && self.decoding.is_none() && !self.desired.files.is_empty()
            {
                self.start();
            }
            return Vec::new();
        }
        let Some((_, figures)) = &self.ready else {
            return Vec::new();
        };
        let headers = self.sent.name(figures.iter().map(|(_, f)| &f.bitmap));
        let forget = self.sent.take_forget();
        if !forget.is_empty() {
            self.messages.push(ServerMsg::ForgetBitmaps(forget));
        }
        self.messages
            .extend(headers.into_iter().map(ServerMsg::Bitmap));
        figures
            .iter()
            .map(|(name, f)| Thumbnail {
                name: name.clone(),
                bitmap: f.bitmap.id,
                width: (f.width * 64.).round() as u32,
                height: (f.height * 64.).round() as u32,
            })
            .collect()
    }

    /// One worker per link, even when the person switches documents rapidly.
    fn start(&mut self) {
        let request = self.desired.clone();
        let (send, receive) = crate::wake::channel();
        let mut room = self.budget;
        let worker = std::thread::Builder::new()
            .name("comment-pictures".into())
            .spawn(move || {
                let mut pictures = Vec::new();
                // Fit the remote bitmap budget even with large cells.
                let bounds = if request.enlarged {
                    let (w, h) = request.cell;
                    let scale = (room as f64 / (4. * 128. * 36. * f64::from(w) * f64::from(h)))
                        .sqrt()
                        .min(1.) as f32;
                    (128. * scale, 36. * scale)
                } else {
                    crate::app::THUMBNAIL
                };
                for file in &request.files {
                    if let Some(figure) =
                        crate::rendered::thumbnail(&file.path, request.cell, bounds)
                    {
                        let size = figure.bitmap.pixels.len();
                        if size > room {
                            continue;
                        }
                        room -= size;
                        pictures.push((file.name.clone(), figure));
                    }
                }
                let _ = send.send((request, pictures));
            });
        if worker.is_ok() {
            self.decoding = Some(receive);
        }
    }
}

/// A card can contain words supplied by another author. A preview stays
/// inside this project even when an intermediate folder is a symlink.
fn source(root: &Path, name: &str) -> Option<Source> {
    if !Path::new(name)
        .components()
        .all(|c| matches!(c, Component::Normal(_)))
        || cellix_components::threads::picture_spans(name) != [(0, name.len())]
    {
        return None;
    }
    let path = root.join(name).canonicalize().ok()?;
    if !path.starts_with(root) {
        return None;
    }
    let info = path.metadata().ok()?;
    if !info.is_file() || info.len() > 20 << 20 {
        return None;
    }
    Some(Source {
        name: name.to_owned(),
        path,
        stamp: info.modified().ok(),
        bytes: info.len(),
    })
}

use cellix_wire::comments::{BROWSE_SINCE, PictureFiles};

/// A second opening during the same walk can use its answer. The window
/// ignores results for a picker it has closed.
#[derive(Default, Debug)]
pub(crate) struct Choices {
    on: bool,
    serial: u64,
    running: Option<Receiver<PictureFiles>>,
    ready: Option<PictureFiles>,
}

impl Choices {
    pub fn new(minor: u16) -> Self {
        Self {
            on: minor >= BROWSE_SINCE,
            ..Self::default()
        }
    }

    pub fn ask(&mut self, root: &Path, serial: u64) -> Result<(), String> {
        if !self.on {
            return Err("Update the server to list pictures".into());
        }
        self.serial = serial;
        if self.running.is_some() {
            return Ok(());
        }
        self.ready = None;
        let root = root.to_path_buf();
        let (send, recv) = crate::wake::channel();
        std::thread::Builder::new()
            .name("comment-picture-list".into())
            .spawn(move || {
                let mut list = PictureFiles::default();
                let mut bytes = 0;
                cellix_core::walk_files(&root, |path| {
                    if !crate::app::is_image(&path) {
                        return true;
                    }
                    let Some(name) = path.strip_prefix(&root).ok().and_then(Path::to_str) else {
                        return true;
                    };
                    if name.len() > 2048 || name.chars().any(char::is_control) {
                        return true;
                    }
                    bytes += name.len();
                    if bytes > 512 * 1024 || list.files.len() >= 4096 {
                        list.limited = true;
                        return false;
                    }
                    list.files
                        .push(name.replace(std::path::MAIN_SEPARATOR, "/"));
                    true
                });
                let _ = send.send(list);
            })
            .map_err(|why| format!("Could not list pictures: {why}"))?;
        self.running = Some(recv);
        Ok(())
    }

    pub fn poll(&mut self) -> bool {
        let Some(worker) = &self.running else {
            return false;
        };
        let mut files = match worker.try_recv() {
            Ok(list) => list,
            Err(TryRecvError::Disconnected) => PictureFiles::default(),
            Err(TryRecvError::Empty) => return false,
        };
        self.running = None;
        files.serial = self.serial;
        self.ready = Some(files);
        true
    }

    pub fn take(&mut self) -> Option<PictureFiles> {
        self.ready.take()
    }
}
