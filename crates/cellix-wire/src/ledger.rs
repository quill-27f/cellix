//! Which pictures a client holds. The server sends a bitmap's bytes once per client, before
//! the first frame that names it, and tells the client to let go of the oldest past a budget;
//! the client never lets go on its own.

use std::collections::hash_map::Entry;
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
            Link::Remote => Self::with_budget(REMOTE_BUDGET),
            _ => Self::with_budget(LOCAL_BUDGET),
        }
    }

    pub fn with_budget(budget: usize) -> Self {
        Self {
            budget,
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
        *self = Self::with_budget(self.budget);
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
            match self.sizes.entry(bitmap.id) {
                Entry::Occupied(_) => self.order.retain(|id| *id != bitmap.id),
                Entry::Vacant(held) => {
                    let size = bitmap.pixels.len();
                    held.insert(size);
                    self.total += size;
                    heads.push(head(bitmap));
                }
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
}

/// A picture as it is, its bytes shared: the connection deflates them as they're written, over a
/// remote link (`Message::packed`).
fn head(bitmap: &Bitmap) -> BitmapHead {
    BitmapHead {
        id: bitmap.id,
        width: bitmap.width,
        height: bitmap.height,
        kind: bitmap.kind,
        deflated: false,
        encoding: Default::default(),
        bytes: bitmap.pixels.clone(),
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

    /// Restore the original pixels before charging, caching or painting them.
    pub fn take(&mut self, head: BitmapHead) -> io::Result<()> {
        let grey = if head.encoding == crate::BitmapEncoding::Grey {
            Some(
                head.grey_len()
                    .ok_or_else(|| crate::invalid("Invalid grey bitmap size"))?,
            )
        } else {
            None
        };
        let pixels = if head.deflated {
            Arc::new(crate::inflate(&head.bytes)?)
        } else {
            head.bytes
        };
        let pixels = if let Some(n) = grey {
            if n != pixels.len() {
                return Err(crate::invalid("Invalid grey bitmap length"));
            }
            let mut rgba = Vec::with_capacity(n * 4);
            for &v in pixels.iter() {
                rgba.extend_from_slice(&[v, v, v, 255]);
            }
            Arc::new(rgba)
        } else {
            pixels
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

    /// A client can paint its own pictures alongside ones named by the server.
    /// Only a name without pixels has to wait for the corresponding bitmap.
    pub fn will_draw(&self, paint: &cellix_render::Paint) -> bool {
        match paint {
            cellix_render::Paint::Image { bitmap, .. } => {
                !bitmap.pixels.is_empty() || self.get(bitmap.id).is_some()
            }
            _ => true,
        }
    }

    /// Keep client-rendered images intact, even when the server happens
    /// to use the same id. Resolve empty references from the server cache.
    pub fn fill(&self, grid: &mut cellix_render::Grid) {
        grid.paint.retain_mut(|paint| match paint {
            cellix_render::Paint::Image { bitmap, .. } if bitmap.pixels.is_empty() => {
                match self.get(bitmap.id) {
                    Some(held) => {
                        bitmap.width = held.width;
                        bitmap.height = held.height;
                        bitmap.kind = held.kind;
                        bitmap.pixels = held.pixels.clone();
                        true
                    }
                    None => false,
                }
            }
            _ => true,
        });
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

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use cellix_render::{Bitmap, Bounds, Grid, Paint, Pixels, Rgb, Style};

    use super::Held;
    use crate::frames::BitmapHead;

    #[test]
    fn only_a_new_peer_gets_one_channel_for_an_opaque_grey_picture() {
        use crate::{BitmapEncoding, Message, ServerMsg};
        for (minor, last, grey) in [
            (106, [7, 7, 7, 255], false),
            (107, [7, 7, 7, 255], true),
            (107, [7, 7, 7, 254], false),
            (107, [7, 7, 8, 255], false),
            (107, [8, 7, 7, 255], false),
        ] {
            let rgba = Arc::new([[9, 9, 9, 255], last].concat());
            let picture = Bitmap {
                id: 7,
                width: 2,
                height: 1,
                kind: Pixels::Rgba,
                pixels: rgba.clone(),
            };
            let mut sent = super::Sent::with_budget(1024);
            let mut head = sent.name([&picture]).pop().unwrap();
            let original = crate::encode(&head).unwrap();
            head.for_minor(minor);
            assert_eq!(crate::encode(&head).unwrap(), original);
            let Some(ServerMsg::Bitmap(head)) = ServerMsg::Bitmap(head).packed() else {
                panic!()
            };
            assert_eq!(head.encoding == BitmapEncoding::Grey, grey);
            assert_eq!(
                crate::inflate(&head.bytes).unwrap().len(),
                if grey { 2 } else { 8 }
            );
            let mut held = Held::new();
            held.take(head).unwrap();
            assert_eq!(held.get(7).unwrap().pixels, rgba);
            assert_eq!(sent.total(), 8);
            assert_eq!(held.bytes(), 8);
        }
    }

    #[test]
    fn grey_pixels_must_match_the_advertised_sheet_before_expansion() {
        let mut held = Held::new();
        for (w, h, n) in [(2, 2, 3), (2, 2, 5), (u32::MAX, 2, 1), (u32::MAX, 1, 1)] {
            for deflated in [false, true] {
                let bytes = vec![42; n];
                let head = BitmapHead {
                    id: 5,
                    width: w,
                    height: h,
                    kind: Pixels::Rgba,
                    encoding: crate::BitmapEncoding::Grey,
                    deflated,
                    bytes: Arc::new(if deflated {
                        crate::deflate(&bytes).unwrap()
                    } else {
                        bytes
                    }),
                };
                assert!(held.take(head).is_err());
                assert!(held.is_empty());
            }
        }
    }

    /// A grid drawn from data names its pictures without their pixels: those the client holds
    /// are filled in, as a frame's are, and one it doesn't hold isn't drawn.
    #[test]
    fn a_grid_drawn_from_data_gets_its_pictures_pixels_from_what_is_held() {
        let mut held = Held::new();
        held.take(BitmapHead {
            id: 5,
            width: 1,
            height: 1,
            kind: Pixels::Rgba,
            deflated: false,
            encoding: Default::default(),
            bytes: Arc::new(vec![1, 2, 3, 4]),
        })
        .unwrap();
        let named = |id| Paint::Image {
            bounds: Bounds::cells(0.0, 0.0, 1.0, 1.0),
            clip: Bounds::cells(0.0, 0.0, 4.0, 4.0),
            bitmap: Bitmap {
                id,
                width: 0,
                height: 0,
                kind: Pixels::Rgba,
                pixels: Arc::new(Vec::new()),
            },
            color: Rgb(0, 0, 0),
        };
        let mut grid = Grid::new(4, 4, Style::default());
        grid.paint.push(named(5));
        grid.paint.push(named(6));
        held.fill(&mut grid);
        let images: Vec<_> = (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Image { bitmap, .. } => Some((bitmap.id, bitmap.width, bitmap.pixels.len())),
                _ => None,
            })
            .collect();
        assert_eq!(images, [(5, 1, 4)]);
    }
}
