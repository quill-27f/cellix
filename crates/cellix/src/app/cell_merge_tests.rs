//! Cells merged and coloured from a table's menu, in a paper's `tabular` and on a Markdown
//! page, where the table becomes an HTML table to hold them. Driven through the app with the
//! pointer and the keys on the cell tier, and read off the file's text and the drawn grid:
//! a merged cell takes its columns with no line inside it, and a coloured one is that colour
//! from its line to its line.

use std::fs;

use cellix_doc::cells::{CellEdit, Shade};
use cellix_input::{Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;
use crate::theme::{KindColours, Theme};

const PAPER: &str = "\\documentclass{article}
\\usepackage{amsmath}
\\begin{document}
\\begin{tabular}{|l|c|r|}
    \\hline
    Model & Alpha & Beta \\\\
    \\hline
    Base & 12 & 34 \\\\
    Large & 56 & 78 \\\\
    \\hline
\\end{tabular}
\\end{document}
";

const PAGE: &str = "# Results

| Model | Alpha | Beta |
|-------|-------|------|
| Base  | 12    | 34   |
| Large | 56    | 78   |

After the table.
";

/// A file in a window 150 by 40, on the cell tier.
fn open(name: &str, text: &str) -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    fs::write(&path, text).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&path).unwrap();
    (dir, app)
}

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

/// Where the screen first shows `words`, right of the sidebar, whose folder's name is a
/// temporary one that can hold any of a table's numbers.
fn find(grid: &Grid, words: &str) -> (u16, u16) {
    const SIDEBAR: usize = 32;
    for y in 0..grid.height() {
        let row = grid.row_text(y);
        let past: String = row.chars().skip(SIDEBAR).collect();
        if let Some(i) = past.find(words) {
            return ((SIDEBAR + past[..i].chars().count()) as u16, y);
        }
    }
    panic!("{words:?} not on screen:\n{}", grid.text());
}

fn shows(app: &App, words: &str) -> bool {
    screen(app).text().contains(words)
}

fn mouse(kind: MouseKind, (x, y): (u16, u16), shift: bool) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    })
}

fn key(key: Key, shift: bool) -> Event {
    Event::Key(KeyEvent {
        key,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    })
}

/// Presses on one cell's words and lets go on another's, as a drag across a table does.
fn drag(app: &mut App, from: &str, to: &str) {
    let start = find(&screen(app), from);
    let end = find(&screen(app), to);
    app.handle(mouse(MouseKind::Left, start, false));
    app.handle(mouse(MouseKind::Drag, end, false));
    app.handle(mouse(MouseKind::Up, end, false));
}

/// Clicks one cell's words, and Shift+clicks another's.
fn shift_click(app: &mut App, from: &str, to: &str) {
    let start = find(&screen(app), from);
    app.handle(mouse(MouseKind::Left, start, false));
    app.handle(mouse(MouseKind::Up, start, false));
    let end = find(&screen(app), to);
    app.handle(mouse(MouseKind::Left, end, true));
    app.handle(mouse(MouseKind::Up, end, true));
}

/// Right-clicks the words of a cell, and picks an item of the menu; a path through a
/// submenu names each item on the way.
fn pick(app: &mut App, on: &str, items: &[&str]) {
    let at = find(&screen(app), on);
    app.handle(mouse(MouseKind::Right, at, false));
    for item in items {
        let at = find(&screen(app), item);
        app.handle(mouse(MouseKind::Left, at, false));
        app.handle(mouse(MouseKind::Up, at, false));
    }
}

/// The row of the screen that shows `words`, as it reads.
fn row_of(app: &App, words: &str) -> String {
    let grid = screen(app);
    grid.row_text(find(&grid, words).1)
}

/// What a cell's words stand on.
fn ground(app: &App, words: &str) -> cellix_render::Rgb {
    let grid = screen(app);
    let (x, y) = find(&grid, words);
    grid.cell(x, y).style.bg
}

fn undo(app: &mut App) {
    app.run(cellix_input::Command::Undo);
}

