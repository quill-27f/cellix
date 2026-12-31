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

#[test]
fn state_images_open_beside_the_file_and_binaries_say_what_they_are() {
    use super::super::state_harness::press_word;
    use cellix_components::state::window::Hit;
    let (dir, mut core) = core_with(&[("notes.txt", "Here are the results.")]);
    let img = image::RgbImage::from_pixel(120, 80, image::Rgb([21, 45, 91]));
    let names = ["loss.png", "more.JPEG", "figure.gif", "next.webp"];
    for name in names {
        image::DynamicImage::ImageRgb8(img.clone())
            .save(dir.path().join(name))
            .unwrap();
    }
    std::fs::write(dir.path().join("best.pt"), [0xff, 0xfe, 0x00, 0xff]).unwrap();
    let mut c =
        StateClient::attach_with_cell(&mut core, (150, 42), cellix_wire::MINOR, Some((8, 16)));
    let mut other = StateClient::attach(&mut core, (150, 42));
    settle_until(&mut core, &mut [&mut c, &mut other], |c| {
        c.iter().all(|w| w.grid.text().contains("loss.png"))
    });
    let mut last = None;
    // Act on the close button in the picture still on the screen.
    let close = |c: &mut StateClient, id| {
        let (x, y) = (0..c.grid.height())
            .find_map(|y| {
                (0..c.grid.width())
                    .find(|&x| c.state.window.hit(x, y) == Some(Hit::PreviewClose(id)))
                    .map(|x| (x, y))
            })
            .expect("the Preview tab's close button");
        press(c, MouseKind::Left, x as f32, y as f32);
    };
    for name in names {
        // The next shell and grid may also arrive before presentation.
        c.hold_picture = name == "figure.gif";
        press_word(&mut c, name);
        if name == "more.JPEG" {
            // The new image request is ahead of this old press on the wire.
            close(&mut c, last.unwrap());
        }
        settle_until(&mut core, &mut [&mut c, &mut other], |c| {
            c[0].state
                .replica
                .shell
                .preview
                .as_ref()
                .is_some_and(|p| p.label == name)
                && picture(c[0]).is_some()
        });
        assert_eq!(c.label_of_active().as_deref(), Some("notes.txt"));
        assert_eq!(c.state.replica.shell.tabs.len(), 1);
        assert!(c.grid.text().contains("Here are the results."));
        assert!(c.grid.text().contains("Preview"), "{}", c.grid.text());
        let id = c.state.replica.shell.preview.as_ref().unwrap().id;
        if c.hold_picture {
            close(&mut c, id);
            c.hold_picture = false;
            settle(&mut core, &mut [&mut c]);
            assert_eq!(
                c.state.replica.shell.preview.as_ref().map(|p| p.id),
                Some(id)
            );
            assert!(
                c.grid.text().contains("preview changed"),
                "{}",
                c.grid.text()
            );
        }
        assert_ne!(last, Some(id));
        last = Some(id);
        assert!(other.state.replica.shell.preview.is_none());
    }
    press_word(&mut c, "best.pt");
    settle(&mut core, &mut [&mut c]);
    assert!(c.grid.text().contains("binary file"), "{}", c.grid.text());
    close(&mut c, last.unwrap());
    settle(&mut core, &mut [&mut c]);
    assert!(c.state.replica.shell.preview.is_none());
    assert!(picture(&c).is_none());
    assert!(!c.state.window.side.open);
    assert_eq!(c.label_of_active().as_deref(), Some("notes.txt"));
    assert!(c.state.replica.preview(last.unwrap()).is_none());
    press_word(&mut other, "loss.png");
    settle_until(&mut core, &mut [&mut other], |c| {
        c[0].grid.text().contains("120 x 80 pixels")
    });
    assert!(other.grid.text().contains("Image ready:"));
    assert!(!other.said.iter().any(|m| matches!(m, ServerMsg::Bitmap(_))));
}

