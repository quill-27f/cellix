//! Only on a remote Desktop connection (1.12). Never part of the browser
//! action API. The server stores an opaque snapshot under the user's home.
//! No request can name a directory. Keep secrets out of diagnostic output.
use serde::{Deserialize, Serialize};
use std::fmt;

pub const MAX_STATE: usize = 16 << 20;
pub const MAX_CHUNK: usize = 256 << 10;
pub type Key = [u8; 32];

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Request {
    Load {
        desktop: Key,
    },
    Save {
        previous: Key,
        #[serde(with = "serde_bytes")]
        state: Vec<u8>,
    },
    Clear,
    Begin {
        name: String,
    },
    Chunk(#[serde(with = "serde_bytes")] Vec<u8>),
    Finish,
    Cancel,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reply {
    Loaded {
        revision: Key,
        #[serde(with = "serde_bytes")]
        state: Vec<u8>,
    },
    Saved {
        revision: Key,
    },
    Conflict,
    Cleared,
    Continue,
    Downloaded,
    Cancelled,
    Failed,
}

impl fmt::Debug for Request {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Private browser request")
    }
}

impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Private browser reply")
    }
}
