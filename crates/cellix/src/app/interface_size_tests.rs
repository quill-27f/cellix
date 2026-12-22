//! Settings' Interface size: everything Cellix draws larger or smaller than the terminal's
//! own size, chosen on Appearance or a step at a time from the palette, kept for the machine
//! and handed to the terminal loop, which lays the whole window out again at that size.

use std::fs;

use cellix_input::{Command, Event, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::{Grid, Rect};
use tempfile::TempDir;

use super::App;
use crate::settings_page::Control;

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (120, 40));
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn click(app: &mut App, at: Rect) {
    for kind in [MouseKind::Left, MouseKind::Up] {
        app.handle(Event::Mouse(MouseEvent {
            kind,
            x: at.x + 2,
            y: at.y,
            fine_x: f32::from(at.x) + 2.5,
            fine_y: f32::from(at.y) + 0.5,
            mods: Mods::default(),
        }));
    }
}

fn place(app: &App, control: Control) -> Rect {
    let area = app.sheet_area();
    let page = app.settings_page.as_ref().expect("Settings is open");
    let spots = page.controls(area);
    spots
        .iter()
        .find(|(_, c)| *c == control)
        .map(|(rect, _)| *rect)
        .unwrap_or_else(|| panic!("{control:?} is on the page"))
}

/// Appearance has Interface size under Row height, its seven sizes in a row at the page's
/// right with 100% chosen until another is. A click on 125% chooses it, keeps it for the
/// machine and hands it to the terminal loop once; the page then shows 125% chosen.
#[test]
fn interface_size_is_chosen_on_appearance() {
    let (_dir, mut app) = project();
    app.run(Command::OpenSettings);
    let text = screen(&app).text();
    assert!(text.contains("Interface size"), "{text}");
    assert!(
        text.contains("Words, icons and code, larger or smaller than the terminal's."),
        "{text}"
    );
    for size in ["80%", "90%", "100%", "110%", "125%", "150%", "200%"] {
        assert!(text.contains(size), "{size} is offered:\n{text}");
    }
    let height = place(&app, Control::RowHeight("airy"));
    let larger = place(&app, Control::InterfaceSize(125));
    let smooth = place(&app, Control::SmoothScroll);
    assert!(larger.y > height.y, "under Row height");
    assert!(smooth.y > larger.y, "and over the switches");
    let smaller = place(&app, Control::InterfaceSize(80));
    assert_eq!(smaller.y, larger.y, "the sizes stand in one row");
    assert!(smaller.x < larger.x, "smallest first");
    assert_eq!(app.take_interface_size_change(), None, "nothing chosen yet");

    click(&mut app, larger);
    assert_eq!(app.settings.interface_size, Some(125));
    assert_eq!(app.take_interface_size_change(), Some(125));
    assert_eq!(app.take_interface_size_change(), None, "handed over once");
    // The chosen size is the one drawn as chosen: its track's fill stands behind it.
    let grid = screen(&app);
    let chosen = |spot: Rect| {
        let x = cellix_render::units(f32::from(spot.x) + f32::from(spot.w) / 2.0);
        let y = cellix_render::units(f32::from(spot.y) + 0.5);
        grid.paint.iter().any(|paint| {
            matches!(paint,
                cellix_render::Paint::Panel { bounds, fill: Some(_), border: None, .. }
                if (bounds.x..bounds.x + bounds.w).contains(&x)
                 && (bounds.y..bounds.y + bounds.h).contains(&y)
                 && bounds.w <= i32::from(spot.w) * cellix_render::UNIT
            )
        })
    };
    assert!(
        chosen(larger) && !chosen(smaller),
        "125% is drawn chosen, 80% isn't"
    );

    click(&mut app, smaller);
    assert_eq!(app.settings.interface_size, Some(80));
    assert_eq!(app.take_interface_size_change(), Some(80));
}

/// The palette's View: Larger Interface and Smaller Interface step through the sizes, and
/// Reset Interface Size goes back to the terminal's own. Past the ends nothing changes and
/// the bar says why.
#[test]
fn the_palette_steps_the_interface_size() {
    let (_dir, mut app) = project();
    let listed = |name: &str| {
        crate::palette::COMMANDS
            .iter()
            .any(|(label, _)| *label == name)
    };
    assert!(listed("View: Larger Interface"));
    assert!(listed("View: Smaller Interface"));
    assert!(listed("View: Reset Interface Size"));

    app.run(Command::LargerInterface);
    assert_eq!(app.take_interface_size_change(), Some(110));
    assert!(screen(&app).text().contains("Interface size 110%"));
    app.run(Command::LargerInterface);
    app.run(Command::LargerInterface);
    assert_eq!(app.take_interface_size_change(), Some(150));
    app.run(Command::LargerInterface);
    assert_eq!(app.take_interface_size_change(), Some(200));
    app.run(Command::LargerInterface);
    assert_eq!(
        app.take_interface_size_change(),
        None,
        "200% is the largest"
    );
    assert!(screen(&app).text().contains("200% is the largest"));

    app.run(Command::ResetInterfaceSize);
    assert_eq!(app.take_interface_size_change(), Some(100));
    assert!(screen(&app).text().contains("Interface size is 100% again"));
    app.run(Command::SmallerInterface);
    app.run(Command::SmallerInterface);
    assert_eq!(app.take_interface_size_change(), Some(80));
    app.run(Command::SmallerInterface);
    assert_eq!(
        app.take_interface_size_change(),
        None,
        "80% is the smallest"
    );
    assert_eq!(app.settings.interface_size, Some(80));
}

