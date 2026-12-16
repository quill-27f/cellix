//! The same fixed-pitch face for code, PTYs and measured spans of code.
//! Keep the metadata and the font bytes across resizes. A server measuring
//! the default family never has to enumerate installed fonts.
use cosmic_text::fontdb::{Database, Source};
use std::sync::{Arc, OnceLock};

pub const DEFAULT_FAMILY: &str = "JetBrainsMono Nerd Font";
pub const DEFAULT_POINTS: u16 = 14;
pub const INTERFACE_SIZES: [u16; 7] = [80, 90, 100, 110, 125, 150, 200];

pub fn from_legacy_percent(old: u16) -> u16 {
    *INTERFACE_SIZES
        .iter()
        .min_by_key(|step| (u32::from(**step) * 11).abs_diff(u32::from(old) * 10))
        .unwrap()
}

/// The installed font file and face index, for a native terminal renderer.
pub fn installed_face(family: &str, bold: bool, italic: bool) -> Option<(Vec<u8>, u32)> {
    use cosmic_text::{Family, Style, Weight};
    let name = resolve(family);
    if name == DEFAULT_FAMILY {
        return None;
    }
    let db = installed();
    let id = db.query(&cosmic_text::fontdb::Query {
        families: &[Family::Name(name)],
        weight: if bold { Weight::BOLD } else { Weight::NORMAL },
        style: if italic { Style::Italic } else { Style::Normal },
        ..Default::default()
    })?;
    db.with_face_data(id, |data, index| (data.to_vec(), index))
}
include!(concat!(env!("OUT_DIR"), "/faces.rs"));

/// Regular, bold, italic and bold italic, shared across every font
/// database and size. Reassembling the three variants only takes copies.
pub fn faces() -> [&'static [u8]; 4] {
    static PACKED: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/faces.bin"));
    static VARIANTS: OnceLock<[Vec<u8>; 3]> = OnceLock::new();
    let [bold, italic, both] = VARIANTS.get_or_init(|| {
        PARTS.map(|parts| {
            let mut data = Vec::with_capacity(parts.iter().map(|(_, len)| len).sum());
            for &(start, len) in parts {
                data.extend_from_slice(&PACKED[start..start + len]);
            }
            data
        })
    });
    [&PACKED[..REGULAR_LEN], bold, italic, both]
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct CodeFont {
    pub family: String,
    pub points: u16,
}

impl Default for CodeFont {
    fn default() -> Self {
        Self {
            family: DEFAULT_FAMILY.into(),
            points: DEFAULT_POINTS,
        }
    }
}

impl CodeFont {
    pub fn new(family: Option<&str>, points: Option<u16>) -> Self {
        Self {
            family: family
                .filter(|name| !name.is_empty())
                .unwrap_or(DEFAULT_FAMILY)
                .to_string(),
            points: points.unwrap_or(DEFAULT_POINTS).clamp(10, 32),
        }
    }

    /// The new base is exactly the old 110% at 14 pt. Round to physical
    /// pixels only after applying both controls.
    pub fn scale(&self, percent: u16) -> f32 {
        f32::from(percent.clamp(80, 200)) * 1.1 / 100.0
            * (f32::from(self.points.clamp(10, 32)) / f32::from(DEFAULT_POINTS))
    }

    pub fn resolved(&self) -> &str {
        resolve(&self.family)
    }
}

pub fn resolve(name: &str) -> &str {
    if name == DEFAULT_FAMILY {
        return DEFAULT_FAMILY;
    }
    families()
        .iter()
        .find(|f| f.eq_ignore_ascii_case(name))
        .map_or(DEFAULT_FAMILY, String::as_str)
}

pub fn families() -> &'static [String] {
    static FAMILIES: OnceLock<Vec<String>> = OnceLock::new();
    FAMILIES.get_or_init(|| {
        let mut names: Vec<_> = installed()
            .faces()
            .filter(|face| face.monospaced)
            .filter_map(|face| face.families.first().map(|(name, _)| name.clone()))
            .collect();
        names.sort_unstable();
        names.dedup();
        names.insert(0, DEFAULT_FAMILY.to_owned());
        names
    })
}

