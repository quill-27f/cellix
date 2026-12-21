//! cellix-air measures in a 2x picture's pixels, and refuses a picture drawn at another scale.

use cellix_air::{Image, write_png};
use std::path::PathBuf;
use std::process::{Command, Output};

/// A folder of the test's own, with one scene: a word 3 px under a hairline, a finding at any
/// scale, drawn at `scale` as the `.scale` beside it says.
fn scene(name: &str, scale: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cellix-air-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut image = Image::new(400, 200, [27, 28, 32]);
    image.fill(20, 40, 380, 41, [58, 60, 66]);
    // Six letters of a few strokes each, as a renderer leaves a word.
    for i in 0..6 {
        let left = 60 + i * 14;
        image.fill(left, 44, left + 2, 62, [220, 222, 226]);
        image.fill(left, 44, left + 9, 46, [220, 222, 226]);
        image.fill(left + 7, 52, left + 9, 62, [220, 222, 226]);
    }
    write_png(&dir.join("desktop-scene.png"), &image).unwrap();
    if let Some(scale) = scale {
        std::fs::write(dir.join("desktop-scene.scale"), scale).unwrap();
    }
    dir
}

fn air(dir: &PathBuf, accept: bool) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cellix-air"));
    command.arg("--baseline").arg(dir.join("baseline.json"));
    if accept {
        command.arg("--accept");
    }
    command.arg(dir).output().unwrap()
}

/// Scenes taken on a locked Mac came out at 1x, and the check gave 43 findings that weren't
/// there (claude-2, 2026-12-21): such a picture is refused with why and what to do, nothing
/// is measured, and no baseline is written from it.
#[test]
fn air_refuses_a_picture_drawn_at_1x_and_says_why() {
    let dir = scene("1x", Some("1\n"));
    for accept in [false, true] {
        let out = air(&dir, accept);
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(2), "{said}");
        assert!(said.contains("desktop-scene.png: drawn at 1x"), "{said}");
        assert!(said.contains("2x"), "{said}");
        assert!(
            out.stdout.is_empty(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        assert!(!dir.join("baseline.json").exists());
    }
    // At 2x, or with no word of its scale (the tour's own pictures), it's measured.
    for scale in [Some("2\n"), None] {
        let dir = scene("2x", scale);
        let out = air(&dir, false);
        let said = String::from_utf8_lossy(&out.stdout);
        assert_eq!(out.status.code(), Some(1), "{said}");
        assert!(said.contains("air: 1 scenes, 1 new under 8 px"), "{said}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
