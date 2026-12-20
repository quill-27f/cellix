//! `cellix browser sweep`: one page at several sizes and colour schemes, a picture of each.
//! It is the verbs an agent can use one at a time (open, emulate, navigate, capture), run in a
//! row, so a cell that fails is reported alone and the others still come back.
use super::{save_to, send, write_private};
use cellix_wire::browser::{
    Action, Verb,
    computer::{Capture, Emulation, Input},
};
use serde_json::{Value, json};
use std::path::Path;

const SIZES: &str = "390x844,768x1024,1280x800";
const SCHEMES: &str = "light,dark";
/// The most pictures one sweep takes: each is a page load and a screenshot.
const MOST_CELLS: usize = 24;

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Cell {
    pub width: u32,
    pub height: u32,
    pub dark: bool,
}

impl Cell {
    fn name(&self) -> String {
        format!(
            "{}x{}-{}",
            self.width,
            self.height,
            if self.dark { "dark" } else { "light" }
        )
    }
}

pub(super) struct Plan {
    pub url: String,
    pub out: String,
    pub cells: Vec<Cell>,
}

pub(super) fn plan(url: &str, options: &[&str]) -> Result<Plan, String> {
    let (mut sizes, mut schemes, mut out) = (SIZES, SCHEMES, None);
    let mut options = options;
    while let [flag, value, rest @ ..] = options {
        match *flag {
            "--sizes" => sizes = value,
            "--schemes" => schemes = value,
            "--out" => out = Some(*value),
            _ => return Err(format!("Unknown sweep option {flag}")),
        }
        options = rest;
    }
    if !options.is_empty() {
        return Err("Missing sweep option value".into());
    }
    let out = out.ok_or("Say where the pictures go: --out DIR")?;
    cellix_wire::browser::site(url)?;
    let mut sized = Vec::new();
    for size in sizes.split(',') {
        let (w, h) = size
            .split_once('x')
            .ok_or("Sizes look like 390x844,1280x800")?;
        let pair: (u32, u32) = (
            w.parse().map_err(|_| "Sizes look like 390x844,1280x800")?,
            h.parse().map_err(|_| "Sizes look like 390x844,1280x800")?,
        );
        let check = Emulation::Viewport {
            width: pair.0,
            height: pair.1,
            dpr: 100,
            mobile: false,
            touch: false,
        };
        Input::Emulate { emulation: check }.validate()?;
        sized.push(pair);
    }
    let mut modes = Vec::new();
    for scheme in schemes.split(',') {
        modes.push(match scheme {
            "light" => false,
            "dark" => true,
            _ => return Err("Schemes are light and dark".into()),
        });
    }
    let cells: Vec<Cell> = sized
        .iter()
        .flat_map(|&(width, height)| {
            modes.iter().map(move |&dark| Cell {
                width,
                height,
                dark,
            })
        })
        .collect();
    if cells.is_empty() || cells.len() > MOST_CELLS {
        return Err(format!("A sweep takes 1 to {MOST_CELLS} pictures"));
    }
    Ok(Plan {
        url: url.into(),
        out: out.into(),
        cells,
    })
}

/// A phone-sized cell asks for a phone: touch, a mobile viewport and a 3x screen.
fn viewport(cell: &Cell) -> Emulation {
    let phone = cell.width <= 480;
    Emulation::Viewport {
        width: cell.width,
        height: cell.height,
        dpr: if phone { 300 } else { 100 },
        mobile: phone,
        touch: phone,
    }
}

fn computer(tab: Option<u64>, input: Input) -> Action {
    Action {
        tab,
        verb: Verb::Computer { input },
    }
}

/// What a cell needs, in order; the first that fails ends that cell only.
fn steps(tab: u64, cell: &Cell, url: &str) -> Vec<Action> {
    let t = Some(tab);
    vec![
        computer(
            t,
            Input::Emulate {
                emulation: viewport(cell),
            },
        ),
        computer(
            t,
            Input::Emulate {
                emulation: Emulation::ColorScheme { dark: cell.dark },
            },
        ),
        Action {
            tab: t,
            verb: Verb::Navigate { url: url.into() },
        },
        computer(
            t,
            Input::Capture {
                capture: Capture::Full,
            },
        ),
    ]
}

fn tab_number(answer: &str) -> Result<u64, String> {
    answer
        .strip_prefix("Tab ")
        .and_then(|n| n.split_whitespace().next())
        .and_then(|n| n.parse().ok())
        .ok_or_else(|| format!("Expected a tab number, got {answer:?}"))
}