/// Searching Settings for "zoom" or "font" finds Interface size, as someone looking for it by
/// another name would type, and its sizes take a click there as on the page.
#[test]
fn searching_settings_for_zoom_finds_interface_size() {
    let (_dir, mut app) = project();
    app.run(Command::OpenSettings);
    for c in "zoom".chars() {
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Char(c))));
    }
    let grid = screen(&app);
    assert!(
        grid.paint.iter().any(|paint| matches!(paint,
            cellix_render::Paint::Text {text, ..} if text == "Interface size"
        )),
        "{}",
        grid.text()
    );
    let at = place(&app, Control::InterfaceSize(110));
    click(&mut app, at);
    assert_eq!(app.take_interface_size_change(), Some(110));
}

/// A size saved in settings is read back as the nearest one offered, and an unset one is
/// the terminal's own.
#[test]
fn a_saved_interface_size_is_one_offered() {
    use crate::settings::{interface_size_percent, interface_size_step};
    assert_eq!(interface_size_percent(None), 100);
    assert_eq!(interface_size_percent(Some(125)), 125);
    assert_eq!(interface_size_percent(Some(120)), 125, "the nearest");
    assert_eq!(interface_size_percent(Some(400)), 200);
    assert_eq!(interface_size_percent(Some(10)), 80);
    assert_eq!(interface_size_step(100, true), Some(110));
    assert_eq!(interface_size_step(100, false), Some(90));
    assert_eq!(interface_size_step(150, true), Some(200));
    assert_eq!(interface_size_step(200, true), None);
    assert_eq!(interface_size_step(80, false), None);
    let dir = tempfile::tempdir().unwrap();
    let cellix = dir.path().join(".cellix");
    fs::create_dir(&cellix).unwrap();
    fs::write(cellix.join("settings.json"), r#"{"interface_size": 125}"#).unwrap();
    let settings = crate::settings::Settings::load(dir.path());
    assert_eq!(settings.interface_size, Some(125));
}

#[test]
fn interface_size_keeps_settings_inside_the_sheet() {
    for width in [108, 260] {
        let (_dir, mut app) = project();
        app.run(Command::OpenSettings);
        for size in crate::settings::INTERFACE_SIZES {
            app.handle(Event::Resize(width * 100 / size, 7200 / size * 10 / 14));
            let area = app.sheet_area();
            let page = app.settings_page.as_ref().unwrap();
            let text = screen(&app).text();
            for label in [
                "Appearance",
                "Editor",
                "Integrations",
                "Keyboard",
                "Dark",
                "Light",
                "Row height",
                "Interface size",
            ] {
                assert!(
                    text.contains(label),
                    "{width} at {size}% lacks {label}\n{text}"
                );
            }
            for (r, control) in page.controls(area) {
                if r.h == 0 {
                    continue;
                }
                assert!(
                    r.x >= area.x && r.right() <= area.right() && r.bottom() <= area.bottom(),
                    "{control:?} at {r:?} in {area:?}"
                );
                assert_eq!(page.control_at(area, r.x, r.y), Some(control.clone()));
                assert_eq!(page.control_at(area, r.right() - 1, r.y), Some(control));
            }
            for percent in crate::settings::INTERFACE_SIZES {
                let r = place(&app, Control::InterfaceSize(percent));
                assert!(
                    r.h > 0 && text.contains(&format!("{percent}%")),
                    "{width} at {size}%\n{text}"
                );
                click(&mut app, r);
                assert_eq!(app.take_interface_size_change(), Some(percent));
            }
        }
    }
}

#[test]
fn the_old_110_percent_is_the_new_default_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("settings.json");
    for (old, new) in [
        (80, 80),
        (100, 90),
        (110, 100),
        (125, 110),
        (150, 125),
        (200, 200),
    ] {
        fs::write(
            &path,
            format!(r#"{{"interface_size":{old},"theme":"light"}}"#),
        )
        .unwrap();
        let load = || crate::settings::Settings::load_with(Some(&path), dir.path());
        assert_eq!(load().interface_size, Some(new));
        assert_eq!(load().interface_size, Some(new));
        assert_eq!(load().theme.as_deref(), Some("light"));
        crate::settings::Settings::store_in(&path, "interface_size", 110.into()).unwrap();
        assert_eq!(load().interface_size, Some(110));
    }
}

#[test]
fn font_picker_opens_on_the_current_choice() {
    use cellix_input::Key;
    let (_dir, mut app) = project();
    app.run(Command::OpenSettings);
    for expected in [14, 15, 15] {
        let field = place(&app, Control::FontSize);
        click(&mut app, field);
        if app.settings.code_font().points != expected {
            app.handle(Event::Key(KeyEvent::plain(Key::Down)));
        }
        app.handle(Event::Key(KeyEvent::plain(Key::Enter)));
        assert_eq!(app.take_font_change().unwrap().points, expected);
        assert!(screen(&app).text().contains(&format!("{expected} pt")));
    }
}

/// Settings' font pickers drop from the control that opened them, as VS Code's Settings'
/// dropdowns do: at its right edge, the field on the row under it, or, where the list
/// wouldn't fit under it, the list's last row on the row above it. They stood at the window's
/// top, over the page's own search, so the two read as two fields, ~600 px from Font family
/// (ui-expert, 0.39). In the shorter window Font size stands low, and its list goes above.
/// Each lists 8 rows at most, is as wide as its words need, not the palette's 64 columns, and
/// its control's button has the field's line while it's open, and only then.
#[test]
fn settings_font_pickers_drop_from_their_control() {
    use super::Overlay;
    // Its button, on its row and in its place, with the line the picker's field has.
    let ringed = |app: &App, at: Rect| {
        let focus = app.view.theme.focus;
        let unit = cellix_render::UNIT;
        screen(app).paint.iter().any(|paint| {
            matches!(paint, cellix_render::Paint::Panel { bounds, border: Some(b), .. }
                if *b == focus
                    && bounds.y >= i32::from(at.y) * unit
                    && bounds.y < i32::from(at.bottom()) * unit
                    && bounds.x >= i32::from(at.x) * unit
                    && bounds.x + bounds.w <= i32::from(at.right() + 1) * unit)
        })
    };
    for (rows, control, hint, above) in [
        (48, Control::FontFamily, "Choose a monospace font", false),
        (48, Control::FontSize, "Font size in points", false),
        (34, Control::FontSize, "Font size in points", true),
    ] {
        let (dir, _) = project();
        let mut app = App::new(dir.path().to_path_buf(), (120, rows));
        app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 36)));
        app.run(Command::OpenSettings);
        let at = place(&app, control.clone());
        assert!(!ringed(&app, at), "no ring before");
        click(&mut app, at);
        let Overlay::Palette(palette) = &app.view.overlay else {
            panic!("{control:?} opens its picker");
        };
        let shown = palette.shown(app.palette_screen());
        let row = screen(&app).row_text(shown.y);
        assert!(row.contains(hint), "its field first: {row:?}");
        assert_eq!(shown.right(), at.right(), "at {control:?}'s right edge");
        let under = shown.y == at.bottom();
        let over = shown.bottom() == at.y;
        assert!(
            under || over,
            "{control:?} at {at:?}, its picker at {shown:?}"
        );
        assert_eq!(
            over, above,
            "{control:?} at {at:?} in {rows} rows: {shown:?}"
        );
        assert!(shown.bottom() <= app.sheet_area().bottom(), "{shown:?}");
        assert!(
            shown.h <= 8 + 2,
            "8 rows at most under its field: {shown:?}"
        );
        if control == Control::FontSize {
            let need = (hint.len() as u16 + 6).max(at.w);
            assert_eq!(shown.w, need, "as wide as its hint needs");
        }
        assert!(ringed(&app, at), "{control:?} lit while its picker is open");
        app.handle(Event::Key(KeyEvent::plain(cellix_input::Key::Esc)));
        assert!(!ringed(&app, at), "and not once it's closed");
    }
}

