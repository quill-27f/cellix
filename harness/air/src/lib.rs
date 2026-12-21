//! The air rule, measured in a picture: nothing stands closer than 8 px to a line or to the
//! edge of a fill (`LINE_AIR` in `crates/cellix/src/measures.rs`). The person found spacing
//! faults by eye, release after release, while tests passed; this finds the same thing in
//! the tour's pictures and Desktop's scenes.
//!
//! A line or an edge is a run of one colour, at least `LINE_LEAST` long, along a row (or a
//! column), where the row beside it is another colour for most of the run: the top or foot of
//! a hairline, a box's side, a panel's or a button's fill. Ink is what stands out from the
//! ground of its row beside the run without being a run itself: words and icons, not fills,
//! lines or the sides of a box crossing it. Ink within `air` pixels of the run is a finding,
//! with how many clear pixels it has.

use std::collections::HashMap;
use std::io;
use std::path::Path;

/// The least air, in a 2x picture's pixels: 8 px of a Retina screen, 4 pt.
pub const AIR: usize = 8;

/// The scale a picture was drawn at, as the `<picture>.scale` beside it says: Desktop's scenes
/// write their screen's. None where nothing says, as beside the tour's pictures.
pub fn scale_of(png: &Path) -> Option<f64> {
    let text = std::fs::read_to_string(png.with_extension("scale")).ok()?;
    text.trim().parse().ok()
}
/// A line or an edge is at least this long. Strokes of letters are shorter.
const LINE_LEAST: usize = 48;
/// Two pixels this close are one colour along a line or across a band.
const STEADY: u32 = 12;
/// The least difference, red, green and blue summed, between a line and what's beside it.
const EDGE: u32 = 18;
/// The least difference between ink and its row's ground. Antialiasing's faint fringe is
/// less, so what's measured is the letter's body.
const INK: u32 = 60;
/// A run of one colour this long, beside a line, is a fill or another line, not ink. A
/// letter's longest stroke, an em dash's, is shorter.
const RUN: usize = 24;
/// Ink this close along its row to such a run is that fill's rounded corner or its
/// antialiased end.
const FILL_EDGE: usize = 2;
/// Where a line ends a corner turns, and the box's side goes on from it: not measured.
const MARGIN: usize = 6;
/// Pixels where a line's neighbour row is its own colour, bridged as one line.
const HOLE: usize = 2;
/// Ink pixels further apart than this along the line are different things.
const CLUSTER_GAP: usize = 10;
/// The least ink pixels that make a thing: fewer is a speck.
const CLUSTER_LEAST: usize = 6;
/// How tall ink must stand, upright in the picture, to be a word or an icon: a letter's body
/// is taller. The minimap's bars of code, an underline or a second hairline are thinner.
const INK_DEPTH: usize = 5;

pub type Rgb = [u8; 3];

pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<Rgb>,
}

impl Image {
    pub fn new(width: usize, height: usize, ground: Rgb) -> Image {
        Image {
            width,
            height,
            pixels: vec![ground; width * height],
        }
    }

    pub fn at(&self, x: usize, y: usize) -> Rgb {
        self.pixels[y * self.width + x]
    }

    pub fn set(&mut self, x: usize, y: usize, colour: Rgb) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = colour;
        }
    }

    /// Fills `[x0, x1) × [y0, y1)`.
    pub fn fill(&mut self, x0: usize, y0: usize, x1: usize, y1: usize, colour: Rgb) {
        for y in y0..y1 {
            for x in x0..x1 {
                self.set(x, y, colour);
            }
        }
    }

    fn transposed(&self) -> Image {
        let mut out = Image::new(self.height, self.width, [0; 3]);
        for y in 0..self.height {
            for x in 0..self.width {
                out.pixels[x * self.height + y] = self.at(x, y);
            }
        }
        out
    }
}

pub fn read_png(path: &Path) -> io::Result<Image> {
    let mut decoder = png::Decoder::new(io::BufReader::new(std::fs::File::open(path)?));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(io::Error::other)?;
    let mut buffer = vec![0; reader.output_buffer_size().unwrap_or(0)];
    let info = reader.next_frame(&mut buffer).map_err(io::Error::other)?;
    let (width, height) = (info.width as usize, info.height as usize);
    let channels = info.color_type.samples();
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = &buffer[y * info.line_size..][..width * channels];
        for px in row.chunks(channels) {
            pixels.push(match channels {
                1 | 2 => [px[0]; 3],
                _ => [px[0], px[1], px[2]],
            });
        }
    }
    Ok(Image {
        width,
        height,
        pixels,
    })
}

