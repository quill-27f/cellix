//! An editable prefix, then the rest of the same open file. Building a rope,
//! decoding UTF-8 and reading the disk all happen off the input thread.
use crate::Rope;
use std::io::{self, Read};
use std::sync::{Arc, OnceLock};

type Part = Arc<OnceLock<io::Result<Rope>>>;

#[derive(Clone, Debug)]
pub(crate) enum Loading {
    Prefix(Part, Part),
    Tail(Part),
    Failed,
}

impl Loading {
    pub fn start(file: std::fs::File, wake: fn()) -> io::Result<Self> {
        let first = Part::default();
        let rest = Part::default();
        let reading = Self::Prefix(first.clone(), rest.clone());
        std::thread::Builder::new()
            .name("read file".into())
            .spawn(move || {
                let mut reader = file.take(16 * 1024);
                let mut bytes = Vec::new();
                let mut split = 0;
                let prefix = reader.read_to_end(&mut bytes).and_then(|_| {
                    let text = match std::str::from_utf8(&bytes) {
                        Ok(text) => text,
                        Err(error) if error.error_len().is_none() => {
                            std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap()
                        }
                        Err(error) => {
                            return Err(io::Error::new(io::ErrorKind::InvalidData, error));
                        }
                    };
                    // Leave a possible CRLF together across the boundary.
                    let text = text.strip_suffix('\r').unwrap_or(text);
                    split = text.len();
                    Ok(Rope::from_str(text))
                });
                let valid = prefix.is_ok();
                let _ = first.set(prefix);
                wake();
                if valid && Arc::strong_count(&rest) > 1 {
                    let tail = bytes[split..].chain(reader.into_inner());
                    let _ = rest.set(Rope::from_reader(tail));
                    wake();
                }
            })?;
        Ok(reading)
    }

    pub fn take(slot: &mut Option<Self>) -> io::Result<Option<Rope>> {
        let (part, next) = match slot {
            Some(Self::Prefix(first, rest)) => (first, Some(Self::Tail(rest.clone()))),
            Some(Self::Tail(rest)) => (rest, None),
            _ => return Ok(None),
        };
        let Some(result) = part.get() else {
            return Ok(None);
        };
        let piece = result
            .as_ref()
            .cloned()
            .map_err(|e| io::Error::new(e.kind(), e.to_string()));
        *slot = if piece.is_ok() {
            next
        } else {
            Some(Self::Failed)
        };
        Ok(Some(piece?))
    }
}
