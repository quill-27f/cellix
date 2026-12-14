//! Which pictures a client holds. The server sends a bitmap's bytes once per client, before
//! the first frame that names it, and tells the client to let go of the oldest past a budget;
//! the client never lets go on its own.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::sync::Arc;

use cellix_render::{Bitmap, Pixels};

use crate::frames::BitmapHead;
use crate::msg::Link;

/// Bytes of pictures a client on this machine holds at most.
pub const LOCAL_BUDGET: usize = 256 << 20;
/// Bytes of pictures a client over a remote link holds at most.
pub const REMOTE_BUDGET: usize = 64 << 20;

/// The server's record, per client, of the bitmaps it has sent.
#[derive(Debug, Default)]
pub struct Sent {
    budget: usize,
    /// Deflate bitmaps' bytes: over a remote link.
    deflate: bool,
    /// Bytes each holds, by id.
    sizes: HashMap<u64, usize>,
    /// Ids from the one used longest ago to the last.
    order: VecDeque<u64>,
    total: usize,
    /// Ids the client is to let go of, for `ServerMsg::ForgetBitmaps`.
    forget: Vec<u64>,
}

impl Sent {
    pub fn new(link: Link) -> Self {
        match link {
            Link::Remote => Self::with_budget(REMOTE_BUDGET, true),
            _ => Self::with_budget(LOCAL_BUDGET, false),
        }
    }

    pub fn with_budget(budget: usize, deflate: bool) -> Self {
        Self {
            budget,
            deflate,
            ..Self::default()
        }
    }

    /// Whether the client holds this picture.
    pub fn has(&self, id: u64) -> bool {
        self.sizes.contains_key(&id)
    }

    /// Bytes of pictures the client holds.
    pub fn total(&self) -> usize {
        self.total
    }

    /// Forgets everything sent: a client that asked for a whole frame may have lost what it
    /// held, so every picture goes again.
    pub fn clear(&mut self) {
        let budget = self.budget;
        let deflate = self.deflate;
        *self = Self::with_budget(budget, deflate);
    }

    /// The ids the client is to let go of, for `ServerMsg::ForgetBitmaps`, sent before the
    /// frame they came with.
    pub fn take_forget(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.forget)
    }

    /// Notes that a frame names these pictures: the header and bytes of each the client
    /// doesn't hold, to send before the frame, and past the budget the oldest the frame
    /// doesn't name, to forget.
    pub fn name<'a>(&mut self, bitmaps: impl IntoIterator<Item = &'a Bitmap>) -> Vec<BitmapHead> {
        let mut heads = Vec::new();
        let mut named = HashSet::new();
        for bitmap in bitmaps {
            if !named.insert(bitmap.id) {
                continue;
            }
            if self.sizes.contains_key(&bitmap.id) {
                self.order.retain(|id| *id != bitmap.id);
            } else {
                let head = self.head(bitmap);
                let size = bitmap.pixels.len();
                self.sizes.insert(bitmap.id, size);
                self.total += size;
                heads.push(head);
            }
            self.order.push_back(bitmap.id);
        }
        while self.total > self.budget {
            let Some(at) = self.order.iter().position(|id| !named.contains(id)) else {
                break;
            };
            let Some(id) = self.order.remove(at) else {
                break;
            };
            self.total -= self.sizes.remove(&id).unwrap_or(0);
            self.forget.push(id);
        }
        heads
    }

    fn head(&self, bitmap: &Bitmap) -> BitmapHead {
        let deflated = self.deflate.then(|| crate::deflate(&bitmap.pixels).ok());
        let (bytes, deflated) = match deflated.flatten() {
            Some(bytes) => (Arc::new(bytes), true),
            None => (bitmap.pixels.clone(), false),
        };
        BitmapHead {
            id: bitmap.id,
            width: bitmap.width,
            height: bitmap.height,
            kind: bitmap.kind,
            deflated,
            bytes,
        }
    }
}

/// A picture a client holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeldBitmap {
    pub width: u32,
    pub height: u32,
    pub kind: Pixels,
    pub pixels: Arc<Vec<u8>>,
}

/// The client's pictures, by id.
#[derive(Debug, Default)]
pub struct Held {
    bitmaps: HashMap<u64, HeldBitmap>,
}

impl Held {
    pub fn new() -> Self {
        Self::default()
    }

    /// Keeps a picture that came, inflating its bytes if they're deflated. Its bytes are kept
    /// as the server's bitmap had them, whatever their length: the rasterizer reads what's
    /// there, on either side.
    pub fn take(&mut self, head: BitmapHead) -> io::Result<()> {
        let pixels = if head.deflated {
            Arc::new(crate::inflate(&head.bytes)?)
        } else {
            head.bytes
        };
        self.bitmaps.insert(
            head.id,
            HeldBitmap {
                width: head.width,
                height: head.height,
                kind: head.kind,
                pixels,
            },
        );
        Ok(())
    }

    /// Lets go of pictures the server said no frame names any more.
    pub fn forget(&mut self, ids: &[u64]) {
        for id in ids {
            self.bitmaps.remove(id);
        }
    }

    pub fn get(&self, id: u64) -> Option<&HeldBitmap> {
        self.bitmaps.get(&id)
    }

    pub fn len(&self) -> usize {
        self.bitmaps.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bitmaps.is_empty()
    }

    /// Bytes of pictures held.
    pub fn bytes(&self) -> usize {
        self.bitmaps.values().map(|b| b.pixels.len()).sum()
    }

    /// Lets go of everything: the connection was made again.
    pub fn clear(&mut self) {
        self.bitmaps.clear();
    }
}