#[test]
fn the_state_image_opened_at_start_pans_zooms_and_follows_the_file_on_disk() {
    let (dir, mut core) = core_with(&[("notes.txt", "A caption")]);
    let path = dir.path().join("photo.png");
    let write = |color| {
        image::RgbImage::from_pixel(800, 900, image::Rgb(color))
            .save(&path)
            .unwrap();
    };
    write([21, 45, 91]);
    core.app_mut().open(&path).unwrap();
    let mut c =
        StateClient::attach_with_cell(&mut core, (150, 42), cellix_wire::MINOR, Some((8, 16)));
    settle(&mut core, &mut [&mut c]);
    assert!(c.state.replica.shell.preview.is_some(), "{}", c.grid.text());
    settle_until(&mut core, &mut [&mut c], |c| picture(c[0]).is_some());
    let first = picture(&c).unwrap();
    let y = (0..c.grid.height())
        .find(|y| c.grid.row_text(*y).contains("Fit"))
        .unwrap();
    let row = c.grid.row_text(y);
    let plus = row[..row.find("Fit").unwrap()].chars().count() as f32 - 3.;
    press(&mut c, MouseKind::Left, plus, y as f32);
    let zoomed = picture(&c).unwrap();
    assert!(zoomed.1.w > first.1.w, "{}", c.grid.text());
    press(&mut c, MouseKind::Left, 125., 18.);
    press(&mut c, MouseKind::Drag, 118., 9.);
    press(&mut c, MouseKind::Up, 118., 9.);
    let panned = picture(&c).unwrap();
    assert!(panned.1.x < zoomed.1.x, "{panned:?} {zoomed:?}");
    settle_until(&mut core, &mut [&mut c], |c| {
        picture(c[0]).is_some_and(|p| p.0 != first.0)
    });
    let before = picture(&c).unwrap();
    write([11, 77, 188]);
    settle_until(&mut core, &mut [&mut c], |c| {
        picture(c[0]).is_some_and(|p| p.0 != before.0)
    });
    assert_eq!(picture(&c).unwrap().1, before.1);
    std::fs::remove_file(path).unwrap();
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("no longer here")
    });
    assert!(picture(&c).is_none());
    assert!(c.grid.text().contains("A caption"));
}

#[test]
fn the_preview_and_program_share_the_divider_and_the_picture_uses_the_whole_sheet() {
    use super::super::state_harness::press_word;
    use cellix_components::state::window::Hit;
    let (dir, mut core) = core_with(&[("notes.txt", "Results")]);
    image::RgbImage::from_pixel(120, 80, image::Rgb([21u8, 45, 91]))
        .save(dir.path().join("loss.png"))
        .unwrap();
    core.app_mut().start_stand_in("Stand-in", "echo ready; cat");
    let mut c =
        StateClient::attach_with_cell(&mut core, (150, 44), cellix_wire::MINOR, Some((19, 56)));
    c.measure = std::rc::Rc::new(cellix_render::FontMeasure::new(19, 56).with_type_row(40));
    settle_until(&mut core, &mut [&mut c], |c| {
        c[0].grid.text().contains("loss.png") && c[0].grid.text().contains("ready")
    });
    let program = c.state.window.side.active.unwrap();
    let beside = c.state.window.layout().side.unwrap();
    assert_eq!(
        (beside.divider.x, beside.body.x, beside.body.w),
        (95, 97, 52)
    );
    // Pixel windows can already have painted icons. Wait for this
    // image's own bitmap, then check that very picture's placement.
    let sheet = |c: &StateClient| {
        let held = &c.state.replica;
        let id = held.shell.preview.as_ref()?.id;
        let key = held.preview(id)?.rows.row(0)?.1.bitmap?;
        c.grid.paint.iter().find_map(|p| match p {
            Paint::Image { bitmap, bounds, .. } if bitmap.id == key => Some(*bounds),
            _ => None,
        })
    };
    press_word(&mut c, "loss.png");
    settle_until(&mut core, &mut [&mut c], |c| sheet(c[0]).is_some());
    let image = c.state.replica.shell.preview.as_ref().unwrap().id;
    let click = |c: &mut StateClient, hit| {
        let x = (0..c.grid.width())
            .find(|&x| c.state.window.hit(x, 0) == Some(hit))
            .unwrap_or_else(|| panic!("{hit:?} missing in {}", c.grid.text()));
        for kind in [MouseKind::Left, MouseKind::Up] {
            press(c, kind, x as f32 + 0.5, 0.5);
        }
    };
    let centered = |c: &StateClient, x| {
        let b = sheet(c).unwrap();
        assert!(
            (2 * b.x + b.w - cellix_render::units(x) * 2).abs() <= 2,
            "{b:?}"
        );
    };
    assert_eq!(c.state.window.layout().side, Some(beside));
    centered(&c, 123.5);
    click(&mut c, Hit::Program(program));
    assert_eq!(c.state.window.layout().side, Some(beside));
    assert_eq!(c.state.window.side.active, Some(program));
    click(&mut c, Hit::Preview(image));
    settle_until(&mut core, &mut [&mut c], |c| sheet(c[0]).is_some());
    assert_eq!(c.state.window.layout().side, Some(beside));
    centered(&c, 123.5);
    click(&mut c, Hit::MaximizeSide);
    settle_until(&mut core, &mut [&mut c], |c| sheet(c[0]).is_some());
    assert_eq!(c.state.window.layout().side.unwrap().divider.w, 0);
    centered(&c, 76.);
}
