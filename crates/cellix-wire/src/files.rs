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
    Upload {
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
    Done {
        id: u64,
    },
    Failed {
        id: u64,
        reason: String,
    },
    Written {
        bytes: u64,
    },
    Uploaded {
        name: String,
    },
    UploadFailed {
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