/// Runs the plan through `act` (an action to the tab, and what it answered) and `write` (a
/// picture to a path). `interrupted` is asked between steps. Returns the manifest and whether
/// every cell and the clean-up worked: a reset or close that fails is in the manifest and fails
/// the sweep, as does an interruption.
pub(super) fn execute(
    plan: &Plan,
    act: &mut dyn FnMut(&Action) -> Result<String, String>,
    write: &mut dyn FnMut(&str, &str, &Action) -> Result<String, String>,
    interrupted: &dyn Fn() -> bool,
) -> Result<(Value, bool), String> {
    let opened = act(&Action {
        tab: None,
        verb: Verb::Open {
            url: plan.url.clone(),
        },
    })?;
    let tab = tab_number(&opened)?;
    let mut rows = Vec::new();
    let mut all = true;
    let mut stopped = false;
    'cells: for cell in &plan.cells {
        let name = format!("{}x{}", cell.width, cell.height);
        let scheme = if cell.dark { "dark" } else { "light" };
        let file = format!("{}/{}.png", plan.out.trim_end_matches('/'), cell.name());
        let mut result = Ok(String::new());
        for action in steps(tab, cell, &plan.url) {
            if interrupted() {
                stopped = true;
                break 'cells;
            }
            let last = matches!(
                action.verb,
                Verb::Computer {
                    input: Input::Capture { .. }
                }
            );
            result = act(&action).and_then(|output| {
                if last {
                    write(&file, &output, &action)
                } else {
                    Ok(output)
                }
            });
            if result.is_err() {
                break;
            }
        }
        all &= result.is_ok();
        rows.push(match result {
            Ok(line) => {
                // The whole page is as wide as its content, so a picture wider than the size
                // asked for is horizontal overflow, which a phone-mode page hides from itself.
                let wide = picture_width(&line);
                json!({
                    "size": name, "scheme": scheme, "file": file, "ok": true, "picture": line,
                    "page_width": wide,
                    "overflows": wide.is_some_and(|w| w > cell.width),
                })
            }
            Err(reason) => json!({
                "size": name, "scheme": scheme, "ok": false, "error": reason,
            }),
        });
    }
    // The tab goes back to how it was, and is closed: it was opened for the sweep. This runs
    // after an interruption too, and a step of it that fails is said so, not swallowed.
    let mut cleanup = Vec::new();
    let reset = computer(
        Some(tab),
        Input::Emulate {
            emulation: Emulation::Reset,
        },
    );
    if let Err(e) = act(&reset) {
        cleanup.push(format!("Could not clear the emulation on tab {tab}: {e}"));
    }
    let close = Action {
        tab: Some(tab),
        verb: Verb::Close,
    };
    if let Err(e) = act(&close) {
        cleanup.push(format!("Could not close tab {tab}: {e}"));
    }
    let ok = all && !stopped && cleanup.is_empty();
    Ok((
        json!({
            "url": plan.url, "cells": rows, "ok": ok,
            "interrupted": stopped, "cleanup": cleanup,
        }),
        ok,
    ))
}

/// The width in CSS pixels in a picture's line: `path  600 × 1200 CSS px  (...)`.
fn picture_width(line: &str) -> Option<u32> {
    let (_, rest) = line.split_once("  ")?;
    rest.split(" × ").next()?.trim().parse().ok()
}

/// Counts a Ctrl+C or termination request. The first stops the sweep between steps so it can
/// tidy up; a second means it is stuck in a wait, and ends the command now.
fn interrupt_again(count: &std::sync::atomic::AtomicU8) -> bool {
    count.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= 1
}

/// Set by Ctrl+C or a termination request; the sweep stops between steps and tidies up.
fn interrupt_flag() -> std::sync::Arc<std::sync::atomic::AtomicBool> {
    let flag = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    #[cfg(unix)]
    {
        let count = std::sync::Arc::new(std::sync::atomic::AtomicU8::new(0));
        for signal in [libc::SIGINT, libc::SIGTERM] {
            let (flag, count) = (flag.clone(), count.clone());
            // SAFETY: the handler stores to atomics, and writes and `_exit`s, which are
            // async-signal-safe.
            let _ = unsafe {
                signal_hook_registry::register(signal, move || {
                    flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    if interrupt_again(&count) {
                        let said = b"Sweep stopped; its tab may still be emulating or open\n";
                        libc::write(2, said.as_ptr().cast(), said.len());
                        libc::_exit(130);
                    }
                })
            };
        }
    }
    flag
}

