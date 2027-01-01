//! Open, press and read PDF tabs through the same watches as a window.
use super::super::Core;
use super::super::state_harness::{StateClient, core_with, settle, settle_until};
use crate::app::ask_tests::{given, runs, stand_in};
use cellix_render::{Bounds, Paint};
use cellix_wire::{Input, Key, Mods, MouseKind, ServerMsg};

fn paper() -> (tempfile::TempDir, Core) {
    let (dir, mut core) = core_with(&[("note.txt", "This stays here.")]);
    // As the workspace names it, so its place in the project is its name.
    let path = dir.path().canonicalize().unwrap().join("manual.pdf");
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

fn word(c: &StateClient, words: &str) -> (f32, f32) {
    (0..c.grid.height())
        .find_map(|y| {
            let row = c.grid.row_text(y);
            let at = row.find(words)?;
            Some((row[..at].chars().count() as f32 + 0.5, f32::from(y) + 0.5))
        })
        .unwrap_or_else(|| panic!("no {words}: {}", c.grid.text()))
}

fn click(c: &mut StateClient, words: &str) {
    let (x, y) = word(c, words);
    press(c, MouseKind::Left, x, y);
    press(c, MouseKind::Up, x, y);
}

/// Words picked on a page take a comment from the button beside them. Its place is kept outside
/// the PDF, drawn in every window that shows it, and gone to from its card and by name.
#[test]
fn a_state_window_comments_on_a_pdfs_words_and_keeps_their_place() {
    let (dir, mut core) = paper();
    let root = dir.path().canonicalize().unwrap();
    let path = root.join("manual.pdf");
    let bytes = std::fs::read(&path).unwrap();
    let mut a =
        StateClient::attach_with_cell(&mut core, (140, 40), cellix_wire::MINOR, Some((8, 16)));
    let mut b = StateClient::attach(&mut core, (120, 32));
    settle(&mut core, &mut [&mut a, &mut b]);
    for c in [&mut a, &mut b] {
        if !c.grid.text().contains("Page 1 of 3") {
            c.press_tab("manual.pdf");
        }
    }
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        picture(c[0]).is_some()
    });
    // A bare caret picks nothing, so nothing is offered; a selection is.
    a.key(Key::Enter, false);
    a.draw();
    assert!(!a.grid.text().contains(" Comment "), "{}", a.grid.text());
    a.input(Input::Key {
        key: Key::End,
        mods: Mods {
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.draw();
    click(&mut a, "Comment (Alt");
    a.draw();
    assert!(a.grid.text().contains("First sheet"), "{}", a.grid.text());
    a.typed("Say why");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| {
            let id = c.state.window.active().unwrap();
            (c.state.replica.preview_marks(id)).is_some_and(|m| m.len() == 1)
        })
    });
    let kept = crate::pdf_anchors::load(&root, &path).unwrap();
    assert_eq!(kept.len(), 1);
    assert_eq!((kept[0].page, kept[0].quote.as_str()), (1, "First sheet"));
    assert_eq!(kept[0].comment, "Say why");
    let shown = a.state.replica.comments.as_ref().unwrap();
    let thread = &shown.threads[0].thread;
    assert_eq!((thread.file.as_str(), thread.line), ("manual.pdf", 1));
    assert_eq!(
        (thread.quote.as_str(), kept[0].thread),
        ("First sheet", Some(thread.id))
    );
    assert_eq!(a.state.window.lit_comment(), Some(thread.id), "in hand");
    assert_eq!(
        b.state.window.lit_comment(),
        None,
        "where it was written alone"
    );
    // The page whole, from the other window on cells, on its second page.
    b.key(Key::Right, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[1].grid.text().contains("Second sheet")
    });
    b.key(Key::Char('p'), true);
    b.typed(">Comment: The Page in View");
    b.key(Key::Enter, false);
    b.draw();
    assert!(
        b.grid.text().contains("Page 2 of manual.pdf"),
        "{}",
        b.grid.text()
    );
    b.typed("All of it");
    b.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        let id = c[0].state.window.active().unwrap();
        (c[0].state.replica.preview_marks(id)).is_some_and(|m| m.len() == 2)
    });
    // By name, each place in turn, in the first window.
    for (at, said) in [
        ("Page 2 of 3: All of it", "Next"),
        ("Page 1 of 3: Say why", "Previous"),
    ] {
        a.key(Key::Char('p'), true);
        a.typed(&format!(">Comments: Go to {said} Place"));
        a.key(Key::Enter, false);
        a.draw();
        assert!(a.grid.text().contains(at), "{at}: {}", a.grid.text());
    }
    assert_eq!(
        std::fs::read(&path).unwrap(),
        bytes,
        "the PDF is never written"
    );
}

