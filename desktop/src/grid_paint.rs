//! Cellix's grid, drawn by Desktop itself (#79). The server sends a workspace's grid as frames
//! (`cellix_wire`); this draws it as the terminal's pixel tier does, with the same rasterizer
//! and fonts the server measured with: each row is cut into its bands (`Grid::spans`), each
//! band is a texture keyed by what it shows (`band_key`), and a row is rasterized only when
//! one of its bands is new. A row that scrolls, or a caret that blinks back, finds its tiles
//! already made.
//!
//! Textures are made at the window's own device pixels, one texture pixel to one screen
//! pixel at any scale: Retina, 1x and fractional scales alike, with nothing resampled. The
//! grid's top left is put on a whole device pixel.
//!
//! Desktop's pane is rarely a whole number of rows tall. What's left under the last row
//! (`under`) is Cellix's: the rows at the foot stand evenly in it, as the pixel backend stands
//! them in a terminal's padding (`stood_apart` in `cellix-term`), and the last row's tile runs
//! down to the end of it in that row's own colours.

use crate::native::{Native, Plan};
use std::collections::HashMap;

use cellix_render::{Grid, Image, SoftwareRasterizer, band_key_before};
use egui::{Color32, ColorImage, Painter, Pos2, Rect, TextureHandle, TextureOptions, pos2, vec2};

/// Texture memory the tiles may hold before the least recently drawn go, as `graphics.rs`.
const CACHE: usize = 96 * 1024 * 1024;

/// A cell's size in device pixels: a column's width, a row's height, and the line words,
/// icons and controls take their size from (shorter than the row under Settings' Row height).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellPixels {
    pub width: usize,
    pub row: usize,
    pub line: usize,
}

impl CellPixels {
    pub fn new(width: usize, row: usize, line: usize) -> Self {
        Self {
            width: width.max(1),
            row: row.max(1),
            line: line.clamp(1, row.max(1)),
        }
    }
}

/// What a tile shows: its band, and how it stands at the foot, which a row elsewhere doesn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct TileKey {
    band: u64,
    /// Pixels of the row's own ground over its picture.
    lead: usize,
    /// The tile's whole height.
    height: usize,
}

struct Tile {
    width: usize,
    height: usize,
    /// The pixels until they're uploaded.
    rgb: Vec<u8>,
    /// Its textures, each with the pixel it starts at: a tile wider than the GPU takes is cut.
    textures: Vec<(usize, usize, TextureHandle)>,
    /// The frame it was last drawn in.
    used: u64,
}

impl Tile {
    fn bytes(&self) -> usize {
        self.width * self.height * 4
    }

    fn upload(&mut self, painter: &Painter, side: usize) {
        if self.rgb.is_empty() {
            return;
        }
        // Taller than a texture may be: never, for a row, but never drawn wrongly either.
        if self.height > side {
            self.rgb = Vec::new();
            return;
        }
        let (w, h) = (self.width, self.height);
        for left in (0..w).step_by(side) {
            let width = (w - left).min(side);
            let image = if width == w {
                ColorImage::from_rgb([w, h], &self.rgb)
            } else {
                let mut part = Vec::with_capacity(width * h * 3);
                for line in self.rgb.chunks_exact(w * 3) {
                    part.extend_from_slice(&line[left * 3..(left + width) * 3]);
                }
                ColorImage::from_rgb([width, h], &part)
            };
            let texture = painter
                .ctx()
                .load_texture("Cellix band", image, TextureOptions::NEAREST);
            self.textures.push((left, width, texture));
        }
        self.rgb = Vec::new();
    }
}

/// The row, with its fraction, drawn `y` device pixels down a grid of `rows` rows `row`
/// pixels tall, `foot` at its foot standing in `under` pixels under the last: the rows at
/// the foot stand below their own places, so the row drawn at a height isn't always the one
/// that begins there. Between two pictures a press is on the nearer. As Cellix's terminal
/// client counts a press in Desktop's pixels (`on_the_foot`).
pub fn row_at(rows: u16, foot: u16, under: usize, row: usize, y: f32) -> f32 {
    let row = row.max(1);
    let last = f32::from(rows.max(1)) - 0.01;
    let plain = (y / row as f32).clamp(0., last);
    if under == 0 || rows == 0 {
        return plain;
    }
    let drops = stood_apart(under, foot.clamp(1, rows));
    let first = rows - drops.len() as u16;
    if y < (first as usize * row) as f32 {
        return plain;
    }
    // Each foot row's picture: where it starts and ends.
    let pictures: Vec<(f32, f32)> = drops
        .iter()
        .enumerate()
        .map(|(at, drop)| {
            let top = ((first as usize + at) * row + drop) as f32;
            (top, top + row as f32)
        })
        .collect();
    let on = pictures
        .iter()
        .enumerate()
        .position(|(at, (_, end))| {
            let half = pictures
                .get(at + 1)
                .map_or(f32::INFINITY, |(next, _)| (next - end) / 2.);
            y < end + half
        })
        .unwrap_or(pictures.len() - 1);
    let (top, _) = pictures[on];
    f32::from(first + on as u16) + ((y - top) / row as f32).clamp(0., 0.99)
}