#[test]
fn appearance_explains_the_fonts_on_cells_and_the_pixel_fallback() {
    let (dir, mut app) = project();
    app.run(Command::OpenSettings);
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        text.contains("Font family") && text.contains("Font size") && text.contains("14 pt"),
        "{text}"
    );
    assert!(grid.paint.iter().any(|paint| matches!(paint, cellix_render::Paint::Text { text,.. } if text=="JetBrainsMono Nerd Font")));
    app.set_measure(std::rc::Rc::new(cellix_render::CellMeasure));
    let text = screen(&app).text();
    assert!(
        text.contains("Your terminal sets the font and its size."),
        "{text}"
    );
    assert!(
        !app.settings_page
            .as_ref()
            .unwrap()
            .controls(app.sheet_area())
            .iter()
            .any(|(_, c)| matches!(c, Control::FontFamily | Control::FontSize))
    );
    fs::create_dir_all(dir.path().join(".cellix")).unwrap();
    fs::write(
        dir.path().join(".cellix/settings.json"),
        r#"{"font_family":"Missing Mono 1234","font_size":18}"#,
    )
    .unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (140, 48));
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(19, 56).with_type_row(40),
    ));
    app.run(Command::OpenSettings);
    let grid = screen(&app);
    let text = grid.text();
    assert!(
        grid.paint.iter().any(|paint| matches!(paint, cellix_render::Paint::Text { text,.. } if text=="Missing Mono 1234"))
            && text.contains("JetBrainsMono Nerd Font")
            && text.contains("18 pt"),
        "{text}"
    );
}
