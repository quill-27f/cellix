//! Receiver for the direct, in-band Kitty subset emitted by cellix-term's PixelBackend.
//! PTY reads can end inside any escape or tile. Keep a synchronized frame private until
//! its final CSI so incremental updates never expose half of a scroll or resize.
use base64::{Engine, engine::general_purpose::STANDARD};
use egui::{ColorImage, Painter, Rect, TextureHandle, TextureOptions, pos2, vec2};
use flate2::read::ZlibDecoder;
use std::{collections::HashMap, io::Read};

// Cellix budgets 64 MiB of decoded RGB and evicts old tiles at the end of a frame.
const CACHE: usize = 96 * 1024 * 1024;
const MAX_TILE: usize = 16 * 1024 * 1024;
const MAX_ITEMS: usize = 16384;
const MAX_APC: usize = 4608;

struct Tile {
    size: [usize; 2],
    rgb: Vec<u8>,
    textures: Vec<TextureHandle>,
}
impl Tile {
    fn bytes(&self) -> usize {
        self.size[0] * self.size[1] * 3
    }
    fn upload(&mut self, painter: &Painter) {
        if self.rgb.is_empty() {
            return;
        }
        let [w, h] = self.size;
        let side = painter.ctx().input(|i| i.max_texture_side).max(1);
        // Tiles are row bands; on wide and high-DPI displays one row can be wider
        // than the GPU's texture limit. Split it without resampling the glyphs.
        if h > side {
            return;
        }
        for left in (0..w).step_by(side) {
            let width = (w - left).min(side);
            let image = if width == w {
                ColorImage::from_rgb(self.size, &self.rgb)
            } else {
                let mut part = Vec::with_capacity(width * h * 3);
                for line in self.rgb.chunks_exact(w * 3) {
                    part.extend_from_slice(&line[left * 3..(left + width) * 3]);
                }
                ColorImage::from_rgb([width, h], &part)
            };
            self.textures.push(painter.ctx().load_texture(
                "Cellix row",
                image,
                TextureOptions::NEAREST,
            ));
        }
        self.rgb = Vec::new();
    }
}

struct Transfer {
    id: u32,
    size: [usize; 2],
    data: Vec<u8>,
}
impl Transfer {
    fn finish(self) -> Option<Command> {
        let [width, height] = self.size;
        let bytes = width * height * 3;
        let compressed = STANDARD.decode(self.data).ok()?;
        let mut rgb = Vec::with_capacity(bytes);
        ZlibDecoder::new(compressed.as_slice())
            .take(bytes as u64 + 1)
            .read_to_end(&mut rgb)
            .ok()?;
        if rgb.len() != bytes {
            return None;
        }
        Some(Command::Upload(
            self.id,
            Tile {
                size: self.size,
                rgb,
                textures: Vec::new(),
            },
        ))
    }
}
#[derive(Clone, Copy)]
struct Placement {
    cursor: [u16; 2],
    offset: [u16; 2],
    source: [u16; 4],
    cells: [u16; 2],
    layer: i32,
    order: u64,
}

enum Command {
    Upload(u32, Tile),
    Place(u32, u32, Placement),
    Delete(char, u32, u32, i32),
}

#[derive(Default)]
struct Frame {
    commands: Vec<Command>,
    bytes: usize,
}

#[derive(Default)]
pub struct Graphics {
    escape: Vec<u8>,
    discard: bool,
    transfer: Option<Transfer>,
    cursor: [u16; 2],
    pending: Option<Frame>,
    tiles: HashMap<u32, Tile>,
    bytes: usize,
    placements: HashMap<(u32, u32), Placement>,
    order: u64,
}