pub fn write_png(path: &Path, image: &Image) -> io::Result<()> {
    let file = io::BufWriter::new(std::fs::File::create(path)?);
    let mut encoder = png::Encoder::new(file, image.width as u32, image.height as u32);
    encoder.set_color(png::ColorType::Rgb);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(io::Error::other)?;
    let data: Vec<u8> = image.pixels.iter().flatten().copied().collect();
    writer.write_image_data(&data).map_err(io::Error::other)
}

fn difference(a: Rgb, b: Rgb) -> u32 {
    (0..3).map(|i| u32::from(a[i].abs_diff(b[i]))).sum()
}

/// Where the ink stands from the line it's too close to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Above,
    Below,
    Left,
    Right,
}

impl Side {
    pub fn words(self) -> &'static str {
        match self {
            Side::Above => "above",
            Side::Below => "below",
            Side::Left => "left of",
            Side::Right => "right of",
        }
    }
}

/// Something closer to a line than the rule allows. Boxes are `[x0, y0, x1, y1]`, inclusive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub side: Side,
    /// The clear pixels between the ink and the line.
    pub gap: usize,
    pub ink: [usize; 4],
    pub line: [usize; 4],
}

/// Everything in the picture closer than `air` pixels to a line or an edge, nearest first.
pub fn measure(image: &Image, air: usize) -> Vec<Finding> {
    let mut found = along_rows(image, air, Side::Above, Side::Below, true);
    for f in along_rows(&image.transposed(), air, Side::Left, Side::Right, false) {
        let [a, b, c, d] = f.ink;
        let [e, g, h, i] = f.line;
        found.push(Finding {
            ink: [b, a, d, c],
            line: [g, e, i, h],
            ..f
        });
    }
    // The same thing found from both faces of a line, or from two lines, is one finding: the
    // nearest.
    found.sort_by_key(|f| f.gap);
    let mut kept: Vec<Finding> = Vec::new();
    for f in found {
        let same = kept.iter().any(|k| {
            let vertical = |s: Side| matches!(s, Side::Above | Side::Below);
            vertical(k.side) == vertical(f.side) && overlap(k.ink, f.ink)
        });
        if !same {
            kept.push(f);
        }
    }
    kept
}

fn overlap(a: [usize; 4], b: [usize; 4]) -> bool {
    a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
}

/// For each pixel, the length of the run of one colour along its row it belongs to.
fn runs(image: &Image) -> Vec<usize> {
    let mut out = vec![0; image.pixels.len()];
    for y in 0..image.height {
        let row = &image.pixels[y * image.width..][..image.width];
        let lengths = &mut out[y * image.width..][..image.width];
        let mut start = 0;
        for x in 1..=image.width {
            if x == image.width || difference(row[x], row[start]) > STEADY {
                lengths[start..x].fill(x - start);
                start = x;
            }
        }
    }
    out
}