/// Where a tile goes, in device pixels from the grid's top left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    key: TileKey,
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

/// How far below its own place each of `rows` rows at the foot stands, the last of them last,
/// with `band` pixels to share out under them: as much over the first as between each two and
/// under the last. As `cellix-term`'s pixel backend has it.
fn stood_apart(band: usize, rows: u16) -> Vec<usize> {
    let parts = rows as usize + 1;
    (1..parts).map(|row| band * row / parts).collect()
}

/// How far below their own places the row over `y` and `y` itself stand, in a grid of `rows`
/// rows with `foot` at its foot and `under` pixels under its last row.
pub(crate) fn stand(rows: u16, foot: u16, under: usize, y: u16) -> (usize, usize) {
    if under == 0 || rows == 0 {
        return (0, 0);
    }
    let drops = stood_apart(under, foot.clamp(1, rows));
    let first = rows - drops.len() as u16;
    if y < first || y >= rows {
        return (0, 0);
    }
    let at = (y - first) as usize;
    (at.checked_sub(1).map_or(0, |over| drops[over]), drops[at])
}

/// The band of `image` between two pixel columns, with `lead` lines of `ground` over it and
/// as many under it as make it `height` tall.
fn band_image(
    image: &Image,
    (left, right): (usize, usize),
    ground: &[u8],
    lead: usize,
    height: usize,
) -> Vec<u8> {
    let width = right - left;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for _ in 0..lead {
        rgb.extend_from_slice(ground);
    }
    for line in image.rgb.chunks_exact(image.width * 3) {
        rgb.extend_from_slice(&line[left * 3..right * 3]);
    }
    for _ in lead + image.height..height {
        rgb.extend_from_slice(ground);
    }
    rgb
}

/// Draws grids at one cell size, keeping a texture for each band it has drawn.
pub struct GridPaint {
    cell: CellPixels,
    family: String,
    rasterizer: Option<SoftwareRasterizer>,
    native: Native,
    pub motion: bool,
    pub interactive: bool,
    tiles: HashMap<TileKey, Tile>,
    bytes: usize,
    frame: u64,
    /// Rows rasterized so far: what a frame cost.
    rasterized: usize,
}

impl GridPaint {
    pub fn new(cell: CellPixels) -> Self {
        Self {
            cell,
            family: cellix_render::typeface::DEFAULT_FAMILY.into(),
            rasterizer: None,
            native: Native::default(),
            motion: true,
            interactive: true,
            tiles: HashMap::new(),
            bytes: 0,
            frame: 0,
            rasterized: 0,
        }
    }

    #[cfg(test)]
    pub fn cell(&self) -> CellPixels {
        self.cell
    }

    /// Draws at another cell size from now on: every tile is made again.
    pub fn set_cell(&mut self, cell: CellPixels) {
        if cell != self.cell {
            let family = std::mem::take(&mut self.family);
            *self = Self::new(cell);
            self.family = family;
        }
    }

    pub fn set_family(&mut self, family: &str) {
        if self.family != family {
            *self = Self::new(self.cell);
            self.family = family.to_string();
        }
    }

    /// Rows rasterized since this was made.
    #[cfg(test)]
    pub fn rasterized(&self) -> usize {
        self.rasterized
    }

    /// Tiles held.
    #[cfg(test)]
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    fn rasterizer(&mut self) -> Option<&mut SoftwareRasterizer> {
        if self.rasterizer.is_none() {
            let CellPixels { width, row, line } = self.cell;
            self.rasterizer = SoftwareRasterizer::for_family(width, row, &self.family)
                .map(|rasterizer| rasterizer.with_type_row(line));
        }
        self.rasterizer.as_mut()
    }

    /// Makes the tiles `grid` needs that aren't held, and says where each goes, with `under`
    /// pixels under its last row for the foot to stand in.
    #[cfg(test)]
    pub fn lay_out(&mut self, grid: &Grid, under: usize) -> Vec<Placed> {
        self.layout_under(grid, under, &Plan::default())
    }
    fn layout_under(&mut self, grid: &Grid, under: usize, plan: &Plan) -> Vec<Placed> {
        self.frame += 1;
        let CellPixels { width: cw, row, .. } = self.cell;
        let rows = grid.height();
        let mut placed = Vec::new();
        for y in 0..rows {
            let (above, drop) = stand(rows, grid.foot, under, y);
            let lead = drop - above;
            let height = if y + 1 == rows {
                row + under - above
            } else {
                row + lead
            };
            let top = y as usize * row + above;
            let spans = grid.spans(y);
            let cut = plan.cut(y);
            let keys: Vec<TileKey> = spans
                .iter()
                .map(|span| TileKey {
                    band: band_key_before(grid, y, *span, cut),
                    lead,
                    height,
                })
                .collect();
            if keys.iter().any(|key| !self.tiles.contains_key(key)) {
                self.make(grid, y, &spans, &keys, cut);
            }
            for (&(from, to), key) in spans.iter().zip(&keys) {
                if let Some(tile) = self.tiles.get_mut(key) {
                    tile.used = self.frame;
                }
                placed.push(Placed {
                    key: *key,
                    x: from as usize * cw,
                    y: top,
                    width: (to - from) as usize * cw,
                    height,
                });
            }
        }
        self.evict();
        placed
    }

