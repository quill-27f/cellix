//! Measures the air in pictures of Cellix and fails on what's new against a baseline.
//!
//!     cellix-air [--air N] [--baseline FILE] [--accept] [--marked DIR] <png or folder>...
//!
//! Each picture is a scene, named by its file. Beside a tour scene stand its screen's text
//! (`<scene>.txt`) and its geometry (`<scene>.geom`), so a finding is named by the words it's
//! on: "'Search settings' 4 px below a line". A picture without them (Desktop's scenes) names
//! a finding by where it is, in 32 px squares. Theirs have `<scene>.scale` beside them, the
//! scale they were drawn at: one that isn't 2x is refused, as the rule is measured in a 2x
//! picture's pixels.
//!
//! The baseline holds what was found before, by scene, with its air: a finding that is in it
//! with as much air or less passes, so the check can stand before every old fault is fixed and
//! still fail on a new one or on one that got worse. `--accept` writes what was found in these
//! scenes as their baseline. `--marked DIR` writes each scene with findings, marked in red.

use cellix_air::{AIR, Finding, marked, measure, read_png, scale_of, write_png};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// Where a tour scene's rows and columns stand in its picture.
struct Geometry {
    pad_x: f64,
    pad_y: f64,
    column: f64,
    row: f64,
    middles: Vec<f64>,
}

fn geometry(png: &Path) -> Option<Geometry> {
    let text = std::fs::read_to_string(png.with_extension("geom")).ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let n = |k: &str| v[k].as_f64();
    Some(Geometry {
        pad_x: n("pad_x")?,
        pad_y: n("pad_y")?,
        column: n("column")?,
        row: n("row")?,
        middles: v["middles"]
            .as_array()
            .map(|m| m.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default(),
    })
}

/// The screen's text as rows of characters, its `\u{…}` escapes read back.
fn screen(png: &Path) -> Option<Vec<Vec<char>>> {
    let text = std::fs::read_to_string(png.with_extension("txt")).ok()?;
    Some(
        text.lines()
            .map(|line| {
                let mut out = Vec::new();
                let mut rest = line;
                while let Some(at) = rest.find("\\u{") {
                    out.extend(rest[..at].chars());
                    let tail = &rest[at + 3..];
                    match tail.find('}').and_then(|end| {
                        u32::from_str_radix(&tail[..end], 16)
                            .ok()
                            .and_then(char::from_u32)
                            .map(|c| (c, end))
                    }) {
                        Some((c, end)) => {
                            out.push(c);
                            rest = &tail[end + 1..];
                        }
                        None => {
                            out.extend("\\u{".chars());
                            rest = tail;
                        }
                    }
                }
                out.extend(rest.chars());
                out
            })
            .collect(),
    )
}

/// The words at a pixel: the run of text, single spaces allowed, in its cell's row nearest
/// its column. None where the row says nothing near there, or is drawn with box lines (an
/// agent's own screen in a terminal, whose lines are letters).
fn words_at(
    geometry: &Geometry,
    screen: &[Vec<char>],
    x: usize,
    y: usize,
) -> Option<(String, bool)> {
    let column = ((x as f64 - geometry.pad_x) / geometry.column).floor();
    let y = y as f64 - geometry.pad_y;
    let row = if geometry.middles.is_empty() {
        (y / geometry.row).floor()
    } else {
        geometry
            .middles
            .iter()
            .enumerate()
            .min_by(|a, b| (a.1 - y).abs().total_cmp(&(b.1 - y).abs()))
            .map(|(i, _)| i as f64)?
    };
    if column < 0.0 || row < 0.0 {
        return None;
    }
    let line = screen.get(row as usize)?;
    let column = (column as usize).min(line.len().saturating_sub(1));
    let boxed = line.iter().any(|&c| ('\u{2500}'..='\u{257f}').contains(&c));
    // The nearest letter within four columns.
    let at = (0..=4).find_map(|d| {
        [column.checked_sub(d), Some(column + d)]
            .into_iter()
            .flatten()
            .find(|&i| line.get(i).is_some_and(|c| !c.is_whitespace()))
    })?;
    let mut from = at;
    while from > 0 && !(line[from - 1] == ' ' && (from < 2 || line[from - 2] == ' ')) {
        from -= 1;
    }
    let mut to = at;
    while to + 1 < line.len()
        && !(line[to + 1] == ' ' && line.get(to + 2).is_none_or(|&c| c == ' '))
    {
        to += 1;
    }
    let words: String = line[from..=to].iter().collect();
    Some((words.trim().to_string(), boxed))
}

/// A finding's name in its scene: its words where the screen says them, else its place.
fn key(f: &Finding, words: Option<&str>) -> String {
    let side = f.side.words();
    match words {
        Some(w) => format!("'{w}' {side} a line"),
        None => {
            let cx = (f.ink[0] + f.ink[2]) / 2 / 32;
            let cy = (f.ink[1] + f.ink[3]) / 2 / 32;
            format!("ink at {}x{} {side} a line", cx * 32, cy * 32)
        }
    }
}

fn pictures(args: &[PathBuf]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for a in args {
        if a.is_dir() {
            if let Ok(entries) = std::fs::read_dir(a) {
                let mut found: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path())
                    .filter(|p| p.extension().is_some_and(|e| e == "png"))
                    .collect();
                found.sort();
                out.extend(found);
            }
        } else {
            out.push(a.clone());
        }
    }
    out
}

