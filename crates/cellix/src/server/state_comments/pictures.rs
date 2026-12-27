//! Each window asks for the pictures named on the current document's cards.
//! Decode off the server loop and put pixels ahead of the delta naming them.
use super::App;
use crate::rendered::Figure;
use cellix_wire::{
    Link, ServerMsg,
    comments::{PICTURES_MOST, PICTURES_SINCE, Thumbnail},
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
    cell: (u32, u32),
    files: Vec<Source>,
}

type Answer = (Request, Vec<(String, Figure)>);

#[derive(Default)]
pub(crate) struct Previews {
    names: Vec<String>,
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
            sent: ledger::Sent::with_budget(budget),
            ..Self::default()
        }
    }

    pub fn watch(&mut self, names: Vec<String>) -> Result<(), String> {
        if self.budget == 0
            || names.len() > PICTURES_MOST
            || names.iter().any(|name| name.len() > 2048)
        {
            return Err("Cannot show those comment pictures".into());
        }
        if names != self.names {
            self.names = names;
            self.last = None;
        }
        Ok(())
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
            && self.desired.cell.0 > 0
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
            if cell.0 > 0
                && cell.1 > 0
                && !self.names.is_empty()
                && let Ok(root) = app.workspace.root().canonicalize()
            {
                files.extend(self.names.iter().filter_map(|name| source(&root, name)));
            }
            self.desired = Request { cell, files };
        }
        if self
            .ready
            .as_ref()
            .is_none_or(|(request, _)| *request != self.desired)
        {
            self.ready = None;
            if self.decoding.is_none() && !self.desired.files.is_empty() {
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
                for file in &request.files {
                    if let Some(figure) =
                        crate::rendered::thumbnail(&file.path, request.cell, crate::app::THUMBNAIL)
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