/// The commonest colour of row `y` over `[a, b]`.
fn ground(image: &Image, y: usize, a: usize, b: usize) -> Rgb {
    let mut counts: HashMap<Rgb, usize> = HashMap::new();
    for x in a..=b {
        *counts.entry(image.at(x, y)).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by_key(|&(colour, n)| (n, colour))
        .map_or([0; 3], |(c, _)| c)
}

/// Lines and edges along rows, with what stands too close over them (`up`) and under them.
/// `upright` is whether the picture's rows are its own; a transposed one's rows are its
/// columns, and ink's height is then its length along the line.
fn along_rows(image: &Image, air: usize, up: Side, down: Side, upright: bool) -> Vec<Finding> {
    let lengths = runs(image);
    let mut found = Vec::new();
    for y in 0..image.height {
        let mut x = 0;
        while x < image.width {
            let length = lengths[y * image.width + x];
            let (a, b) = (x, x + length - 1);
            x += length;
            if length < LINE_LEAST {
                continue;
            }
            let colour = image.at(a, y);
            for (side, step) in [(up, -1isize), (down, 1)] {
                let Some(next) = y.checked_add_signed(step).filter(|&n| n < image.height) else {
                    continue;
                };
                // The run faces this way where the row beside it is another colour, for a
                // line's length: a ground over a line of words isn't an edge, and a ground
                // over a button faces the button only. Holes of a pixel or two are bridged.
                let differs = |x: usize| difference(image.at(x, next), colour) >= EDGE;
                let mut from = None;
                let mut last = a;
                for x in a..=b + HOLE + 1 {
                    if x <= b && differs(x) {
                        from.get_or_insert(x);
                        last = x;
                    } else if let Some(start) = from
                        && (x > b || x - last > HOLE)
                    {
                        from = None;
                        if last + 1 - start >= LINE_LEAST {
                            found.extend(beside(
                                image,
                                &lengths,
                                air,
                                side,
                                step,
                                [start + MARGIN, y, last.saturating_sub(MARGIN), y],
                                upright,
                            ));
                        }
                    }
                }
            }
        }
    }
    found
}

/// The ink in the `air` rows beside a run (`line`: from x0 to x1 on row y0), going `step`.
fn beside(
    image: &Image,
    lengths: &[usize],
    air: usize,
    side: Side,
    step: isize,
    line: [usize; 4],
    upright: bool,
) -> Vec<Finding> {
    let [a, y, b, _] = line;
    if b <= a {
        return Vec::new();
    }
    // The band, and past it as far as ink's height is looked for.
    let rows: Vec<usize> = (1..=(air + INK_DEPTH) as isize)
        .map_while(|k| y.checked_add_signed(step * k).filter(|&r| r < image.height))
        .collect();
    let grounds: Vec<Rgb> = rows.iter().map(|&r| ground(image, r, a, b)).collect();
    let band = rows.len().min(air);
    if band == 0 {
        return Vec::new();
    }
    // Each ink pixel nearest the line, by column, with how deep its ink reaches.
    let mut ink: Vec<(usize, usize, usize)> = Vec::new();
    for x in a..=b {
        // A line across the band, as a box's side or a divider meeting this one, runs the
        // band's whole depth in one colour.
        let first = image.at(x, rows[0]);
        let across = difference(first, grounds[0]) > STEADY
            && rows[..band]
                .iter()
                .all(|&r| difference(image.at(x, r), first) <= STEADY);
        if across {
            continue;
        }
        for (k, &r) in rows[..band].iter().enumerate() {
            let p = image.at(x, r);
            let row = &lengths[r * image.width..][..image.width];
            let near_fill = (x.saturating_sub(FILL_EDGE)..=(x + FILL_EDGE).min(image.width - 1))
                .any(|i| row[i] >= RUN);
            if difference(p, grounds[k]) >= INK && !near_fill {
                // Each row past it against its own row's ground.
                let depth = 1
                    + (k + 1..rows.len().min(k + INK_DEPTH))
                        .take_while(|&j| difference(image.at(x, rows[j]), grounds[j]) >= INK)
                        .count();
                ink.push((x, k, depth));
                break;
            }
        }
    }
    let mut out = Vec::new();
    let mut start = 0;
    for i in 1..=ink.len() {
        if i == ink.len() || ink[i].0 - ink[i - 1].0 > CLUSTER_GAP {
            let cluster = &ink[start..i];
            start = i;
            // Upright, ink's height is its depth from the line; on its side, its length
            // along the line.
            let tall = if upright {
                cluster.iter().any(|&(_, _, depth)| depth >= INK_DEPTH)
            } else {
                cluster[cluster.len() - 1].0 + 1 - cluster[0].0 >= INK_DEPTH
            };
            if cluster.len() < CLUSTER_LEAST || !tall {
                continue;
            }
            let gap = cluster.iter().map(|&(_, k, _)| k).min().unwrap_or(air);
            let deepest = cluster.iter().map(|&(_, k, _)| k).max().unwrap_or(gap);
            let (near, far) = (rows[gap], rows[deepest]);
            out.push(Finding {
                side,
                gap,
                ink: [
                    cluster[0].0,
                    near.min(far),
                    cluster[cluster.len() - 1].0,
                    near.max(far),
                ],
                line,
            });
        }
    }
    out
}

/// Draws each finding's ink and line in red over a copy of the picture.
pub fn marked(image: &Image, found: &[Finding]) -> Image {
    let mut out = Image {
        width: image.width,
        height: image.height,
        pixels: image.pixels.clone(),
    };
    let red = [255, 40, 40];
    for f in found {
        let [x0, y0, x1, y1] = f.ink;
        let (x0, y0) = (x0.saturating_sub(3), y0.saturating_sub(3));
        let (x1, y1) = (x1 + 3, y1 + 3);
        for x in x0..=x1 {
            out.set(x, y0, red);
            out.set(x, y1, red);
        }
        for y in y0..=y1 {
            out.set(x0, y, red);
            out.set(x1, y, red);
        }
        let [lx0, ly0, lx1, ly1] = f.line;
        for y in ly0..=ly1 {
            for x in lx0..=lx1 {
                if (x + y) % 4 < 2 {
                    out.set(x, y, red);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUND: Rgb = [27, 28, 32];
    const LINE: Rgb = [58, 60, 66];
    const WORDS: Rgb = [220, 222, 226];
    const BUTTON: Rgb = [70, 120, 230];

    /// A word as a renderer leaves one: letters of a few strokes, a gap between them.
    fn word(image: &mut Image, x: usize, y: usize, letters: usize, colour: Rgb) {
        for i in 0..letters {
            let left = x + i * 14;
            image.fill(left, y, left + 2, y + 18, colour);
            image.fill(left, y, left + 9, y + 2, colour);
            image.fill(left + 7, y + 8, left + 9, y + 18, colour);
        }
    }

    fn picture() -> Image {
        Image::new(400, 200, GROUND)
    }

    #[test]
    fn words_closer_than_eight_pixels_to_a_line_are_found_with_their_air() {
        // Words 3 px under a hairline, words 12 px over another, and words 5 px right of a
        // divider.
        let mut image = picture();
        image.fill(20, 40, 380, 41, LINE);
        word(&mut image, 60, 44, 6, WORDS);
        image.fill(20, 150, 380, 151, LINE);
        word(&mut image, 60, 120, 6, WORDS);
        image.fill(300, 60, 301, 140, LINE);
        word(&mut image, 306, 90, 3, WORDS);
        let found = measure(&image, AIR);
        let said: Vec<(Side, usize)> = found.iter().map(|f| (f.side, f.gap)).collect();
        assert_eq!(said, vec![(Side::Below, 3), (Side::Right, 5)], "{found:?}");
        assert_eq!(found[0].ink[1], 44, "{found:?}");
    }

    #[test]
    fn words_eight_pixels_or_more_from_every_line_pass() {
        let mut image = picture();
        image.fill(20, 40, 380, 41, LINE);
        word(&mut image, 60, 49, 6, WORDS);
        word(&mut image, 60, 13, 6, WORDS);
        assert_eq!(measure(&image, AIR), Vec::new());
    }

    #[test]
    fn a_box_with_room_inside_passes_and_words_crowding_its_side_do_not() {
        // A box with rounded corners, a divider meeting its top, and words 10 px in: its
        // corners and sides are lines, not ink. Then the same box with the words 4 px from
        // its right side.
        for (left, gap) in [(40, None), (267, Some(4))] {
            let mut image = picture();
            image.fill(30, 30, 350, 31, LINE);
            image.fill(30, 90, 350, 91, LINE);
            image.fill(29, 32, 30, 89, LINE);
            image.fill(350, 32, 351, 89, LINE);
            for (x, y) in [(29, 31), (350, 31), (29, 89), (350, 89)] {
                image.set(x, y, [40, 42, 46]);
            }
            image.fill(200, 0, 201, 30, LINE);
            word(&mut image, left, 51, 6, WORDS);
            let found = measure(&image, AIR);
            let said: Vec<(Side, usize)> = found.iter().map(|f| (f.side, f.gap)).collect();
            match gap {
                None => assert_eq!(said, vec![], "{found:?}"),
                Some(gap) => assert_eq!(said, vec![(Side::Left, gap)], "{found:?}"),
            }
        }
    }

    #[test]
    fn words_near_a_fills_edge_are_found_and_the_fill_is_not_ink() {
        // A button: a fill with no line round it, words 4 px under its top edge. A fill
        // beside a line is not ink: a panel's ground meeting the line under a tab row.
        let mut image = picture();
        image.fill(100, 60, 300, 100, BUTTON);
        word(&mut image, 140, 64, 5, WORDS);
        image.fill(0, 150, 400, 151, LINE);
        image.fill(0, 153, 400, 200, [35, 36, 40]);
        let found = measure(&image, AIR);
        let said: Vec<(Side, usize)> = found.iter().map(|f| (f.side, f.gap)).collect();
        assert_eq!(said, vec![(Side::Below, 4)], "{found:?}");
    }

    #[test]
    fn a_minimaps_bars_of_code_are_not_words() {
        // The minimap draws each line of code as a bar two pixels tall, a few apart: long
        // bars look like lines, short ones beside them aren't words to space.
        let mut image = picture();
        for (i, y) in (20..180).step_by(6).enumerate() {
            image.fill(300, y, 300 + 50 + (i % 3) * 10, y + 2, [150, 120, 220]);
            image.fill(362, y, 372, y + 2, [200, 160, 110]);
        }
        assert_eq!(measure(&image, AIR), Vec::new());
    }

    #[test]
    fn a_picture_round_trips_through_png_and_findings_are_marked() {
        let dir = std::env::temp_dir().join(format!("cellix-air-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut image = picture();
        image.fill(20, 40, 380, 41, LINE);
        word(&mut image, 60, 44, 6, WORDS);
        let path = dir.join("one.png");
        write_png(&path, &image).unwrap();
        let read = read_png(&path).unwrap();
        assert_eq!(read.pixels, image.pixels);
        let found = measure(&read, AIR);
        let marked = marked(&read, &found);
        assert_eq!(
            marked.at(found[0].ink[0] - 3, found[0].ink[1] - 3),
            [255, 40, 40]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