/// By line, and round again at the ends, as today's window goes.
#[test]
fn a_state_window_steps_through_the_comments_of_its_file() {
    let (_dir, mut core) = core_with(&[("a.txt", "one\ntwo\nthree\nfour\n")]);
    let mut a = StateClient::attach(&mut core, (140, 32));
    settle(&mut core, &mut [&mut a]);
    for (down, said) in [(2, "later"), (0, "first")] {
        a.key(Key::Home, true);
        for _ in 0..down {
            a.key(Key::Down, false);
        }
        a.input(Input::Key {
            key: Key::Char('c'),
            mods: Mods {
                alt: true,
                ..Default::default()
            },
            repeat: false,
        });
        a.typed(said);
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        a.key(Key::Esc, false);
    }
    let shown = a.state.replica.comments.as_ref().unwrap();
    assert_eq!(shown.threads.len(), 2, "{}", a.grid.text());
    a.key(Key::Home, true);
    let caret = |a: &StateClient| {
        let foot = a.grid.row_text(31);
        let at = foot.find("Ln ").unwrap_or_else(|| panic!("{foot}"));
        foot[at..].split(',').next().unwrap().to_string()
    };
    let mut seen = Vec::new();
    for name in ["Next", "Next", "Next", "Previous"] {
        a.key(Key::Char('p'), true);
        a.typed(&format!(">Comments: {name} Comment"));
        a.key(Key::Enter, false);
        settle(&mut core, &mut [&mut a]);
        a.draw();
        assert!(a.grid.text().contains(" of 2"), "{}", a.grid.text());
        seen.push(caret(&a));
    }
    assert_eq!(seen[0], seen[2], "round again");
    assert_eq!(seen[1], seen[3]);
    assert_ne!(seen[0], seen[1]);
}

const SAID: &[&str] = &[
    r#"{"type":"system","subtype":"init","session_id":"side-1","cwd":"/p"}"#,
    r#"{"type":"result","subtype":"success","is_error":false,"result":"It opens the manual (p. 1)."}"#,
];

fn ask_by_name(c: &mut StateClient) {
    c.key(Key::Char('p'), true);
    c.typed(">Document: Ask About the Page in View");
    c.key(Key::Enter, false);
    c.draw();
}

/// The agent is given the page's words, read on the host, and the answer is kept in the
/// document's Notes. Picked words are what it's about; a region goes as its picture.
#[test]
fn a_state_window_asks_about_a_pdfs_words_region_and_page() {
    let (dir, mut core) = paper();
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("bin")).unwrap();
    stand_in(&root, "claude", SAID);
    core.app_mut().check_programs_for_test(&root.join("bin"));
    let mut a =
        StateClient::attach_with_cell(&mut core, (140, 40), cellix_wire::MINOR, Some((8, 16)));
    settle(&mut core, &mut [&mut a]);
    if !a.grid.text().contains("Page 1 of 3") {
        a.press_tab("manual.pdf");
    }
    settle_until(&mut core, &mut [&mut a], |c| picture(c[0]).is_some());
    let shift = Mods {
        shift: true,
        ..Default::default()
    };
    // Words, from the button beside them.
    a.key(Key::Enter, false);
    a.input(Input::Key {
        key: Key::End,
        mods: shift,
        repeat: false,
    });
    a.draw();
    click(&mut a, "Ask (Alt");
    settle(&mut core, &mut [&mut a]);
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("on manual.pdf, page 1"), "{text}");
    click(&mut a, "Preview");
    a.draw();
    let text = a.grid.text();
    assert!(text.contains("Quoted words: First sheet"), "{text}");
    assert!(
        text.contains("The whole page, as the agent gets it"),
        "{text}"
    );
    assert_eq!(runs(&root, "claude"), 0, "previewing sends nothing");
    click(&mut a, "Back");
    a.typed("What is it?");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Keep in Notes")
    });
    let (_, prompt) = given(&root, "claude", 1);
    assert!(prompt.contains("⟦First sheet⟧: What is it?"), "{prompt}");
    assert!(prompt.contains("the reader is on page 1"), "{prompt}");
    click(&mut a, "Keep in Notes");
    settle_until(&mut core, &mut [&mut a], |c| {
        (c[0].state.window.said.as_deref()) == Some("Kept in manual.pdf's Document Notes")
    });
    a.draw();
    assert!(
        !a.grid.text().contains("Keep in Notes"),
        "{}",
        a.grid.text()
    );
    let note = crate::notes::file(&root, &root.join("manual.pdf"));
    let kept = std::fs::read_to_string(note).unwrap();
    assert!(
        kept.contains("## Page 1: What is it?\n\n> First sheet\n\nIt opens the manual (p. 1)."),
        "{kept}"
    );

    // A region, marked by keys: its picture goes along.
    a.input(Input::Key {
        key: Key::Char('r'),
        mods: Mods {
            alt: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.key(Key::Enter, false);
    a.draw();
    click(&mut a, "Ask (Alt");
    settle(&mut core, &mut [&mut a]);
    a.typed("And this?");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        c[0].grid.text().contains("Keep in Notes")
    });
    let (_, prompt) = given(&root, "claude", 2);
    assert!(prompt.contains("⟦a region on page 1⟧"), "{prompt}");
    let at = prompt.find(".cellix/ask/manual-p1-").expect(&prompt);
    let name = prompt[at..].split_whitespace().next().unwrap();
    let png = std::fs::read(root.join(name)).unwrap();
    assert!(png.starts_with(b"\x89PNG"), "a real picture");

    // The answer as a comment, on the page.
    click(&mut a, "Make a Comment");
    settle_until(&mut core, &mut [&mut a], |c| {
        let shown = c[0].state.replica.comments.as_ref();
        shown.is_some_and(|s| s.threads.len() == 1)
    });
    let shown = a.state.replica.comments.as_ref().unwrap();
    let thread = &shown.threads[0].thread;
    assert_eq!((thread.file.as_str(), thread.line), ("manual.pdf", 1));
}