    /// Rasterizes row `y` and keeps the bands of it that aren't held.
    fn make(
        &mut self,
        grid: &Grid,
        y: u16,
        spans: &[(u16, u16)],
        keys: &[TileKey],
        cut: Option<usize>,
    ) {
        let cw = self.cell.width;
        let Some(rasterizer) = self.rasterizer() else {
            return;
        };
        let image = rasterizer.row_before(grid, y, cut);
        self.rasterized += 1;
        let cells = grid.row(y);
        for (&(from, to), key) in spans.iter().zip(keys) {
            if self.tiles.contains_key(key) {
                continue;
            }
            let (left, right) = (from as usize * cw, (to as usize * cw).min(image.width));
            if right <= left {
                continue;
            }
            // The row's own ground, column by column, for what it stands in at the foot.
            let mut ground = Vec::with_capacity((right - left) * 3);
            for cell in &cells[from as usize..to as usize] {
                let bg = cell.style.bg;
                for _ in 0..cw {
                    ground.extend_from_slice(&[bg.0, bg.1, bg.2]);
                }
            }
            ground.truncate((right - left) * 3);
            let rgb = band_image(&image, (left, right), &ground, key.lead, key.height);
            let tile = Tile {
                width: right - left,
                height: key.height,
                rgb,
                textures: Vec::new(),
                used: self.frame,
            };
            self.bytes += tile.bytes();
            self.tiles.insert(*key, tile);
        }
    }

    /// Lets go of the tiles drawn longest ago, past the budget; never one this frame drew.
    fn evict(&mut self) {
        if self.bytes <= CACHE {
            return;
        }
        let mut old: Vec<(u64, TileKey)> = self
            .tiles
            .iter()
            .filter(|(_, tile)| tile.used < self.frame)
            .map(|(key, tile)| (tile.used, *key))
            .collect();
        old.sort_unstable_by_key(|(used, _)| *used);
        for (_, key) in old {
            if self.bytes <= CACHE {
                break;
            }
            if let Some(tile) = self.tiles.remove(&key) {
                self.bytes -= tile.bytes();
            }
        }
    }

    /// Draws `grid` with its top left at `origin`, moved onto a whole device pixel, and
    /// `under` device pixels under its last row. Returns the rect it covers, in points.
    pub fn paint(&mut self, painter: &Painter, origin: Pos2, grid: &Grid, under: usize) -> Rect {
        let side = painter.ctx().input(|i| i.max_texture_side).max(1);
        self.paint_with_limit(painter, origin, grid, under, side)
    }

