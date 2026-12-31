//! Open, press and read PDF tabs through the same watches as a window.
use super::super::Core;
use super::super::state_harness::{StateClient, core_with, settle, settle_until};
use cellix_render::{Bounds, Paint};
use cellix_wire::{Input, Key, Mods, MouseKind, ServerMsg};

fn paper() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core_with(&[("note.txt", "This stays here.")]);
    let path = dir.path().join("manual.pdf");
    std::fs::write(
        &path,
        cellix_doc::pdf::text_pages(&[
            vec![(36., 78., 20., "First sheet")],
            vec![(36., 78., 20., "Second sheet")],
            vec![(36., 78., 20., "Third sheet")],
        ]),
    )
    .unwrap();
    core.app_mut().open(&path).unwrap();
    (dir, core)
}

fn picture(c: &StateClient) -> Option<(u64, Bounds)> {
    c.grid.paint.iter().find_map(|p| match p {
        Paint::Image { bitmap, bounds, .. } => Some((bitmap.id, *bounds)),
        _ => None,
    })
}

fn press(c: &mut StateClient, kind: MouseKind, x: f32, y: f32) {
    c.input(Input::Mouse {
        kind,
        x,
        y,
        steps: 1,
        mods: Default::default(),
    });
}

fn pick(c: &mut StateClient) {
    c.key(Key::Enter, false);
    c.input(Input::Key {
        key: Key::End,
        mods: Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    c.key(Key::Char('c'), true);
}

#[test]
fn a_state_pdf_tab_on_cells_reads_jumps_copies_and_never_edits_the_file() {
    let (dir, mut core) = paper();
    let path = dir.path().join("manual.pdf");
    let bytes = std::fs::read(&path).unwrap();
    let mut c = StateClient::attach(&mut core, (120, 32));
    settle(&mut core, &mut [&mut c]);
    if !c.grid.text().contains("Page 1 of 3") {
        c.press_tab("manual.pdf");
    }
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("First sheet")
    });
    assert!(
        c.grid.text().contains("PDF   Page 1 of 3"),
        "{}",
        c.grid.text()
    );
    c.key(Key::Right, false);
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("Second sheet")
    });
    pick(&mut c);
    assert_eq!(c.copied, ["Second sheet"], "{}", c.grid.text());
    c.key(Key::Esc, false);
    c.key(Key::End, false);
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("Third sheet")
    });
    c.typed("This must not go into a PDF");
    c.key(Key::Char('s'), true);
    assert!(c.grid.text().contains("never written"), "{}", c.grid.text());
    settle(&mut core, &mut [&mut c]);
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    assert!(c.said.iter().all(|m| !matches!(m, ServerMsg::Bitmap(_))));
    c.press_tab("note.txt");
    settle(&mut core, &mut [&mut c]);
    assert!(c.grid.text().contains("This stays here."));
    c.press_tab("manual.pdf");
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("Third sheet")
    });
    assert_eq!(c.frames, 0);
}

#[test]
fn a_state_pdf_scales_before_the_new_pixels_and_keeps_its_place_through_rebuild() {
    let (dir, mut core) = paper();
    let mut c =
        StateClient::attach_with_cell(&mut core, (120, 32), cellix_wire::MINOR, Some((8, 16)));
    settle(&mut core, &mut [&mut c]);
    if picture(&c).is_none() {
        c.press_tab("manual.pdf");
    }
    settle_until(&mut core, &mut [&mut c], |c| picture(c[0]).is_some());
    let first = picture(&c).unwrap();
    let y = (0..c.grid.height())
        .find(|y| c.grid.row_text(*y).contains("Fit"))
        .unwrap();
    let row = c.grid.row_text(y);
    let plus = row[..row.find("Fit").unwrap()].chars().count() as f32 - 3.;
    press(&mut c, MouseKind::Left, plus, y as f32);
    let old = picture(&c).unwrap();
    assert_eq!(old.0, first.0);
    assert!(old.1.w > first.1.w, "{}", c.grid.text());
    settle_until(&mut core, &mut [&mut c], |c| {
        picture(c[0]).is_some_and(|p| p.0 != first.0)
    });
    assert_eq!(picture(&c).unwrap().1, old.1);
    for _ in 0..60 {
        if c.grid.text().contains("Page 2 of 3") {
            break;
        }
        press(&mut c, MouseKind::ScrollDown, 60., 14.);
    }
    assert!(c.grid.text().contains("Page 2 of 3"), "{}", c.grid.text());
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("Page 2 of 3") && picture(c[0]).is_some()
    });
    press(&mut c, MouseKind::ScrollDown, 60., 14.);
    let (prior, place) = picture(&c).unwrap();
    pick(&mut c);
    assert_eq!(c.copied, ["Second sheet"]);
    let path = dir.path().join("manual.pdf");
    std::fs::write(
        &path,
        cellix_doc::pdf::text_pages(&[
            vec![(36., 78., 20., "Title")],
            vec![(36., 78., 20., "Revised sheet")],
            vec![(36., 78., 20., "Body")],
            vec![(36., 78., 20., "Appendix")],
        ]),
    )
    .unwrap();
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("Page 2 of 4") && picture(c[0]).is_some_and(|p| p.0 != prior)
    });
    assert_eq!(picture(&c).unwrap().1, place);
    c.key(Key::Char('c'), true);
    assert_eq!(c.copied, ["Second sheet"]);
    pick(&mut c);
    assert_eq!(c.copied, ["Second sheet", "Revised sheet"]);
    std::fs::remove_file(path).unwrap();
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("no longer here")
    });
    assert!(picture(&c).is_none());
}
