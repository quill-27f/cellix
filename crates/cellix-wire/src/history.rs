//! Compression history belongs to one connection, one stream each way. The server's
//! grid frames share it, or on the state route (1.13), which has no frames, the state
//! messages both ways. A clipboard, file, bitmap or other message never enters it.
//! Sync-flush at each boundary so the reader needs no part of the next frame.
use std::collections::VecDeque;
use std::io::{self, Write};

use flate2::{Compress, Compression, Decompress, FlushCompress, FlushDecompress, Status};

use crate::{Message, frame, invalid};

// Large frames use the ordinary independent encoding. Keep the allocation
// requested by a length prefix small even on a malformed stream.
const LIMIT: usize = 1 << 20;
/// What a sync flush ends with.
const MARK: [u8; 4] = [0, 0, 255, 255];
/// A chunk longer than this may have been cut short by 0.42.1 or an earlier Cellix: the flush
/// they asked for stopped once its 32 KiB were full, and the rest went out with the chunk after.
const CUT_FROM: usize = 32 * 1024;

/// Writes messages to one peer. Opt in only after its Hello.
#[derive(Default)]
pub struct Encoder {
    history: bool,
    grid: Option<Compress>,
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
            .get_or_insert_with(|| Compress::new(Compression::default(), true));
        let mut chunk = Vec::with_capacity(4 + bytes.len() / 2 + 64);
        chunk.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
        flush_whole(stream, &bytes, &mut chunk)?;
        crate::write_frame(w, frame::GRID, &chunk)
    }
}

/// Compresses `bytes` onto `out` and flushes, asking again until the flush leaves room unused,
/// which is how zlib says it's done. A `ZlibEncoder`'s own `flush` asks once: past 32 KiB its
/// end was left for the next message, and the peer, which waits for none, hung up.
fn flush_whole(stream: &mut Compress, bytes: &[u8], out: &mut Vec<u8>) -> io::Result<()> {
    let start = stream.total_in();
    loop {
        out.reserve(4096);
        let at = (stream.total_in() - start) as usize;
        stream
            .compress_vec(&bytes[at..], out, FlushCompress::Sync)
            .map_err(invalid)?;
        if (stream.total_in() - start) as usize == bytes.len() && out.len() < out.capacity() {
            return Ok(());
        }
    }
}

/// Reads messages from one connection, including ordinary standalone frames.
#[derive(Default)]
pub struct Decoder {
    grid: Option<Decompress>,
    /// The message a chunk cut short began, and how many bytes the whole of it has.
    cut: Option<(Vec<u8>, usize)>,
    /// Messages read whole and not yet given.
    ready: VecDeque<Vec<u8>>,
}

impl Decoder {
    pub fn read(&mut self, r: &mut impl io::Read) -> io::Result<crate::Incoming> {
        match self.next_ready() {
            Some(bytes) => Ok(crate::Incoming::Msg(bytes)),
            None => crate::read_with(r, Some(self)),
        }
    }

    pub(super) fn next_ready(&mut self) -> Option<Vec<u8>> {
        self.ready.pop_front()
    }

    /// Takes a chunk of the stream: its message is ready, unless an earlier Cellix cut the
    /// chunk short, when the message's end comes with the next one.
    pub(super) fn expand(&mut self, payload: &[u8]) -> io::Result<()> {
        let Some((length, chunk)) = payload.split_first_chunk::<4>() else {
            return Err(invalid("missing grid length"));
        };
        let size = u32::from_be_bytes(*length) as usize;
        let marked = chunk.ends_with(&MARK);
        if size == 0 || size > LIMIT || !(marked || chunk.len() > CUT_FROM) {
            return Err(invalid("invalid grid chunk"));
        }
        let owed = (self.cut.as_ref()).map_or(0, |(had, whole)| whole - had.len());
        // One extra byte leaves space to consume the flush marker and
        // distinguishes excess output from a frame of exactly this size.
        let mut bytes = vec![0; owed + size + 1];
        let stream = self.grid.get_or_insert_with(|| Decompress::new(true));
        let (input, output) = (stream.total_in(), stream.total_out());
        let status = stream
            .decompress(chunk, &mut bytes, FlushDecompress::Sync)
            .map_err(invalid)?;
        let came = (stream.total_out() - output) as usize;
        if status != Status::Ok
            || stream.total_in() - input != chunk.len() as u64
            || came > owed + size
            || came < owed
            || (marked && came != owed + size)
        {
            return Err(invalid("incomplete or oversized grid chunk"));
        }
        bytes.truncate(came);
        let own = bytes.split_off(owed);
        if let Some((mut had, _)) = self.cut.take() {
            had.extend(bytes);
            self.ready.push_back(had);
        }
        if own.len() == size {
            self.ready.push_back(own);
        } else {
            self.cut = Some((own, size));
        }
        Ok(())
    }
}
