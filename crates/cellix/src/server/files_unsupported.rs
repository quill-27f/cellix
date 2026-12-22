//! Copying files to and from a window needs a folder held open against links, which is written
//! for Unix. Elsewhere each request says so, and nothing is read or written.
use cellix_wire::files::{Open, Reply, Request};
use std::path::{Path, PathBuf};

#[derive(Default)]
pub(super) struct Files;

fn refused(id: u64) -> Reply {
    Reply::Failed {
        id,
        reason: "Copying files isn't available on this system yet".into(),
    }
}

impl Files {
    pub fn take_published(&mut self) -> Option<PathBuf> {
        None
    }

    pub fn request(&mut self, _root: &Path, _dest: &Path, request: Request) -> Option<Reply> {
        match request {
            Request::Upload { id, .. } | Request::Next { id } => Some(refused(id)),
            _ => None,
        }
    }

    pub fn offer(
        &mut self,
        _root: &Path,
        _action: Open,
        _path: PathBuf,
        _html: Option<Vec<u8>>,
    ) -> Reply {
        refused(0)
    }
}
