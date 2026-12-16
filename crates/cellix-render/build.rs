//! The four faces of the Nerd Font repeat most of their symbols, at
//! different byte offsets. Store long runs from Regular just once, so the
//! OS doesn't have to verify four copies on a fresh install.
use std::{collections::HashMap, env, fs, path::PathBuf};

fn main() {
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let face = |style| {
        let path = format!("fonts/JetBrainsMonoNerdFont-{style}.ttf");
        println!("cargo:rerun-if-changed={path}");
        fs::read(path).unwrap()
    };
    let regular = face("Regular");
    const BLOCK: usize = 4096;
    let index: HashMap<_, _> = regular
        .as_chunks::<BLOCK>()
        .0
        .iter()
        .enumerate()
        .map(|(i, block)| (&block[..16], i * BLOCK))
        .collect();

    let mut packed = regular.clone();
    let parts = ["Bold", "Italic", "BoldItalic"].map(|style| {
        let font = face(style);
        let mut spans = Vec::new();
        let mut pos = 0;
        let mut start = 0;
        while pos + BLOCK <= font.len() {
            if let Some(&offset) = index.get(&font[pos..pos + 16]) {
                let len = font[pos..]
                    .iter()
                    .zip(&regular[offset..])
                    .take_while(|(a, b)| a == b)
                    .count();
                if len >= BLOCK {
                    if start < pos {
                        spans.push((packed.len(), pos - start));
                        packed.extend_from_slice(&font[start..pos]);
                    }
                    spans.push((offset, len));
                    pos += len;
                    start = pos;
                    continue;
                }
            }
            pos += 1;
        }
        spans.push((packed.len(), font.len() - start));
        packed.extend_from_slice(&font[start..]);
        format!("&{spans:?}")
    });
    fs::write(out.join("faces.bin"), packed).unwrap();
    fs::write(
        out.join("faces.rs"),
        format!(
            "const REGULAR_LEN: usize = {};\nconst PARTS: [&[(usize,usize)]; 3] = [{}];\n",
            regular.len(),
            parts.join(",")
        ),
    )
    .unwrap();
}