fn main() -> ExitCode {
    let mut air = AIR;
    let mut baseline_path: Option<PathBuf> = None;
    let mut accept = false;
    let mut marked_dir: Option<PathBuf> = None;
    let mut inputs = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--air" => air = args.next().and_then(|n| n.parse().ok()).unwrap_or(AIR),
            "--baseline" => baseline_path = args.next().map(PathBuf::from),
            "--accept" => accept = true,
            "--marked" => marked_dir = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                eprintln!(
                    "cellix-air [--air N] [--baseline FILE] [--accept] [--marked DIR] <png or folder>..."
                );
                return ExitCode::SUCCESS;
            }
            _ => inputs.push(PathBuf::from(a)),
        }
    }
    let files = pictures(&inputs);
    if files.is_empty() {
        eprintln!("air: no pictures given");
        return ExitCode::from(2);
    }
    // Measured in a 2x picture's pixels, one drawn at another scale has findings that aren't
    // there: scenes taken on a locked Mac came out at 1x and gave 43. Refused before anything
    // is measured or accepted.
    let refused: Vec<String> = (files.iter())
        .filter_map(|file| {
            let scale = scale_of(file).filter(|&scale| scale != 2.0)?;
            Some(format!(
                "air: {}: drawn at {scale}x, but the air rule is measured in 2x pictures. Take it \
                 again on a 2x (Retina) screen, unlocked: a locked Mac draws its scenes at 1x.",
                file.display()
            ))
        })
        .collect();
    if !refused.is_empty() {
        for said in &refused {
            eprintln!("{said}");
        }
        eprintln!(
            "air: nothing measured: {} of {} pictures aren't 2x",
            refused.len(),
            files.len()
        );
        return ExitCode::from(2);
    }
    let mut baseline: Map<String, Value> = baseline_path
        .as_ref()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default();
    let mut new = 0;
    let mut known = 0;
    let mut better = 0;
    for file in &files {
        let mut scene = file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The same scene can be taken twice, once on each terminal tier.
        // Cell captures have a font coverage report even when it is empty.
        if file.with_extension("glyphs").is_file() {
            scene.insert_str(0, "cells-");
        }
        let image = match read_png(file) {
            Ok(image) => image,
            Err(e) => {
                eprintln!("air: {}: {e}", file.display());
                return ExitCode::from(2);
            }
        };
        let geometry = geometry(file);
        let screen = screen(file);
        let mut found: BTreeMap<String, (usize, Finding)> = BTreeMap::new();
        for f in measure(&image, air) {
            let words = match (&geometry, &screen) {
                (Some(g), Some(s)) => {
                    let cx = (f.ink[0] + f.ink[2]) / 2;
                    let cy = (f.ink[1] + f.ink[3]) / 2;
                    match words_at(g, s, cx, cy) {
                        // An agent's screen in a terminal draws its lines as letters, which
                        // aren't Cellix's to space.
                        Some((_, true)) => continue,
                        Some((w, false)) => Some(w),
                        None => None,
                    }
                }
                _ => None,
            };
            let k = key(&f, words.as_deref());
            let entry = found.entry(k).or_insert((f.gap, f.clone()));
            if f.gap < entry.0 {
                *entry = (f.gap, f);
            }
        }
        let before = baseline.get(&scene).and_then(Value::as_object).cloned();
        let mut flagged = Vec::new();
        for (k, (gap, f)) in &found {
            let was = before
                .as_ref()
                .and_then(|b| b.get(k))
                .and_then(Value::as_u64);
            match was {
                Some(w) if *gap as u64 >= w => known += 1,
                _ => {
                    new += 1;
                    let [x0, y0, x1, y1] = f.ink;
                    let worse = was.map_or(String::new(), |w| format!(" (was {w} px)"));
                    println!("{scene}: {k}, {gap} px of air{worse}, at {x0},{y0} to {x1},{y1}");
                    flagged.push(f.clone());
                }
            }
        }
        if let Some(b) = &before {
            better += b.keys().filter(|k| !found.contains_key(*k)).count();
        }
        if let Some(dir) = &marked_dir
            && !found.is_empty()
        {
            let all: Vec<Finding> = found.values().map(|(_, f)| f.clone()).collect();
            let _ = std::fs::create_dir_all(dir);
            let picture = marked(&image, if flagged.is_empty() { &all } else { &flagged });
            if let Err(e) = write_png(&dir.join(format!("{scene}.png")), &picture) {
                eprintln!("air: {}: {e}", dir.display());
            }
        }
        if accept {
            if found.is_empty() {
                baseline.remove(&scene);
            } else {
                let entries: Map<String, Value> = found
                    .iter()
                    .map(|(k, (g, _))| (k.clone(), json!(g)))
                    .collect();
                baseline.insert(scene.clone(), Value::Object(entries));
            }
        }
    }
    if accept && let Some(path) = &baseline_path {
        let sorted: BTreeMap<_, _> = baseline.into_iter().collect();
        let text = serde_json::to_string_pretty(&sorted).unwrap_or_default() + "\n";
        if let Err(e) = std::fs::write(path, text) {
            eprintln!("air: {}: {e}", path.display());
            return ExitCode::from(2);
        }
        println!(
            "air: {} scenes, baseline written to {}",
            files.len(),
            path.display()
        );
        return ExitCode::SUCCESS;
    }
    let side_note = if better > 0 {
        format!(", {better} from the baseline gone (--accept to drop them)")
    } else {
        String::new()
    };
    println!(
        "air: {} scenes, {new} new under {air} px, {known} known{side_note}",
        files.len()
    );
    if new > 0 {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}