    fn paint_with_limit(
        &mut self,
        painter: &Painter,
        origin: Pos2,
        grid: &Grid,
        under: usize,
        side: usize,
    ) -> Rect {
        let ppp = painter.pixels_per_point();
        let origin = pos2(
            (origin.x * ppp).round() / ppp,
            (origin.y * ppp).round() / ppp,
        );
        let plan = self.native.plan(
            painter,
            grid,
            self.cell,
            (origin, under),
            self.motion,
            self.interactive,
        );
        let placed = self.layout_under(grid, under, &plan);
        let whole = vec2(
            (grid.width() as usize * self.cell.width) as f32,
            (grid.height() as usize * self.cell.row + under) as f32,
        ) / ppp;
        let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
        for at in placed {
            let Some(tile) = self.tiles.get_mut(&at.key) else {
                continue;
            };
            tile.upload(painter, side);
            for (left, width, texture) in &tile.textures {
                let min = origin + vec2((at.x + left) as f32, at.y as f32) / ppp;
                let size = vec2(*width as f32, at.height as f32) / ppp;
                painter.image(
                    texture.id(),
                    Rect::from_min_size(min, size),
                    uv,
                    Color32::WHITE,
                );
            }
        }
        let bounds = Rect::from_min_size(origin, whole);
        if let Some(raster) = self.rasterizer.as_mut() {
            self.native
                .paint(&painter.with_clip_rect(bounds), grid, raster, plan, side);
        }
        bounds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{GridParts, Rasterizer, Rgb, Style};
    use egui::epaint::{ImageData, Primitive, TextureId};
    use std::sync::Arc;

    /// The cell `harness/x snapshot` draws at: a Retina terminal's.
    const SNAPSHOT: CellPixels = CellPixels {
        width: 17,
        row: 37,
        line: 37,
    };

    /// A grid `harness/x snapshot` drew, as `CELLIX_GRID_OUT` writes it. Made again with
    /// `CELLIX_GRID_OUT=desktop/src/grid_paint/<name>.grid harness/x snapshot <workspace>
    /// <out.png> <view> 90 26` when the grid's shape changes (a major version of the wire).
    fn fixture(name: &str) -> Grid {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/grid_paint")
            .join(format!("{name}.grid"));
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        let parts: GridParts = cellix_wire::decode(&cellix_wire::inflate(&bytes).unwrap())
            .unwrap_or_else(|e| panic!("{path:?} holds no grid: {e}"));
        Grid::from_parts(parts)
    }

    /// The picture `harness/x snapshot` makes of `grid`: its rows rasterized one under
    /// another at `cell`, as RGB.
    fn snapshot(grid: &Grid, cell: CellPixels) -> (usize, usize, Vec<u8>) {
        let mut rasterizer = SoftwareRasterizer::new(cell.width, cell.row)
            .unwrap()
            .with_type_row(cell.line);
        let mut rgb = Vec::new();
        for y in 0..grid.height() {
            rgb.extend(rasterizer.row(grid, y).rgb);
        }
        let width = grid.width() as usize * cell.width;
        (width, rgb.len() / 3 / width, rgb)
    }

    /// What reaches the screen when `paint` draws `grid` at `origin` (points) at `scale`
    /// device pixels a point: egui's own output tessellated, and each textured quad blended
    /// onto the device pixels it covers. Every quad must stand on whole pixels and show its
    /// texture one pixel to one, or this fails. Returns the screen's RGB and the grid's rect in
    /// device pixels.
    fn screen(
        paint: &mut GridPaint,
        grid: &Grid,
        scale: f32,
        origin: Pos2,
        under: usize,
        side: Option<usize>,
    ) -> (usize, usize, Vec<u8>, [usize; 4]) {
        let (width, height, rgb, rect, _) = render_screen(scale, |ui| {
            // A 500 px limit for the bands alone. egui needs at least 1024
            // for its own font atlas, even though no native text is drawn.
            match side {
                Some(side) => paint.paint_with_limit(ui.painter(), origin, grid, under, side),
                None => paint.paint(ui.painter(), origin, grid, under),
            }
        });
        (width, height, rgb, rect)
    }

    /// As `screen`, and beside the RGB a byte for each of its channels, 1 where a partly
    /// clear texel was blended onto it.
    fn render_screen(
        scale: f32,
        mut draw: impl FnMut(&mut egui::Ui) -> Rect,
    ) -> (usize, usize, Vec<u8>, [usize; 4], Vec<u8>) {
        let ctx = egui::Context::default();
        ctx.set_pixels_per_point(scale);
        let mut textures: HashMap<TextureId, Arc<ColorImage>> = HashMap::new();
        let mut out = None;
        // Twice: the second frame draws from the textures the first made.
        for _ in 0..2 {
            let mut drawn = Rect::NOTHING;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600., 1000.))),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                drawn = draw(ui);
            });
            for (id, deltas) in &output.textures_delta.set {
                for delta in deltas {
                    // Bands are set whole; egui's own font atlas may be patched, and no
                    // text is drawn here.
                    if *id != TextureId::default()
                        && let (ImageData::Color(image), None) = (&delta.image, delta.pos)
                    {
                        textures.insert(*id, image.clone());
                    }
                }
            }
            output.textures_delta.clear();
            out = Some((output.shapes, output.pixels_per_point, drawn));
        }
        let (shapes, ppp, drawn) = out.unwrap();
        assert_eq!(ppp, scale);
        let width = (1600. * scale) as usize;
        let height = (1000. * scale) as usize;
        let mut rgb = vec![0u8; width * height * 3];
        let mut blended = vec![0u8; width * height * 3];
        let whole = |v: f32, what: &str| {
            assert!(
                (v - v.round()).abs() < 0.01,
                "{what} at {v} is between device pixels"
            );
            v.round() as usize
        };
        for clipped in ctx.tessellate(shapes, ppp) {
            let Primitive::Mesh(mesh) = clipped.primitive else {
                continue;
            };
            let Some(texture) = textures.get(&mesh.texture_id) else {
                continue;
            };
            for quad in mesh.indices.chunks(6) {
                let corners: Vec<_> = quad.iter().map(|i| mesh.vertices[*i as usize]).collect();
                let min = corners
                    .iter()
                    .fold(Pos2::new(f32::MAX, f32::MAX), |m, v| m.min(v.pos));
                let max = corners
                    .iter()
                    .fold(Pos2::new(f32::MIN, f32::MIN), |m, v| m.max(v.pos));
                let uv_min = corners
                    .iter()
                    .fold(Pos2::new(f32::MAX, f32::MAX), |m, v| m.min(v.uv));
                let uv_max = corners
                    .iter()
                    .fold(Pos2::new(f32::MIN, f32::MIN), |m, v| m.max(v.uv));
                let [tw, th] = texture.size;
                let (x0, y0) = (
                    whole(min.x * ppp, "a band's left"),
                    whole(min.y * ppp, "a band's top"),
                );
                let (x1, y1) = (
                    whole(max.x * ppp, "a band's right"),
                    whole(max.y * ppp, "a band's foot"),
                );
                let (u0, v0) = (
                    whole(uv_min.x * tw as f32, "u"),
                    whole(uv_min.y * th as f32, "v"),
                );
                let (u1, v1) = (
                    whole(uv_max.x * tw as f32, "u"),
                    whole(uv_max.y * th as f32, "v"),
                );
                assert_eq!(
                    (x1 - x0, y1 - y0),
                    (u1 - u0, v1 - v0),
                    "a texture pixel to a screen pixel"
                );
                for y in 0..y1 - y0 {
                    for x in 0..x1 - x0 {
                        let c = texture.pixels[(v0 + y) * tw + u0 + x];
                        let at = ((y0 + y) * width + x0 + x) * 3;
                        // Over what's under it, as the GPU blends egui's premultiplied
                        // colour: a native row's ink is clear between its letters.
                        let under = 255 - u16::from(c.a());
                        for (dst, src) in rgb[at..at + 3].iter_mut().zip([c.r(), c.g(), c.b()]) {
                            let below = (u16::from(*dst) * under + 127) / 255;
                            *dst = (u16::from(src) + below).min(255) as u8;
                        }
                        blended[at..at + 3].fill(u8::from(under != 0 && under != 255));
                    }
                }
            }
        }
        let rect = [
            whole(drawn.min.x * ppp, "the grid's left"),
            whole(drawn.min.y * ppp, "the grid's top"),
            whole(drawn.width() * ppp, "the grid's width"),
            whole(drawn.height() * ppp, "the grid's height"),
        ];
        (width, height, rgb, rect, blended)
    }

    /// The part of a screen a rect covers.
    fn crop((width, rgb): (usize, &[u8]), [x, y, w, h]: [usize; 4]) -> Vec<u8> {
        let mut out = Vec::with_capacity(w * h * 3);
        for line in y..y + h {
            out.extend_from_slice(&rgb[(line * width + x) * 3..(line * width + x + w) * 3]);
        }
        out
    }

    fn assert_same_pixels(what: &str, width: usize, drawn: &[u8], want: &[u8]) {
        assert_same_blended(what, width, drawn, want, &vec![0; drawn.len()]);
    }

    /// As `assert_same_pixels`, but a channel `blended` marks may be 1 off: ink stored with
    /// its own 8-bit alpha and blended back onto its ground (a row with native shapes) rounds
    /// once more than the rasterizer drawing it there, on the GPU as here.
    fn assert_same_blended(what: &str, width: usize, drawn: &[u8], want: &[u8], blended: &[u8]) {
        assert_eq!(drawn.len(), want.len(), "{what}: the pictures' sizes");
        let off = |i: usize| {
            let by = drawn[i].abs_diff(want[i]);
            by > 1 || (by == 1 && blended[i] == 0)
        };
        if let Some(at) = (0..drawn.len()).find(|i| off(*i)) {
            let (x, y) = (at / 3 % width, at / 3 / width);
            panic!("{what}: Desktop's pixels differ from the snapshot's first at ({x}, {y})");
        }
    }

    /// A real child, a real file and the actual meshes of the directly drawn
    /// pane. Compare every pixel of the editor row including its text.
    #[test]
    #[cfg(unix)]
    #[cfg_attr(not(feature = "cli-smoke"), ignore = "needs the built CLI")]
    fn desktop_draws_the_grid_the_server_sent() {
        #[cfg(feature = "cli-smoke")]
        check_workspace_pixels(None);
    }

    /// The server has a different font, size and theme. The optional helper
    /// starts the same fixture over SSH on a host without Menlo.
    #[test]
    #[cfg_attr(
        not(all(feature = "cli-smoke", target_os = "macos")),
        ignore = "needs the built CLI and Menlo"
    )]
    fn desktop_rasterizes_code_with_its_own_font() {
        #[cfg(all(feature = "cli-smoke", target_os = "macos"))]
        check_workspace_pixels(Some("Menlo"));
    }

    #[cfg(all(unix, feature = "cli-smoke"))]
    fn check_workspace_pixels(family: Option<&str>) {
        use crate::{cellix_view::CellixView, wire_link::Link};
        use cellix_wire::{ClientMsg, WireCommand};
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("orchard");
        std::fs::create_dir(&folder).unwrap();
        let _served = crate::tests::Served::new(&crate::tests::repo_cli(), &[&folder])
            .env("HOME", dir.path())
            .env("XDG_CACHE_HOME", dir.path());
        let words = "Gather 27 baskets by noon";
        std::fs::write(folder.join("shipment.txt"), words).unwrap();
        let mut command = std::process::Command::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../target/debug/cellix"),
        );
        command
            .args(["attach", "--stdio", "--theme", "dark"])
            .arg(&folder)
            .env("HOME", dir.path())
            .env("XDG_CACHE_HOME", dir.path());
        if family.is_some() {
            let config = dir.path().join(".config/cellix");
            std::fs::create_dir_all(&config).unwrap();
            std::fs::write(config.join("settings.json"),
                    r#"{"theme":"light","font_family":"Missing Mono","font_size":32,"interface_size":200}"#).unwrap();
            if let Some(helper) = std::env::var_os("CELLIX_TEST_FONT_SSH") {
                command = std::process::Command::new(helper);
                command.arg(words);
            }
        }
        let mut view = CellixView::new(Some("dark".into()), family.is_some());
        // The window has VS Code on the Mac. The workspace account has
        // neither its files nor its bindings.
        let local = dir.path().join("client");
        let code = local.join("Library/Application Support/Code/User");
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(
            code.join("keybindings.json"),
            r#"[{"key":"cmd+shift+8","command":"workbench.action.openSettings"}]"#,
        )
        .unwrap();
        let profile = local.join("desktop.json");
        let mut library = cellix_desktop::Library::open(&profile, Some(&local)).unwrap();
        view.set_keyboard(&library.keyboard);
        if let Some(family) = family {
            let font = cellix_render::CodeFont::new(Some(family), Some(18));
            assert_eq!(font.resolved(), family);
            view.configure(
                &cellix_desktop::Appearance {
                    font,
                    interface_size: 110,
                    ..Default::default()
                },
                cellix_desktop::Theme::Dark,
            );
        }
        let ctx = egui::Context::default();
        let outer = Rect::from_min_size(Pos2::ZERO, vec2(1050., 640.));
        let base = vec2(8., 18.);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            view.arrange(ui, outer, base);
        });
        out.textures_delta.clear();
        let started = Instant::now();
        let link = Link::spawn(command, 1, view.options(false), view.waker()).unwrap();
        view.connect(link, None);
        let until = Instant::now() + Duration::from_secs(20);
        let mut opened = false;
        let row = loop {
            let heard = view.poll(&ctx);
            assert!(
                Instant::now() < until,
                "missing editor row, last events {heard:?}"
            );
            if !view.stale() && !opened {
                eprintln!("first frame after {:?}", started.elapsed());
                view.focus(false);
                assert!(view.send(&ClientMsg::Command(WireCommand::OpenFile(
                    "shipment.txt".into()
                ))));
                opened = true;
            }
            let mut out = ctx.run_ui(Default::default(), |ui| {
                view.arrange(ui, outer, base);
            });
            out.textures_delta.clear();
            let layout = view.layout().unwrap();
            if let Some(grid) = view.grid()
                && (grid.width(), grid.height()) == (layout.cols, layout.rows)
                && let Some(y) = (0..grid.height()).find(|y| grid.row_text(*y).contains(words))
            {
                break y;
            }
            std::thread::sleep(Duration::from_millis(10));
        };
        let layout = view.layout().unwrap();
        let cell = layout.cell;
        let (width, _, want) = snapshot(view.grid().unwrap(), cell);
        let (stride, _, drawn, rect, blended) = render_screen(1., |ui| {
            view.show(ui, outer, base);
            Rect::from_min_size(
                layout.origin,
                vec2(width as f32, (cell.row * layout.rows as usize) as f32),
            )
        });
        let top = row as usize * cell.row;
        let got = crop((stride, &drawn), [rect[0], rect[1] + top, width, cell.row]);
        // Where a row has native shapes, its ink is blended onto it.
        let blended = crop(
            (stride, &blended),
            [rect[0], rect[1] + top, width, cell.row],
        );
        let expected = &want[top * width * 3..(top + cell.row) * width * 3];
        assert!(
            expected
                .as_chunks::<3>()
                .0
                .iter()
                .any(|p| p != &expected[..3])
        );
        if let Some(family) = family {
            assert_eq!(cell.width, 12);
            let mut raster = SoftwareRasterizer::for_family(cell.width, cell.row, family)
                .unwrap()
                .with_type_row(cell.line);
            let client = raster.row(view.grid().unwrap(), row);
            assert_ne!(client.rgb.as_slice(), expected, "client face had no effect");
            assert_same_blended(words, width, &got, &client.rgb, &blended);
            let ground = view.grid().unwrap().cell(0, row).style.bg;
            assert!(ground.0 < 128, "the client's dark theme was lost");
            // Settings covers the editor. Without showing the view again
            // the new size still has to make the round trip to the host.
            view.configure(&Default::default(), cellix_desktop::Theme::Light);
            let next = view.layout().unwrap();
            assert!(next.cols > layout.cols && next.rows > layout.rows);
            while !view.grid().is_some_and(|g| {
                g.width() == next.cols && g.height() == next.rows && g.cell(0, 0).style.bg.0 > 128
            }) {
                let heard = view.poll(&ctx);
                assert!(
                    Instant::now() < until,
                    "hidden workspace not resized: {heard:?}"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            view.focus(true);
            assert!(view.send(&ClientMsg::Command(WireCommand::Run(
                "Preferences: Import VS Code Settings and Keybindings".into()
            ))));
            while library.keyboard.vscode_imported != Some(true) {
                let heard = view.poll(&ctx);
                view.update_keyboard(&mut library);
                assert!(
                    Instant::now() < until,
                    "local import {heard:?} {:?}",
                    view.grid().map(|g| g.text())
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            library.save(&profile).unwrap();
            let saved = cellix_desktop::Library::open(&profile, Some(&local)).unwrap();
            assert_eq!(
                saved.keyboard.keybindings["Preferences: Open Settings"],
                ["Ctrl+Shift+8"]
            );
            assert!(saved.keyboard.mac);
            // Settings put away, the view is shown again: keys reach only a view the person
            // sees, and the first update it comes back in drops what came with it (Codex's
            // final recheck, 3).
            let mut out = ctx.run_ui(Default::default(), |ui| view.show(ui, outer, base));
            out.textures_delta.clear();
            view.poll(&ctx);
            view.events(
                &[egui::Event::Key {
                    key: egui::Key::Num8,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers {
                        mac_cmd: true,
                        command: true,
                        shift: true,
                        ..Default::default()
                    },
                }],
                true,
                true,
                (false, egui::Modifiers::NONE),
            );
            while !view
                .grid()
                .is_some_and(|g| g.text().contains("This window"))
            {
                let heard = view.poll(&ctx);
                assert!(
                    Instant::now() < until,
                    "Mac shortcut {heard:?} {:?}",
                    view.grid().map(|g| g.text())
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            // The local gear opens the requested scope even if another is already open.
            use cellix_wire::SettingsScope;
            for (scope, word) in [
                (SettingsScope::Workspace, "Side pane"),
                (SettingsScope::Machine, "rust-analyzer"),
                (SettingsScope::Window, "Desktop Settings"),
            ] {
                assert!(view.send(&ClientMsg::Command(WireCommand::OpenSettings(scope))));
                while !view.grid().is_some_and(|g| g.text().contains(word) ||
                    g.paint.iter().any(|paint| matches!(paint, cellix_render::Paint::Text {text, ..} if text == word))) {
                    let heard = view.poll(&ctx);
                    assert!(Instant::now() < until, "missing {scope:?} {word} {heard:?} {:?}", view.grid().map(|g|g.text()));
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
        } else {
            assert_same_blended(words, width, &got, expected, &blended);
        }
    }

    /// Risk 4 of the server plan: what Desktop draws of a grid is what `harness/x snapshot`
    /// draws of it, pixel for pixel, at Retina, at 1x and at fractional scales, from an
    /// origin between pixels, through egui's own textures and tessellation. A code file
    /// (syntax colours, the Explorer's icons, an emoji) and a typeset page (mostly paint).
    /// `CELLIX_GRID_PNG=<scene>:<png>,…` also holds a scene against the PNG the snapshot
    /// wrote beside its grid.
    #[test]
    fn desktop_draws_a_grid_as_the_snapshot_does_at_every_scale() {
        for name in ["code", "page"] {
            let grid = fixture(name);
            let (width, height, want) = snapshot(&grid, SNAPSHOT);
            let asked = std::env::var("CELLIX_GRID_PNG").unwrap_or_default();
            let prefix = format!("{name}:");
            for png in asked.split(',').filter_map(|one| one.strip_prefix(&prefix)) {
                let decoder =
                    png::Decoder::new(std::io::BufReader::new(std::fs::File::open(png).unwrap()));
                let mut reader = decoder.read_info().unwrap();
                let mut buf = vec![0; reader.output_buffer_size().unwrap()];
                let info = reader.next_frame(&mut buf).unwrap();
                assert_eq!((info.width as usize, info.height as usize), (width, height));
                assert_same_pixels(png, width, &buf[..info.buffer_size()], &want);
            }
            for (scale, origin) in [
                (2.0, pos2(12., 30.)),
                (1.0, pos2(5., 7.)),
                (1.5, pos2(10.3, 7.7)),
                (2.25, pos2(3.1, 0.6)),
            ] {
                let mut paint = GridPaint::new(SNAPSHOT);
                let (screen_width, _, rgb, rect) =
                    screen(&mut paint, &grid, scale, origin, 0, None);
                assert_eq!((rect[2], rect[3]), (width, height), "{name} at {scale}x");
                let drawn = crop((screen_width, &rgb), rect);
                assert_same_pixels(&format!("{name} at {scale}x"), width, &drawn, &want);
            }
        }
    }

    /// A grid drawn again unchanged rasterizes nothing, and a change on one row rasterizes
    /// that row alone; a row that scrolls keeps its tiles.
    #[test]
    fn only_rows_that_changed_are_rasterized_again() {
        let style = Style::default();
        let mut grid = Grid::new(30, 12, style);
        for y in 0..12 {
            grid.put_str(0, y, &format!("line {y} of the file"), style, 30);
        }
        let mut paint = GridPaint::new(SNAPSHOT);
        paint.lay_out(&grid, 0);
        assert_eq!(paint.cell(), SNAPSHOT);
        assert_eq!(paint.tile_count(), 12);
        assert_eq!(paint.rasterized(), 12);
        paint.lay_out(&grid, 0);
        assert_eq!(paint.rasterized(), 12, "nothing changed");
        grid.put_str(3, 5, "Z", style, 30);
        paint.lay_out(&grid, 0);
        assert_eq!(paint.rasterized(), 13, "one row changed");
        // Rows moved up stand where others did and show what they showed before: only the
        // row that came into view at the bottom of the area is new. The last row is the
        // status bar, a band of its own, outside the area.
        grid.scroll_rows(0, 10, 1);
        grid.put_str(0, 10, "a new line", style, 30);
        paint.lay_out(&grid, 0);
        assert_eq!(paint.rasterized(), 14, "only the row that came into view");
        paint.set_cell(SNAPSHOT);
        paint.lay_out(&grid, 0);
        assert_eq!(paint.rasterized(), 14);
        paint.set_cell(CellPixels::new(9, 20, 18));
        assert_eq!(paint.tile_count(), 0, "no resampling after a scale change");
        let placed = paint.lay_out(&grid, 0);
        assert_eq!(placed[0].width, 30 * 9);
        assert_eq!(placed[0].height, 20);
    }

    /// Under the last row Desktop's pane leaves what whole rows don't fill. The rows at the
    /// foot stand evenly in it, the last row's tile runs to its end, and nothing between
    /// them is left undrawn: two rows at the foot with 30 px under stand 10 and 20 px down.
    #[test]
    fn the_foot_stands_evenly_in_what_is_under_the_last_row() {
        let cell = CellPixels::new(8, 20, 16);
        let ground = Rgb(40, 40, 40);
        let bar = Rgb(10, 90, 200);
        let mut grid = Grid::new(
            10,
            6,
            Style {
                bg: ground,
                ..Style::default()
            },
        );
        for y in 4..6 {
            for x in 0..10 {
                grid.put_str(
                    x,
                    y,
                    " ",
                    Style {
                        bg: bar,
                        ..Style::default()
                    },
                    10,
                );
            }
        }
        grid.foot = 2;
        let mut paint = GridPaint::new(cell);
        let placed = paint.lay_out(&grid, 30);
        let tops: Vec<(usize, usize)> = placed.iter().map(|p| (p.y, p.height)).collect();
        assert_eq!(
            tops,
            [(0, 20), (20, 20), (40, 20), (60, 20), (80, 30), (110, 40)]
        );
        let (width, _, rgb, rect) = screen(&mut paint, &grid, 2.0, pos2(4., 4.), 30, None);
        assert_eq!((rect[2], rect[3]), (80, 150));
        let drawn = crop((width, &rgb), rect);
        let colour = |y: usize| {
            let at = (y * 80 + 3) * 3;
            Rgb(drawn[at], drawn[at + 1], drawn[at + 2])
        };
        for y in 0..80 {
            assert_eq!(colour(y), ground, "line {y}");
        }
        for y in 80..150 {
            assert_eq!(colour(y), bar, "line {y}");
        }
    }

    #[test]
    fn clicks_follow_the_drawn_rows_at_the_foot_of_the_grid() {
        // With 18 spare pixels the two bottom rows begin at 166 and 192.
        let at = |y| row_at(10, 2, 18, 20, y);
        assert_eq!(at(150.), 7.5);
        assert_eq!(at(176.), 8.5);
        assert!(at(188.) < 9.);
        assert_eq!(at(189.), 9.);
        assert_eq!(at(202.), 9.5);
        assert!(at(217.) < 10.);
    }

    /// A row wider than the GPU's largest texture is cut into textures it takes, side by
    /// side, which together show the snapshot's picture with nothing resampled.
    #[test]
    fn a_band_wider_than_a_texture_is_cut_without_resampling() {
        let grid = fixture("code");
        let (width, _, want) = snapshot(&grid, SNAPSHOT);
        assert!(width > 500);
        let mut paint = GridPaint::new(SNAPSHOT);
        let (screen_width, _, rgb, rect) = screen(&mut paint, &grid, 1.0, Pos2::ZERO, 0, Some(500));
        let widths: Vec<Vec<usize>> = paint
            .tiles
            .values()
            .map(|tile| tile.textures.iter().map(|(_, w, _)| *w).collect())
            .collect();
        assert!(widths.iter().flatten().all(|w| *w <= 500), "{widths:?}");
        assert!(widths.iter().any(|cut| cut.len() > 1), "{widths:?}");
        assert_same_pixels("cut", width, &crop((screen_width, &rgb), rect), &want);
    }
}