pub(crate) fn installed() -> &'static Database {
    static SYSTEM: OnceLock<Database> = OnceLock::new();
    SYSTEM.get_or_init(|| {
        let mut db = Database::new();
        db.load_system_fonts();
        // An older installed copy could be missing glyphs, or even a whole face.
        let duplicates: Vec<_> = db
            .faces()
            .filter(|face| face.families.iter().any(|(name, _)| name == DEFAULT_FAMILY))
            .map(|face| face.id)
            .collect();
        for id in duplicates {
            db.remove_face(id);
        }
        db
    })
}

pub(crate) fn bundled() -> &'static Database {
    static BUNDLED: OnceLock<Database> = OnceLock::new();
    BUNDLED.get_or_init(|| {
        let mut db = Database::new();
        for data in [crate::raster::INTER, crate::raster::INTER_ITALIC]
            .into_iter()
            .chain(faces())
        {
            db.load_font_source(Source::Binary(Arc::new(data)));
        }
        db.set_sans_serif_family("Inter Variable");
        db.set_monospace_family(DEFAULT_FAMILY);
        db
    })
}

pub(crate) fn measuring(name: &str) -> Database {
    let mut db = bundled().clone();
    let name = resolve(name);
    if name != DEFAULT_FAMILY {
        for face in installed()
            .faces()
            .filter(|face| face.families.iter().any(|(family, _)| family == name))
        {
            db.push_face_info(face.clone());
        }
        db.set_monospace_family(name);
    }
    db
}

#[cfg(test)]
mod tests {
    use super::*;
    use cosmic_text::{Family, Style, Weight};
    #[test]
    fn four_nerd_faces_work_without_system_fonts() {
        for (face, source) in faces().into_iter().zip([
            &include_bytes!("../fonts/JetBrainsMonoNerdFont-Regular.ttf")[..],
            include_bytes!("../fonts/JetBrainsMonoNerdFont-Bold.ttf"),
            include_bytes!("../fonts/JetBrainsMonoNerdFont-Italic.ttf"),
            include_bytes!("../fonts/JetBrainsMonoNerdFont-BoldItalic.ttf"),
        ]) {
            assert!(face == source, "a bundled face changed in transit");
        }
        let db = bundled();
        for (weight, style) in [
            (Weight::NORMAL, Style::Normal),
            (Weight::BOLD, Style::Normal),
            (Weight::NORMAL, Style::Italic),
            (Weight::BOLD, Style::Italic),
        ] {
            let id = db
                .query(&cosmic_text::fontdb::Query {
                    families: &[Family::Monospace],
                    weight,
                    style,
                    ..Default::default()
                })
                .unwrap();
            let face = db.face(id).unwrap();
            assert_eq!(face.weight, weight);
            assert_eq!(face.style, style);
            assert_eq!(face.families[0].0, DEFAULT_FAMILY);
            // The patched Nerd Font contains wide icons, so its metadata
            // does not claim that every glyph is fixed pitch. Check what
            // the editor uses and verify both classes of private-use icons.
            db.with_face_data(id, |data, index| {
                let ttf = ttf_parser::Face::parse(data, index).unwrap();
                let advance = |c| ttf.glyph_hor_advance(ttf.glyph_index(c).unwrap()).unwrap();
                for c in ' '..='~' {
                    assert_eq!(advance(c), advance('M'), "{c}");
                }
                for c in ['\u{e0b0}', '\u{e7a8}'] {
                    assert!(ttf.glyph_index(c).is_some(), "{c}");
                }
            })
            .unwrap();
        }
        let missing = CodeFont::new(Some("Cellix absent mono"), Some(20));
        assert_eq!(missing.resolved(), DEFAULT_FAMILY);
        assert_eq!(missing.points, 20);
        assert_eq!(CodeFont::default().scale(100), 1.1);
    }
}
