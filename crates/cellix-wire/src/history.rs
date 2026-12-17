//! Compression history belongs to one connection, one stream each way. The server's
//! grid frames share it, or on the state route (1.13), which has no frames, the state
//! messages both ways. A clipboard, file, bitmap or other message never enters it.
//! Sync-flush at each boundary so the reader needs no part of the next frame.
use std::io::{self, Write};

use flate2::{Compression, Decompress, FlushDecompress, Status, write::ZlibEncoder};

use crate::{Message, frame, invalid};

// Large frames use the ordinary independent encoding. Keep the allocation
// requested by a length prefix small even on a malformed stream.
const LIMIT: usize = 1 << 20;

/// Writes messages to one peer. Opt in only after its Hello.
#[derive(Default)]
pub struct Encoder {
    history: bool,
    grid: Option<ZlibEncoder<Vec<u8>>>,
}

impl Encoder {
    pub fn enable_grid_history(&mut self) {
        self.history = true;
    }

    pub fn write<W: Write>(
        &mut self,
        w: &mut W,
        msg: &impl Message,
        deflate: bool,
    ) -> io::Result<usize> {
        if !(deflate && self.history && msg.is_grid()) {
            return crate::write(w, msg, deflate);
        }
        let bytes = crate::encode(msg)?;
        if bytes.len() > LIMIT {
            return crate::write_frame(w, frame::DEFLATED, &crate::deflate(&bytes)?);
        }
        let stream = self
            .grid
            .get_or_insert_with(|| ZlibEncoder::new(Vec::new(), Compression::default()));
        let chunk = stream.get_mut();
        chunk.clear();
        chunk.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        stream.write_all(&bytes)?;
        stream.flush()?;
        crate::write_frame(w, frame::GRID, stream.get_ref())
    }
}

/// Reads messages from one connection, including ordinary standalone frames.
#[derive(Default)]
pub struct Decoder {
    grid: Option<Decompress>,
}

impl Decoder {
    pub fn read(&mut self, r: &mut impl io::Read) -> io::Result<crate::Incoming> {
        crate::read_with(r, Some(self))
    }

    pub(super) fn expand(&mut self, payload: &[u8]) -> io::Result<Vec<u8>> {
        let Some((length, chunk)) = payload.split_first_chunk::<4>() else {
            return Err(invalid("missing grid length"));
        };
        let size = u32::from_be_bytes(*length) as usize;
        if size == 0 || size > LIMIT || !chunk.ends_with(&[0, 0, 255, 255]) {
            return Err(invalid("invalid grid chunk"));
        }
        // One extra byte leaves space to consume the flush marker and
        // distinguishes excess output from a frame of exactly this size.
        let mut bytes = vec![0; size + 1];
        let stream = self.grid.get_or_insert_with(|| Decompress::new(true));
        let (input, output) = (stream.total_in(), stream.total_out());
        let status = stream
            .decompress(chunk, &mut bytes, FlushDecompress::Sync)
            .map_err(invalid)?;
        if status != Status::Ok
            || stream.total_in() - input != chunk.len() as u64
            || stream.total_out() - output != size as u64
        {
            return Err(invalid("incomplete or oversized grid chunk"));
        }
        bytes.truncate(size);
        Ok(bytes)
    }
}