pub(super) fn run(url: &str, options: &[&str]) -> Result<(), String> {
    let plan = plan(url, options)?;
    std::fs::create_dir_all(&plan.out).map_err(|e| format!("{}: {e}", plan.out))?;
    let flag = interrupt_flag();
    let (manifest, all) = execute(
        &plan,
        &mut |action| send(action),
        // A rerun into the same folder replaces its own pictures.
        &mut |path, output, action| save_to(path, output, action, true),
        &|| flag.load(std::sync::atomic::Ordering::SeqCst),
    )?;
    let file = Path::new(&plan.out).join("manifest.json");
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())?;
    write_private(&file.to_string_lossy(), text.as_bytes(), true)?;
    for row in manifest["cells"].as_array().into_iter().flatten() {
        match row["error"].as_str() {
            None => println!("{}", row["picture"].as_str().unwrap_or("")),
            Some(why) => eprintln!("{} {}: {why}", row["size"], row["scheme"]),
        }
    }
    for problem in manifest["cleanup"].as_array().into_iter().flatten() {
        eprintln!("{}", problem.as_str().unwrap_or(""));
    }
    println!("{}", file.display());
    if all {
        Ok(())
    } else if manifest["interrupted"] == true {
        Err(
            "Interrupted; the tab's emulation was cleared and the tab closed where it could be"
                .into(),
        )
    } else {
        Err("Something failed; the manifest says what".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Log = std::rc::Rc<std::cell::RefCell<Vec<String>>>;

    fn fake(fail_at: Option<(u32, bool)>) -> (Log, impl FnMut(&Action) -> Result<String, String>) {
        let log = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = log.clone();
        let mut size = (0, false);
        let act = move |action: &Action| -> Result<String, String> {
            seen.borrow_mut()
                .push(serde_json::to_string(&action.verb).unwrap());
            match &action.verb {
                Verb::Open { .. } => Ok("Tab 7".into()),
                Verb::Computer {
                    input:
                        Input::Emulate {
                            emulation: Emulation::Viewport { width, .. },
                        },
                } => {
                    size.0 = *width;
                    Ok("ok".into())
                }
                Verb::Computer {
                    input:
                        Input::Emulate {
                            emulation: Emulation::ColorScheme { dark },
                        },
                } => {
                    size.1 = *dark;
                    Ok("ok".into())
                }
                Verb::Navigate { .. } if Some(size) == fail_at => {
                    Err("The page did not load".into())
                }
                _ => Ok("png".into()),
            }
        };
        (log, act)
    }

    #[test]
    fn a_sweep_is_every_size_in_every_scheme_and_needs_somewhere_to_put_them() {
        let p = plan("http://localhost:3000/", &["--out", "shots"]).unwrap();
        assert_eq!(p.cells.len(), 6);
        assert_eq!(
            p.cells[0],
            Cell {
                width: 390,
                height: 844,
                dark: false
            }
        );
        assert_eq!(p.cells[1].name(), "390x844-dark");
        for bad in [
            &["--sizes", "390"][..],
            &["--out", "d", "--sizes", "0x10"],
            &["--out", "d", "--schemes", "sepia"],
            &["--out", "d", "--bogus", "x"],
            &[
                "--out",
                "d",
                "--sizes",
                "100x100,200x200,300x300,400x400,500x500,600x600,700x700,800x800,900x900,1000x1000,1100x1100,1200x1200,1300x1300",
                "--schemes",
                "light,dark",
            ],
        ] {
            assert!(plan("http://localhost:3000/", bad).is_err(), "{bad:?}");
        }
        assert!(plan("http://localhost:3000/", &[]).is_err());
        assert!(plan("https://login.example.com/", &["--out", "d"]).is_err());
    }

    #[test]
    fn a_failed_cell_is_reported_alone_and_the_tab_is_left_clean() {
        let p = plan(
            "http://localhost:3000/",
            &["--out", "shots", "--sizes", "390x844,1280x800"],
        )
        .unwrap();
        let (log, mut act) = fake(Some((390, true)));
        let mut written = Vec::new();
        let (manifest, all) = execute(
            &p,
            &mut act,
            &mut |path, _, _| {
                written.push(path.to_string());
                Ok(format!("{path}  400 × 900 CSS px  (400 × 900 PNG)"))
            },
            &|| false,
        )
        .unwrap();
        assert!(!all);
        assert_eq!(
            written,
            [
                "shots/390x844-light.png",
                "shots/1280x800-light.png",
                "shots/1280x800-dark.png"
            ]
        );
        let cells = manifest["cells"].as_array().unwrap();
        assert_eq!(cells.len(), 4);
        // A picture wider than the size asked for is overflow; one as wide is not.
        let wide: Vec<_> = cells.iter().filter(|c| c["overflows"] == true).collect();
        assert!(wide.iter().all(|c| c["size"] == "390x844"), "{wide:?}");
        assert!(!wide.is_empty());
        assert!(
            cells
                .iter()
                .any(|c| c["size"] == "1280x800" && c["overflows"] == false)
        );
        let failed: Vec<_> = cells.iter().filter(|c| c["ok"] == false).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0]["size"], "390x844");
        assert_eq!(failed[0]["scheme"], "dark");
        assert_eq!(failed[0]["error"], "The page did not load");
        let log = log.borrow();
        let n = log.len();
        assert!(
            log[n - 2].contains("reset"),
            "emulation is cleared: {log:?}"
        );
        assert!(
            log[n - 1].contains("close"),
            "the sweep's tab is closed: {log:?}"
        );
        assert!(log[0].contains("open"));
        // A phone is asked for as a phone; a desktop is not.
        assert!(log[1].contains("\"mobile\":true") && log[1].contains("\"dpr\":300"));
        assert!(
            log.iter()
                .any(|l| l.contains("\"width\":1280") && l.contains("\"mobile\":false"))
        );
    }

    #[test]
    fn a_sweep_whose_page_cannot_open_takes_no_pictures() {
        let p = plan("http://localhost:3000/", &["--out", "shots"]).unwrap();
        let mut act = |_: &Action| Err::<String, _>("Open this workspace in Cellix first".into());
        let r = execute(&p, &mut act, &mut |_, _, _| unreachable!(), &|| false);
        assert_eq!(r.unwrap_err(), "Open this workspace in Cellix first");
    }

    #[test]
    fn a_reset_or_close_that_fails_is_reported_and_fails_the_sweep() {
        let p = plan(
            "http://localhost:3000/",
            &["--out", "shots", "--sizes", "390x844", "--schemes", "light"],
        )
        .unwrap();
        let mut act = |action: &Action| -> Result<String, String> {
            match &action.verb {
                Verb::Open { .. } => Ok("Tab 3".into()),
                Verb::Close => Err("the tab would not close".into()),
                Verb::Computer {
                    input:
                        Input::Emulate {
                            emulation: Emulation::Reset,
                        },
                } => Err("the reset was refused".into()),
                _ => Ok("png".into()),
            }
        };
        let (manifest, ok) = execute(&p, &mut act, &mut |p, _, _| Ok(p.into()), &|| false).unwrap();
        assert!(
            !ok,
            "every picture came back, but the tab was left emulating"
        );
        assert_eq!(manifest["ok"], false);
        let cleanup = manifest["cleanup"].as_array().unwrap();
        assert_eq!(cleanup.len(), 2, "{cleanup:?}");
        assert!(
            cleanup[0]
                .as_str()
                .unwrap()
                .contains("clear the emulation on tab 3")
        );
        assert!(cleanup[1].as_str().unwrap().contains("close tab 3"));
    }

    #[test]
    fn ctrl_c_stops_the_sweep_and_still_resets_and_closes_the_tab() {
        let p = plan("http://localhost:3000/", &["--out", "shots"]).unwrap();
        let (log, mut act) = fake(None);
        let asked = std::cell::Cell::new(0);
        let (manifest, ok) = execute(
            &p,
            &mut act,
            &mut |p, _, _| Ok(p.into()),
            // Pressed during the second cell's first step.
            &|| {
                asked.set(asked.get() + 1);
                asked.get() > 5
            },
        )
        .unwrap();
        assert!(!ok);
        assert_eq!(manifest["interrupted"], true);
        assert!(
            manifest["cells"].as_array().unwrap().len() < 6,
            "it stopped early"
        );
        let log = log.borrow();
        let n = log.len();
        assert!(
            log[n - 2].contains("reset") && log[n - 1].contains("close"),
            "{log:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn files_are_replaced_never_followed_and_a_rerun_does_not_fail() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let victim = dir.path().join("victim.txt");
        std::fs::write(&victim, "keep me").unwrap();
        let manifest = dir.path().join("manifest.json");
        symlink(&victim, &manifest).unwrap();
        write_private(manifest.to_str().unwrap(), b"{}", true).unwrap();
        assert_eq!(std::fs::read_to_string(&victim).unwrap(), "keep me");
        assert!(
            !std::fs::symlink_metadata(&manifest)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        // The same picture twice, as a rerun into the same folder.
        let png = {
            let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
            bytes.extend([
                0, 0, 0, 13, b'I', b'H', b'D', b'R', 0, 0, 1, 134, 0, 0, 3, 76,
            ]);
            base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)
        };
        let path = dir.path().join("390x844-light.png");
        let action = Action {
            tab: None,
            verb: Verb::Screenshot,
        };
        for _ in 0..2 {
            save_to(path.to_str().unwrap(), &png, &action, true).unwrap();
        }
        assert!(
            save_to(path.to_str().unwrap(), &png, &action, false).is_err(),
            "one picture alone is still never overwritten"
        );
        assert_eq!(
            std::fs::read_dir(dir.path()).unwrap().count(),
            3,
            "no partial files left"
        );
    }

    #[test]
    fn a_second_ctrl_c_ends_a_sweep_that_is_stuck_in_a_wait() {
        let count = std::sync::atomic::AtomicU8::new(0);
        assert!(!interrupt_again(&count), "the first lets the sweep tidy up");
        assert!(interrupt_again(&count), "the second ends the command");
        assert!(interrupt_again(&count));
    }
}