impl Graphics {
    /// Strip graphics from the VT stream. Other controls, including mouse modes,
    /// alternate screen, probes and the desktop handshake, keep their exact bytes.
    pub fn feed(&mut self, data: &[u8]) -> Vec<u8> {
        let mut vt = Vec::new();
        for &b in data {
            if self.escape.is_empty() && b != 0x1b {
                vt.push(b);
                continue;
            }
            if self.escape.len() >= MAX_APC && self.escape.starts_with(b"\x1b_G") {
                self.discard = true;
                self.transfer = None;
                let escaped = self.escape.last() == Some(&0x1b);
                self.escape.truncate(3);
                if escaped {
                    self.escape.push(0x1b);
                }
            }
            self.escape.push(b);
            match self.escape.as_slice() {
                b"\x1b" | b"\x1b_" | b"\x1b[" => continue,
                [0x1b, b'_', b'G', ..] => {
                    if !self.escape.ends_with(b"\x1b\\") {
                        continue;
                    }
                    if !self.discard {
                        let packet = std::mem::take(&mut self.escape);
                        if let Some(cmd) = self.command(&packet[3..packet.len() - 2]) {
                            self.submit(cmd);
                        }
                        self.escape = packet;
                    }
                    self.discard = false;
                    self.escape.clear();
                    continue;
                }
                [0x1b, b'[', ..] if self.escape.len() < 96 && !(0x40..=0x7e).contains(&b) => {
                    continue;
                }
                b"\x1b[?2026h" => self.pending = Some(Frame::default()),
                b"\x1b[?2026l" => {
                    if let Some(frame) = self.pending.take() {
                        for cmd in frame.commands {
                            self.apply(cmd);
                        }
                    }
                }
                [0x1b, b'[', args @ .., b'H'] => {
                    let mut parts = args.split(|&v| v == b';').map(|s| {
                        std::str::from_utf8(s)
                            .ok()
                            .and_then(|v| v.parse::<u16>().ok())
                            .unwrap_or(1)
                            .saturating_sub(1)
                    });
                    let y = parts.next().unwrap_or(0);
                    self.cursor = [parts.next().unwrap_or(0), y];
                }
                _ => {}
            }
            vt.extend_from_slice(&self.escape);
            self.escape.clear();
        }
        vt
    }

