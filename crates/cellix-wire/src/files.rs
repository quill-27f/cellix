//! Wire 1.24. One outstanding chunk in each direction per window. A client
//! can only pull the item its own view offered, never request a path.
use serde::{Deserialize, Serialize};

pub const SINCE: u16 = 24;
pub const CHUNK: usize = 512 * 1024;
pub const MAX_UPLOAD: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Open {
    Browser,
    Reveal,
    DefaultApp,
    Download,
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    /// `id` tags every reply to this upload, so a late reply to one the person cancelled never
    /// drives the next.
    Upload {
        #[serde(default)]
        id: u64,
        name: String,
        size: u64,
    },
    Write(#[serde(with = "serde_bytes")] Vec<u8>),
    Commit,
    CancelUpload,
    Next {
        id: u64,
    },
    Cancel {
        id: u64,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    /// An HTTP(S) URL, or an absolute path on a local connection only.
    Open {
        action: Open,
        target: String,
    },
    Offer {
        id: u64,
        action: Open,
        name: String,
    },
    /// A path relative to the offered item, empty for the item itself.
    /// No size means a directory, zero means an empty file.
    Entry {
        id: u64,
        path: String,
        size: Option<u64>,
    },
    Data {
        id: u64,
        #[serde(with = "serde_bytes")]
        bytes: Vec<u8>,
    },
    /// `left_out` counts what the server can't offer from a folder: links, sockets and names
    /// that can't be kept on another system.
    Done {
        id: u64,
        #[serde(default)]
        left_out: u32,
    },
    Failed {
        id: u64,
        reason: String,
    },
    /// `to` is the folder the upload lands in, said with the first.
    Written {
        #[serde(default)]
        id: u64,
        bytes: u64,
        #[serde(default)]
        to: String,
    },
    Uploaded {
        #[serde(default)]
        id: u64,
        name: String,
    },
    UploadFailed {
        #[serde(default)]
        id: u64,
        reason: String,
    },
    #[serde(other)]
    Unknown,
}

/// Only one portable path component. Backslashes and drive prefixes
/// would change a filename into a path on a Windows client.
pub fn valid_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.contains(['/', '\\', ':'])
        && !name.contains(char::is_control)
}