#[test]
fn a_papers_table_merges_cells_across_and_down_and_splits_them() {
    let (_dir, mut app) = open("paper.tex", PAPER);
    // Across a row: the cells' words become one cell's, centred over both columns, with no
    // line between them on the page.
    drag(&mut app, "Alpha", "Beta");
    pick(&mut app, "Alpha", &["Merge Cells"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("    Model & \\multicolumn{2}{c|}{Alpha Beta} \\\\"),
        "{text}"
    );
    assert!(
        text.contains("    Base & 12 & 34 \\\\"),
        "the rest as it was: {text}"
    );
    let row = row_of(&app, "Alpha Beta");
    let after = &row[row.find("Alpha Beta").unwrap()..];
    assert!(
        !after.trim_end().trim_end_matches('│').contains('│'),
        "no line inside the merged cell: {row}"
    );
    // Down a column, picked with a Shift+click: `\multirow`, which the preamble now loads.
    shift_click(&mut app, "Base", "Large");
    pick(&mut app, "Base", &["Merge Cells"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("    \\multirow{2}{*}{Base Large} & 12 & 34 \\\\"),
        "{text}"
    );
    assert!(
        text.contains("     & 56 & 78 \\\\"),
        "its second row keeps its place: {text}"
    );
    assert!(
        text.contains("\\usepackage{amsmath}\n\\usepackage{multirow}\n"),
        "{text}"
    );
    assert!(shows(&app, "Base Large"));
    // One step undoes the merge and the package together.
    undo(&mut app);
    let text = app.active_text().unwrap();
    assert!(!text.contains("multirow"), "{text}");
    assert!(
        text.contains("    Base & 12 & 34 \\\\\n    Large & 56 & 78 \\\\"),
        "{text}"
    );
    // A merged cell splits back into its places, its words in the first.
    pick(&mut app, "Alpha Beta", &["Split Cell"]);
    let text = app.active_text().unwrap();
    assert!(text.contains("    Model & Alpha Beta &  \\\\"), "{text}");
}

#[test]
fn a_papers_cells_and_rows_take_colours_drawn_on_the_page() {
    let (_dir, mut app) = open("paper.tex", PAPER);
    let theme = Theme::default();
    let before = ground(&app, "12");
    pick(&mut app, "12", &["Cell Colour", "Yellow"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("    Base & \\cellcolor{yellow!30}12 & 34 \\\\"),
        "{text}"
    );
    assert!(
        text.contains("\\documentclass{article}\n\\usepackage[table]{xcolor}\n"),
        "xcolor, before anything that loads it on its own: {text}"
    );
    assert_eq!(ground(&app, "12"), theme.cell_shade(Shade::Yellow));
    assert_ne!(ground(&app, "34"), theme.cell_shade(Shade::Yellow));
    // A whole row selected takes the colour as the row's.
    drag(&mut app, "Large", "78");
    pick(&mut app, "56", &["Cell Colour", "Blue"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("    \\rowcolor{blue!15} Large & 56 & 78 \\\\"),
        "{text}"
    );
    for words in ["Large", "56", "78"] {
        assert_eq!(
            ground(&app, words),
            theme.cell_shade(Shade::Blue),
            "{words}"
        );
    }
    pick(&mut app, "12", &["Cell Colour", "No Colour"]);
    let text = app.active_text().unwrap();
    assert!(text.contains("    Base & 12 & 34 \\\\"), "{text}");
    assert_eq!(ground(&app, "12"), before);
}

#[test]
fn a_table_in_a_file_the_paper_takes_in_loads_its_packages_in_the_main_file() {
    let dir = tempfile::tempdir().unwrap();
    let main = "\\documentclass{article}\n\\begin{document}\n\\input{table}\n\\end{document}\n";
    fs::write(dir.path().join("main.tex"), main).unwrap();
    let table = "\\begin{tabular}{ll}\nApple & Berry \\\\\nCherry & Damson \\\\\n\\end{tabular}\n";
    let path = dir.path().join("table.tex");
    fs::write(&path, table).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (150, 40));
    app.open(&path).unwrap();
    shift_click(&mut app, "Apple", "Cherry");
    pick(&mut app, "Apple", &["Merge Cells"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("\\multirow{2}{*}{Apple Cherry} & Berry \\\\"),
        "{text}"
    );
    let main = fs::read_to_string(dir.path().join("main.tex")).unwrap();
    assert!(
        main.contains("\\documentclass{article}\n\\usepackage{multirow}\n"),
        "{main}"
    );
    assert!(shows(&app, "Added \\usepackage{multirow} to main.tex"));
    // With no paper to find, it says what's needed.
    let (_alone, mut app) = open("lonely.tex", table);
    pick(&mut app, "Berry", &["Cell Colour", "Green"]);
    assert!(
        app.active_text()
            .unwrap()
            .contains("\\cellcolor{green!20}Berry")
    );
    assert!(shows(&app, "couldn't find"), "{}", screen(&app).text());
}

/// The Markdown page, its table made an HTML table with a cell merged across and one coloured.
fn converted() -> (TempDir, App) {
    let (dir, mut app) = open("note.md", PAGE);
    drag(&mut app, "Alpha", "Beta");
    pick(&mut app, "Alpha", &["Merge Cells"]);
    assert!(shows(&app, "Make this an HTML table?"));
    assert!(shows(&app, "GitHub shows the merged cells"));
    app.handle(key(Key::Enter, false));
    (dir, app)
}

#[test]
fn a_markdown_table_asks_then_becomes_an_html_table_with_its_cells_merged() {
    // Asked, and answered no, nothing changes.
    let (_dir, mut app) = open("note.md", PAGE);
    drag(&mut app, "Alpha", "Beta");
    pick(&mut app, "Alpha", &["Merge Cells"]);
    assert!(shows(&app, "Make this an HTML table?"));
    app.handle(key(Key::Esc, false));
    assert_eq!(app.active_text().as_deref(), Some(PAGE));
    let (_dir, mut app) = converted();
    let text = app.active_text().unwrap();
    assert!(
        text.contains(
            "<table>\n  <tr><th>Model</th><th colspan=\"2\" align=\"center\">Alpha Beta</th></tr>\n  <tr><td>Base</td><td>12</td><td>34</td></tr>"
        ),
        "{text}"
    );
    assert!(text.contains("</table>\n\nAfter the table."), "{text}");
    // The page draws it as a table: no tags, the merged cell over two columns.
    let grid = screen(&app);
    assert!(!grid.text().contains("<td"), "{}", grid.text());
    let row = row_of(&app, "Alpha Beta");
    let after = &row[row.find("Alpha Beta").unwrap()..];
    assert!(
        !after.trim_end().trim_end_matches('│').contains('│'),
        "{row}"
    );
    assert!(row_of(&app, "12").contains('│'));
    // Down a column, in the HTML table now, with no question.
    shift_click(&mut app, "12", "56");
    pick(&mut app, "12", &["Merge Cells"]);
    let text = app.active_text().unwrap();
    assert!(text.contains("<td rowspan=\"2\">12 56</td>"), "{text}");
    assert!(
        text.contains("<tr><td>Large</td><td>78</td></tr>"),
        "{text}"
    );
    assert!(shows(&app, "12 56"));
    // The conversion was one step: two undos bring the Markdown back.
    undo(&mut app);
    undo(&mut app);
    assert_eq!(app.active_text().as_deref(), Some(PAGE));
}

#[test]
fn a_markdown_tables_cells_take_colours_as_an_html_table() {
    let (_dir, mut app) = open("note.md", PAGE);
    let theme = Theme::default();
    pick(&mut app, "34", &["Cell Colour", "Green"]);
    assert!(shows(&app, "GitHub shows the merged cells"));
    app.handle(key(Key::Enter, false));
    let text = app.active_text().unwrap();
    assert!(
        text.contains("<td style=\"background:#ccffcc\">34</td>"),
        "{text}"
    );
    assert_eq!(ground(&app, "34"), theme.cell_shade(Shade::Green));
    assert_ne!(ground(&app, "12"), theme.cell_shade(Shade::Green));
    pick(&mut app, "34", &["Cell Colour", "No Colour"]);
    assert!(app.active_text().unwrap().contains("<td>34</td>"));
}

/// Cells of a page that's read only take no colour: nothing is asked, the selection stays, the
/// page isn't left with edits it can't save, and it draws as it did. By the answer to a question
/// already up too (#208).
#[test]
fn a_read_only_pages_cells_take_no_colours() {
    let short = "| A | B |\n|---|---|\n| 12 | 34 |";
    let (_dir, mut app) = open("note.md", short);
    let at = app.active();
    app.editors[at].buffer.read_only = true;
    pick(&mut app, "34", &["Cell Colour", "Green"]);
    assert!(app.asking.is_none(), "nothing to ask");
    assert!(app.message.borrow().contains("read only"));
    let selection = app.editors[at].selections.primary();
    // The answer to a question already up, then the editor's own edit.
    app.edit_cells(CellEdit::Shade(Some(Shade::Green)), true);
    assert!(
        app.editors[at]
            .edit_cells(CellEdit::Shade(Some(Shade::Green)))
            .is_none()
    );
    app.handle(Event::Tick);
    assert!(shows(&app, "34"));
    assert_eq!(app.editors[at].selections.primary(), selection);
    assert_eq!(app.active_text().unwrap(), short);
    assert!(!app.editors[at].buffer.is_dirty());
}

#[test]
fn rows_columns_and_alignment_still_edit_an_html_table() {
    let (_dir, mut app) = converted();
    pick(&mut app, "34", &["Insert Row Below"]);
    let text = app.active_text().unwrap();
    assert!(
        text.contains("<td>34</td></tr>\n  <tr><td></td><td></td><td></td></tr>"),
        "{text}"
    );
    pick(&mut app, "12", &["Insert Column Right"]);
    let text = app.active_text().unwrap();
    assert!(text.contains("<td>12</td><td></td><td>34</td>"), "{text}");
    assert!(
        text.contains("<th colspan=\"3\" align=\"center\">Alpha Beta</th>"),
        "a column inside a merged cell widens it: {text}"
    );
    pick(&mut app, "56", &["Align Right"]);
    let text = app.active_text().unwrap();
    assert!(text.contains("<td align=\"right\">56</td>"), "{text}");
    pick(&mut app, "Large", &["Delete Row"]);
    assert!(!app.active_text().unwrap().contains("Large"));
    pick(&mut app, "Base", &["Delete Column"]);
    let text = app.active_text().unwrap();
    assert!(!text.contains("Base") && !text.contains("Model"), "{text}");
    pick(&mut app, "12", &["Delete Table"]);
    let text = app.active_text().unwrap();
    assert!(!text.contains("<table"), "{text}");
    assert!(text.contains("After the table."));
}

#[test]
fn cells_are_selected_merged_and_coloured_by_keyboard() {
    let (_dir, mut app) = open("paper.tex", PAPER);
    let theme = Theme::default();
    let at = find(&screen(&app), "12");
    app.handle(mouse(MouseKind::Left, at, false));
    app.handle(mouse(MouseKind::Up, at, false));
    // Shift+Down takes the cell under, and the selection is drawn as those two cells.
    app.handle(key(Key::Down, true));
    assert_eq!(ground(&app, "12"), theme.selection);
    assert_eq!(ground(&app, "56"), theme.selection);
    assert_ne!(
        ground(&app, "34"),
        theme.selection,
        "not the cells between in the text"
    );
    // Shift+F10 opens the menu where the caret is; its keys go to Merge Cells.
    app.handle(key(Key::F(10), true));
    assert!(shows(&app, "Merge Cells"));
    for _ in 0..20 {
        if picked(&app) == Some("Merge Cells".to_string()) {
            break;
        }
        app.handle(key(Key::Down, false));
    }
    app.handle(key(Key::Enter, false));
    let text = app.active_text().unwrap();
    assert!(text.contains("\\multirow{2}{*}{12 56}"), "{text}");
    // And a colour from the submenu, by its keys too.
    app.handle(key(Key::F(10), true));
    for _ in 0..20 {
        if picked(&app) == Some("Cell Colour".to_string()) {
            break;
        }
        app.handle(key(Key::Down, false));
    }
    app.handle(key(Key::Right, false));
    assert!(shows(&app, "Violet"));
    app.handle(key(Key::Enter, false));
    let text = app.active_text().unwrap();
    assert!(
        text.contains("\\cellcolor{yellow!30}\\multirow{-2}{*}{12 56}"),
        "{text}"
    );
    assert!(text.contains("\\cellcolor{yellow!30} & 34"), "{text}");
    assert_eq!(ground(&app, "12 56"), theme.cell_shade(Shade::Yellow));
}

/// Right-clicks `columns` past where the screen first shows `words`, and lets go there, as a
/// terminal sends a right click: a press and a release.
fn right_click(app: &mut App, words: &str, columns: u16) {
    let (x, y) = find(&screen(app), words);
    app.handle(mouse(MouseKind::Right, (x + columns, y), false));
    app.handle(mouse(MouseKind::Up, (x + columns, y), false));
}

/// Whether the open menu has `item` to press, rather than greyed out.
fn offers(app: &App, item: &str) -> bool {
    matches!(&app.view.overlay, super::Overlay::Menu(menu) if menu.offers(item))
}

#[test]
fn a_right_click_anywhere_in_the_cells_taken_keeps_them_and_merges() {
    // Taken by a drag or a click and a Shift+click, the right click lands where a person's
    // does: on a cell taken, past its words, in the room before the cell's line. It once put
    // the caret there, a place just past the cell's last letter, so Merge Cells was grey.
    for (name, text, merged) in [
        ("paper.tex", PAPER, "\\multicolumn{2}{c|}{Alpha Beta}"),
        (
            "note.md",
            PAGE,
            "<th colspan=\"2\" align=\"center\">Alpha Beta</th>",
        ),
    ] {
        for by_drag in [true, false] {
            let (_dir, mut app) = open(name, text);
            let take = |app: &mut App| {
                if by_drag {
                    drag(app, "Alpha", "Beta");
                } else {
                    shift_click(app, "Alpha", "Beta");
                }
            };
            take(&mut app);
            let theme = Theme::default();
            for (words, past) in [("Beta", 4), ("Alpha", 5), ("Beta", 0), ("Alpha", 2)] {
                right_click(&mut app, words, past);
                assert!(
                    offers(&app, "Merge Cells"),
                    "{name}, right-clicked {past} past {words:?}:\n{}",
                    screen(&app).text()
                );
                // The cells stay taken, drawn so once the menu, which can cover them, goes.
                app.handle(key(Key::Esc, false));
                assert_eq!(ground(&app, "Alpha"), theme.selection, "{name}");
                assert_eq!(ground(&app, "Beta"), theme.selection, "{name}");
            }
            // A right click on a cell not taken is about that cell, as anywhere else.
            right_click(&mut app, "Model", 5);
            assert!(!offers(&app, "Merge Cells"), "{name}");
            app.handle(key(Key::Esc, false));
            assert_ne!(ground(&app, "Alpha"), theme.selection, "{name}");
            take(&mut app);
            right_click(&mut app, "Beta", 4);
            let at = find(&screen(&app), "Merge Cells");
            app.handle(mouse(MouseKind::Left, at, false));
            app.handle(mouse(MouseKind::Up, at, false));
            if name == "note.md" {
                assert!(shows(&app, "Make this an HTML table?"));
                app.handle(key(Key::Enter, false));
            }
            let text = app.active_text().unwrap();
            assert!(text.contains(merged), "{name}: {text}");
        }
    }
}

/// The row of the open menu the keys are on.
fn picked(app: &App) -> Option<String> {
    match &app.view.overlay {
        super::Overlay::Menu(menu) => menu.selected_label().map(str::to_string),
        _ => None,
    }
}

/// The Markdown case through the painted menu on either route. Choosing
/// Merge, instead of asking the frame overlay whether it is enabled, proves
/// what the press past the last letter takes.
#[test]
fn the_page_menu_merges_the_cells_selected_even_past_their_letters() {
    for take in [drag, shift_click] {
        let (_dir, mut app) = open("note.md", PAGE);
        take(&mut app, "Alpha", "Beta");
        for (word, past) in [("Beta", 4), ("Alpha", 5), ("Beta", 0), ("Alpha", 2)] {
            right_click(&mut app, word, past);
            assert!(shows(&app, "Merge Cells"));
            app.handle(key(Key::Esc, false));
            for cell in ["Alpha", "Beta"] {
                assert_eq!(ground(&app, cell), Theme::default().selection);
            }
        }
        right_click(&mut app, "Model", 5);
        app.handle(key(Key::Esc, false));
        assert_ne!(ground(&app, "Alpha"), Theme::default().selection);
        take(&mut app, "Alpha", "Beta");
        right_click(&mut app, "Beta", 4);
        let at = find(&screen(&app), "Merge Cells");
        app.handle(mouse(MouseKind::Left, at, false));
        app.handle(mouse(MouseKind::Up, at, false));
        assert!(shows(&app, "Make this an HTML table?"));
        app.handle(key(Key::Enter, false));
        assert!(
            app.active_text()
                .unwrap()
                .contains("<th colspan=\"2\" align=\"center\">Alpha Beta</th>")
        );
    }
}