    fn command(&mut self, packet: &[u8]) -> Option<Command> {
        let mut parts = packet.splitn(2, |&b| b == b';');
        let control = std::str::from_utf8(parts.next()?).ok()?;
        if control.len() > 256 {
            return None;
        }
        let payload = parts.next().unwrap_or_default();
        let field = |key: &str| {
            control
                .split(',')
                .filter_map(|s| s.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        };
        let coord = |k| field(k).and_then(|v| v.parse::<u16>().ok()).unwrap_or(0);
        let id = field("i").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let number = field("p").and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        let layer = field("z").and_then(|v| v.parse::<i32>().ok()).unwrap_or(0);
        let previous = self.transfer.take();
        match field("a") {
            Some("t") | None => {
                // Never interpret terminal-provided paths, shared memory or file handles.
                let mut transfer = if field("a").is_none() {
                    previous?
                } else {
                    if field("t") != Some("d")
                        || field("f") != Some("24")
                        || field("o") != Some("z")
                        || id == 0
                    {
                        return None;
                    }
                    let [w, h] = [usize::from(coord("s")), usize::from(coord("v"))];
                    if w == 0 || h == 0 || w > MAX_TILE / 3 / h {
                        return None;
                    }
                    Transfer {
                        id,
                        size: [w, h],
                        data: Vec::new(),
                    }
                };
                if transfer.data.len() + payload.len() > 2 * MAX_TILE {
                    return None;
                }
                transfer.data.extend_from_slice(payload);
                if field("m") == Some("1") {
                    self.transfer = Some(transfer);
                    None
                } else {
                    transfer.finish()
                }
            }
            Some("p") if id != 0 => {
                self.order = self.order.wrapping_add(1);
                Some(Command::Place(
                    id,
                    number,
                    Placement {
                        cursor: self.cursor,
                        offset: [coord("X"), coord("Y")],
                        source: [coord("x"), coord("y"), coord("w"), coord("h")],
                        cells: [coord("c"), coord("r")],
                        layer,
                        order: self.order,
                    },
                ))
            }
            Some("d") => Some(Command::Delete(
                field("d")?.chars().next()?,
                id,
                number,
                layer,
            )),
            _ => None,
        }
    }

    fn submit(&mut self, cmd: Command) {
        if let Some(frame) = &mut self.pending {
            if let Command::Upload(_, tile) = &cmd {
                if frame.bytes + tile.bytes() > CACHE {
                    return;
                }
                frame.bytes += tile.bytes();
            }
            if frame.commands.len() < 4 * MAX_ITEMS {
                frame.commands.push(cmd);
            }
        } else {
            self.apply(cmd);
        }
    }

    fn apply(&mut self, cmd: Command) {
        match cmd {
            Command::Upload(id, tile) => {
                let old = self.tiles.get(&id).map_or(0, Tile::bytes);
                let bytes = self.bytes - old + tile.bytes();
                if bytes <= CACHE && (old != 0 || self.tiles.len() < MAX_ITEMS) {
                    self.tiles.insert(id, tile);
                    self.bytes = bytes;
                }
            }
            Command::Place(id, n, p) => {
                if self.tiles.contains_key(&id)
                    && (self.placements.len() < MAX_ITEMS || self.placements.contains_key(&(id, n)))
                {
                    self.placements.insert((id, n), p);
                }
            }
            Command::Delete('A', ..) => {
                self.tiles.clear();
                self.bytes = 0;
                self.placements.clear();
            }
            Command::Delete('a', ..) => self.placements.clear(),
            Command::Delete('i', id, n, _) if n != 0 => {
                self.placements.remove(&(id, n));
            }
            Command::Delete(op @ ('i' | 'I'), id, _, _) => {
                self.placements.retain(|&(image, _), _| image != id);
                if op == 'I'
                    && let Some(tile) = self.tiles.remove(&id)
                {
                    self.bytes -= tile.bytes();
                }
            }
            Command::Delete('z', _, _, z) => self.placements.retain(|_, p| p.layer != z),
            Command::Delete(..) => {}
        }
    }

    pub fn visible(&self) -> bool {
        !self.placements.is_empty()
    }

    pub fn paint(&mut self, painter: &Painter, rect: Rect, cell: (u16, u16), scale: f32) -> bool {
        if !self.visible() {
            return false;
        }
        let painter = painter.with_clip_rect(rect);

        let mut draws: Vec<_> = self.placements.iter().collect();
        draws.sort_unstable_by_key(|(_, p)| (p.layer, p.order));
        for (&(id, _), p) in draws {
            let Some(tile) = self.tiles.get_mut(&id) else {
                continue;
            };
            let [iw, ih] = tile.size;
            let [x, y, w, h] = p.source.map(usize::from);
            if x >= iw || y >= ih {
                continue;
            }
            let w = if w == 0 { iw - x } else { w.min(iw - x) };
            let h = if h == 0 { ih - y } else { h.min(ih - y) };
            let origin = rect.min
                + vec2(
                    f32::from(p.cursor[0]) * f32::from(cell.0) + f32::from(p.offset[0]),
                    f32::from(p.cursor[1]) * f32::from(cell.1) + f32::from(p.offset[1]),
                ) / scale;
            let extent = |cells: u16, unit: u16, pixels: usize| {
                if cells == 0 {
                    pixels as f32
                } else {
                    f32::from(cells) * f32::from(unit)
                }
            };
            let size = vec2(extent(p.cells[0], cell.0, w), extent(p.cells[1], cell.1, h)) / scale;
            if !rect.intersects(Rect::from_min_size(origin, size)) {
                continue;
            }
            tile.upload(&painter);
            let mut left = 0;
            for texture in &tile.textures {
                let tw = texture.size()[0];
                let lo = x.max(left);
                let hi = (x + w).min(left + tw);
                if lo < hi {
                    let uv = Rect::from_min_max(
                        pos2((lo - left) as f32 / tw as f32, y as f32 / ih as f32),
                        pos2((hi - left) as f32 / tw as f32, (y + h) as f32 / ih as f32),
                    );
                    let dest = Rect::from_min_size(
                        origin + vec2(size.x * (lo - x) as f32 / w as f32, 0.),
                        vec2(size.x * (hi - lo) as f32 / w as f32, size.y),
                    );
                    painter.image(texture.id(), dest, uv, egui::Color32::WHITE);
                }
                left += tw;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn upload(rgb: &[u8]) -> String {
        let mut zip = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
        zip.write_all(rgb).unwrap();
        let data = STANDARD.encode(zip.finish().unwrap());
        let (a, b) = data.split_at(4);
        format!("\x1b_Ga=t,f=24,o=z,t=d,q=2,i=7,s=2,v=2,m=1;{a}\x1b\\\x1b_Gm=0,q=2;{b}\x1b\\")
    }
    const PLACE: &str = "\x1b[2;3H\x1b_Ga=p,i=7,p=4,X=2,Y=3,C=1,q=2\x1b\\";
    #[test]
    fn fragmented_tiles_commit_atomically_and_leave_vt_and_handshake_intact() {
        let rgb = b"0123456789ab";
        let frame = format!("plain\x1b[?2026h{}{}", upload(rgb), PLACE);
        let mut g = Graphics::default();
        let text: Vec<_> = frame
            .as_bytes()
            .chunks(1)
            .flat_map(|part| g.feed(part))
            .collect();
        assert_eq!(text, b"plain\x1b[?2026h\x1b[2;3H");
        assert!(!g.visible());
        let end = b"\x1b[?2026l\x1b]777;cellix;1;ready;token\x1b\\";
        assert_eq!(g.feed(end), end);
        assert!(g.visible());
        assert_eq!(g.tiles[&7].rgb, rgb);
        let p = &g.placements[&(7, 4)];
        assert_eq!(p.cursor, [2, 1]);
        assert_eq!(p.offset, [2, 3]);
        g.feed(b"\x1b[?2026h\x1b_Ga=d,d=A,q=2\x1b\\");
        assert!(g.visible());
        g.feed(b"\x1b[?2026l");
        assert!(!g.visible());
        assert_eq!(g.bytes, 0);
    }
    #[test]
    fn paint_uses_physical_pixels_and_scroll_layer_crop_then_reuses_texture() {
        let mut g = Graphics::default();
        g.feed(upload(&[42; 12]).as_bytes());
        g.feed(PLACE.as_bytes());
        g.feed(b"\x1b[1;1H\x1b_Ga=p,i=7,p=100000,x=0,y=1,w=2,h=1,Y=5,z=1,C=1,q=2\x1b\\");
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(2.);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let rect = Rect::from_min_size(pos2(10., 20.), vec2(200., 120.));
            assert!(g.paint(
                ui.painter(),
                rect,
                (18, 36),
                ui.painter().pixels_per_point()
            ));
        });
        out.textures_delta.clear();
        let draws = out
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Mesh(mesh) => Some(mesh),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(draws.len(), 2);
        assert_eq!(draws[0].texture_id, draws[1].texture_id);
        assert_eq!(draws[0].vertices[0].pos, pos2(29., 39.5));
        assert_eq!(draws[1].vertices[0].pos, pos2(10., 22.5));
        assert_eq!(draws[1].vertices[0].uv, pos2(0., 0.5));
        g.feed(b"\x1b_Ga=d,d=z,z=1,q=2\x1b\\");
        assert_eq!(g.placements.len(), 1);
        g.feed(b"\x1b_Ga=d,d=i,i=7,p=4,q=2\x1b\\");
        assert!(!g.visible());
        g.feed(PLACE.as_bytes());
        assert!(g.visible());
        g.feed(b"\x1b_Ga=d,d=a,q=2\x1b\\");
        assert!(!g.visible());
        g.feed(PLACE.as_bytes());
        assert!(g.visible());
        g.feed(b"\x1b_Ga=d,d=I,i=7,q=2\x1b\\");
        assert!(!g.visible());
        assert!(g.tiles.is_empty());
    }
    #[test]
    fn rejects_external_transports_wrong_lengths_and_excessive_dimensions() {
        let mut g = Graphics::default();
        for bad in [
            upload(&[0; 11]),
            upload(&[0; 13]),
            upload(&[0; 12]).replace("s=2,v=2", "s=65535,v=65535"),
            upload(&[0; 12]).replace("t=d", "t=t"),
            upload(&[0; 12]).replace("t=d", "t=s"),
        ] {
            g.feed(bad.as_bytes());
            g.feed(PLACE.as_bytes());
            assert!(!g.visible());
            assert!(g.tiles.is_empty());
        }
        let oversized = format!("\x1b_G{}\x1b\\after", "a".repeat(MAX_APC - 4));
        assert_eq!(g.feed(oversized.as_bytes()), b"after");
    }
}