/// A scan has no words: Cellix says so itself, and runs no agent.
#[test]
fn a_scans_page_is_answered_without_an_agent_in_a_state_window() {
    let (dir, mut core) = core_with(&[("note.txt", "Here.")]);
    let root = dir.path().canonicalize().unwrap();
    std::fs::create_dir(root.join("bin")).unwrap();
    stand_in(&root, "claude", SAID);
    core.app_mut().check_programs_for_test(&root.join("bin"));
    let path = root.join("scanned.pdf");
    std::fs::write(&path, cellix_doc::pdf::scan_pages(1)).unwrap();
    core.app_mut().open(&path).unwrap();
    let mut a =
        StateClient::attach_with_cell(&mut core, (140, 40), cellix_wire::MINOR, Some((8, 16)));
    settle(&mut core, &mut [&mut a]);
    if !a.grid.text().contains("Page 1 of 1") {
        a.press_tab("scanned.pdf");
    }
    settle_until(&mut core, &mut [&mut a], |c| picture(c[0]).is_some());
    ask_by_name(&mut a);
    a.typed("What is it?");
    a.key(Key::Enter, false);
    settle_until(&mut core, &mut [&mut a], |c| {
        // Its words come before its end does, which names who answered.
        let text = c[0].grid.text();
        text.contains("no text layer") && text.contains("Cellix") && !text.contains("Stop")
    });
    a.draw();
    let text = a.grid.text();
    assert!(
        text.contains("Cellix") && !text.contains("Follow Up"),
        "{text}"
    );
    assert_eq!(runs(&root, "claude"), 0);
}

#[test]
fn a_state_window_goes_between_a_papers_line_and_its_pdf() {
    use std::io::Write;
    let (dir, mut core) = core_with(&[(
        "paper.tex",
        "\\documentclass{article}\n\\begin{document}\nFirst words.\n\nSecond words.\n\\end{document}\n",
    )]);
    let root = dir.path().canonicalize().unwrap();
    let pdf = root.join("paper.pdf");
    let sheets = cellix_doc::pdf::text_pages(&[
        vec![(36., 78., 20., "First words.")],
        vec![(36., 78., 20., "Second words.")],
    ]);
    std::fs::write(&pdf, sheets).unwrap();
    core.app_mut().open(&root.join("paper.tex")).unwrap();
    core.app_mut().open(&pdf).unwrap();
    let mut a =
        StateClient::attach_with_cell(&mut core, (140, 40), cellix_wire::MINOR, Some((8, 16)));
    let mut b = StateClient::attach(&mut core, (120, 32));
    settle(&mut core, &mut [&mut a, &mut b]);
    let run = |a: &mut StateClient| {
        let command = cellix_input::Command::ShowInPdf;
        let state = &mut a.state;
        let out = (state.window).command(&mut state.replica, command, &cellix_render::CellMeasure);
        a.out(out.expect("a way to run it"));
    };
    a.press_tab("paper.tex");
    settle(&mut core, &mut [&mut a, &mut b]);
    let other = b.label_of_active();
    // With no map beside the PDF there's nowhere to go, and it says what makes one.
    run(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    let said = a.state.window.said.clone().unwrap_or_default();
    assert!(said.contains("Build the PDF first"), "{said}");

    let map = format!(
        "SyncTeX Version:1\nInput:1:{}\nContent:\n!1\n{{1\nh1,3:2368143,5130977:0,0,0\n}}1\n\
         {{2\nh1,5:2368143,5130977:0,0,0\n}}2\n",
        root.join("paper.tex").display()
    );
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(map.as_bytes()).unwrap();
    std::fs::write(root.join("paper.synctex.gz"), gz.finish().unwrap()).unwrap();
    for _ in 0..4 {
        a.key(Key::Down, false);
    }
    run(&mut a);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("paper.pdf") && picture(c[0]).is_some()
    });
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Page 2 of 2")
    });
    assert_eq!(b.label_of_active(), other, "in the window that asked alone");

    // A click on the page goes back to the line it came from, in the file's own tab.
    settle(&mut core, &mut [&mut a, &mut b]);
    a.draw();
    let (_, bounds) = picture(&a).unwrap();
    let cells = |units: i32| units as f32 / cellix_render::units(1.) as f32;
    let (x, y) = (cells(bounds.x + bounds.w / 2), cells(bounds.y).max(1.) + 4.);
    press(&mut a, MouseKind::Left, x, y);
    press(&mut a, MouseKind::Up, x, y);
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].label_of_active().as_deref() == Some("paper.tex")
    });
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Ln 5, Col 1")
    });
}
