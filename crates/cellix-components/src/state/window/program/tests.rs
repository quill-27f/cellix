//! A program's part against a replica fed by hand, standing for the server.

use cellix_render::{CellMeasure, Grid, Rect, Style};
use cellix_wire::state::program::{Cursor, Head, Line, Row, Shape, Span};
use cellix_wire::state::{
    Action, Change, Delta, Lines, Object, ObjectId, ProgramTab, Shell, Snapshot, Start, VERSION,
};
use cellix_wire::{Input, Key, Mods, MouseKind};

use super::{ProgramPart, Said};
use crate::look::Look;
use crate::state::replica::Replica;
use crate::theme::Theme;

const PROGRAM: ObjectId = 9;
/// Where the window gives the part its area: 20 × 3 cells, 5 in and 1 down.
const AREA: Rect = Rect {
    x: 5,
    y: 1,
    w: 20,
    h: 3,
};

fn line(at: u32, text: &str) -> Line {
    Line {
        at,
        row: Row {
            spans: vec![Span {
                text: text.into(),
                ..Span::default()
            }],
        },
    }
}

/// A shell's program, its screen lines 10 to 12 held, ten lines of history numbered, its cursor on the screen's last row, and `mouse` as its mode.
fn holding(mouse: bool) -> (Replica, ProgramPart) {
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 4,
        kinds: vec!["Shell".into(), "Program".into()],
        minor: 0,
    });
    let mut part = ProgramPart::new(PROGRAM);
    let watch = part.watch(&mut replica, AREA).expect("watched once");
    assert_eq!(watch.id, PROGRAM);
    replica
        .snapshot(Snapshot {
            epoch: 4,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(Shell {
                    revision: 1,
                    programs: vec![ProgramTab {
                        id: PROGRAM,
                        label: "zsh".into(),
                        shell: true,
                        ..ProgramTab::default()
                    }],
                    ..Shell::default()
                })),
                Object::Program {
                    id: PROGRAM,
                    head: Head {
                        columns: 20,
                        rows: 3,
                        epoch: 1,
                        base: 10,
                        history: 10,
                        mouse,
                        cursor: Some(Cursor {
                            column: 2,
                            row: 2,
                            shape: Shape::Bar,
                            blinks: false,
                        }),
                        ..Head::default()
                    },
                    generation: watch.generation,
                    lines: vec![line(10, "ten"), line(11, "eleven"), line(12, "$ ls")],
                },
            ],
            through: 0,
        })
        .unwrap();
    (replica, part)
}

fn drawn(part: &ProgramPart, replica: &Replica, focused: bool) -> Grid {
    let theme = Theme::named(None);
    let mut grid = Grid::new(30, 5, Style::default());
    let look = Look {
        theme: &theme,
        measure: &CellMeasure,
    };
    part.draw(look, replica, AREA, focused, &mut grid);
    grid
}

fn row(grid: &Grid, y: u16) -> String {
    (AREA.x..AREA.right())
        .map(|x| grid.cell(x, y).symbol.as_str().to_string())
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn mouse(kind: MouseKind, x: u16, y: u16, shift: bool) -> Input {
    Input::Mouse {
        kind,
        steps: 1,
        x: f32::from(x) + 0.5,
        y: f32::from(y) + 0.5,
        mods: Mods {
            shift,
            ..Mods::default()
        },
    }
}

fn watched(said: &[Said]) -> Option<Vec<Lines>> {
    said.iter().find_map(|s| match s {
        Said::Watch(w) => Some(w.ranges.clone()),
        _ => None,
    })
}

/// A program is drawn into the area it's given from the lines held of it by number, its
/// screen at the area's top, with its cursor while the part has the keyboard and shows the
/// screen.
#[test]
fn a_program_part_draws_its_screen_and_cursor_in_its_area() {
    let (replica, part) = holding(false);
    let grid = drawn(&part, &replica, true);
    assert_eq!(
        (1..4).map(|y| row(&grid, y)).collect::<Vec<_>>(),
        ["ten", "eleven", "$ ls"]
    );
    assert_eq!(
        grid.term_cursors.len(),
        1,
        "the cursor, as the terminal draws it"
    );
    assert_eq!(row(&grid, 0), "", "nothing drawn outside its area");
    let grid = drawn(&part, &replica, false);
    assert!(
        grid.term_cursors.is_empty(),
        "no cursor without the keyboard"
    );
}

/// The wheel over a program not taking the mouse scrolls the window's own view back through
/// its history, asking for the lines it shows, and a key goes to the program, back at its
/// screen; over one that takes the mouse, presses and the wheel go to it, at their cells in
/// the area.
#[test]
fn a_program_part_scrolls_its_history_and_sends_keys_and_mouse_to_the_program() {
    let (mut replica, mut part) = holding(false);
    let said = part.input(
        &mut replica,
        &mouse(MouseKind::ScrollUp, 10, 2, false),
        AREA,
    );
    assert_eq!(part.back, 3);
    assert_eq!(watched(&said), Some(vec![Lines::new(7, 10)]));
    let generation = match &said[0] {
        Said::Watch(w) => w.generation,
        other => panic!("{other:?}"),
    };
    replica
        .delta(Delta {
            epoch: 4,
            base: 1,
            seq: 2,
            through: 0,
            changes: vec![Change::Lines {
                id: PROGRAM,
                generation,
                lines: vec![line(9, "nine")],
            }],
        })
        .unwrap()
        .unwrap();
    let grid = drawn(&part, &replica, true);
    assert_eq!(
        row(&grid, 3),
        "nine",
        "line 9 at the foot, 7 and 8 not held yet"
    );
    assert!(
        grid.term_cursors.is_empty(),
        "no cursor away from the screen"
    );
    let said = part.input(
        &mut replica,
        &Input::Key {
            key: Key::Char('x'),
            mods: Mods::default(),
            repeat: false,
        },
        AREA,
    );
    assert_eq!(
        said[0],
        Said::Act(Action::Key {
            key: Key::Char('x'),
            mods: Mods::default()
        })
    );
    assert_eq!(part.back, 0, "back at the screen");

    let (mut replica, mut part) = holding(true);
    let said = part.input(&mut replica, &mouse(MouseKind::Left, 8, 2, false), AREA);
    assert!(
        matches!(
            said.as_slice(),
            [Said::Act(Action::Mouse {
                kind: MouseKind::Left,
                column: 3,
                row: 1,
                ..
            })]
        ),
        "{said:?}"
    );
    let said = part.input(&mut replica, &mouse(MouseKind::ScrollUp, 8, 2, false), AREA);
    assert!(
        matches!(said[0], Said::Act(Action::Mouse { .. })),
        "{said:?}"
    );
    assert_eq!(part.back, 0);
}

/// A drag selects the program's text by line number, Shift past a program taking the mouse,
/// and letting go copies it, as Cmd+C does, a line to a line; the program is told its size once each time its area
/// changes.
#[test]
fn a_program_part_selects_and_copies_and_sizes_its_program() {
    let (mut replica, mut part) = holding(true);
    for (kind, x, y) in [
        (MouseKind::Left, 7, 2),
        (MouseKind::Drag, 8, 3),
        (MouseKind::Up, 8, 3),
    ] {
        let said = part.input(&mut replica, &mouse(kind, x, y, true), AREA);
        let copied = said.iter().any(|s| matches!(s, Said::Clipboard(_)));
        assert_eq!(copied, kind == MouseKind::Up, "{said:?}");
    }
    let said = part.input(
        &mut replica,
        &Input::Key {
            key: Key::Char('c'),
            mods: Mods {
                cmd: true,
                ..Mods::default()
            },
            repeat: false,
        },
        AREA,
    );
    assert_eq!(said, [Said::Clipboard("even\n$ ls".into())]);

    assert_eq!(
        part.resize(AREA),
        Some(Action::Resize {
            columns: 20,
            rows: 3
        })
    );
    assert_eq!(part.resize(AREA), None, "once");
    let wider = Rect { w: 24, ..AREA };
    assert_eq!(
        part.resize(wider),
        Some(Action::Resize {
            columns: 24,
            rows: 3
        })
    );
}

/// Find asks the server, which numbers what it finds; the part marks each match it holds,
/// the one it's on as the frame route does, and steps from the newest, each way round,
/// scrolling a match off the view into it and asking for its lines.
#[test]
fn a_program_part_finds_and_steps_through_what_was_found() {
    use cellix_wire::state::program::Found;

    let (mut replica, mut part) = holding(false);
    assert_eq!(part.find("ev"), [Said::Act(Action::Find("ev".into()))]);
    let at = |line, column, columns| Found {
        line,
        column,
        columns,
    };
    replica
        .delta(Delta {
            epoch: 4,
            base: 1,
            seq: 2,
            through: 0,
            changes: vec![Change::Found {
                id: PROGRAM,
                epoch: 1,
                found: vec![at(2, 0, 2), at(11, 2, 2), at(12, 0, 1)],
            }],
        })
        .unwrap()
        .unwrap();
    let theme = Theme::named(None);
    let bg = |grid: &Grid, x: u16, y: u16| grid.cell(AREA.x + x, AREA.y + y).style.bg;
    // Watching its screen, as the window does once the program's head comes.
    assert!(part.watch(&mut replica, AREA).is_some());

    // On the newest, on the screen: marked as the one Find is on, the other there as found.
    let said = part.step_found(&mut replica, AREA, true);
    assert!(said.is_empty(), "{said:?}");
    let grid = drawn(&part, &replica, true);
    assert_eq!(bg(&grid, 0, 2), theme.current_match());
    assert_eq!(bg(&grid, 2, 1), theme.found);
    assert_eq!(bg(&grid, 3, 1), theme.found);
    assert_ne!(bg(&grid, 4, 1), theme.found);

    // Back one, still on the screen, then back to one in history: scrolled to with a line
    // above it showing, and its lines asked for.
    part.step_found(&mut replica, AREA, false);
    assert_eq!(part.back, 0);
    let grid = drawn(&part, &replica, true);
    assert_eq!(bg(&grid, 2, 1), theme.current_match());
    let said = part.step_found(&mut replica, AREA, false);
    assert_eq!(part.back, 9);
    assert_eq!(watched(&said), Some(vec![Lines::new(1, 4)]));
    // Back from the oldest goes round to the newest, on the screen again.
    part.step_found(&mut replica, AREA, false);
    assert_eq!(part.back, 0);
    // And forward from the newest round to the oldest.
    part.step_found(&mut replica, AREA, true);
    assert_eq!(part.back, 9);
}

/// A picture the program placed is drawn at its cells in the area, by its line number, and
/// one the server withheld is drawn as a placeholder of its size, saying why.
#[test]
fn a_program_part_draws_pictures_and_says_why_one_is_withheld() {
    use cellix_render::Paint;
    use cellix_wire::state::program::Placed;

    let (mut replica, part) = holding(false);
    let placed = |bitmap, line, withheld: Option<&str>| Placed {
        bitmap,
        line,
        column: 2,
        columns: 6.0,
        rows: 1.0,
        offset: (0.0, 0.0),
        layer: 0,
        withheld: withheld.map(str::to_string),
    };
    replica
        .delta(Delta {
            epoch: 4,
            base: 1,
            seq: 2,
            through: 0,
            changes: vec![Change::Pictures {
                id: PROGRAM,
                placed: vec![
                    placed(77, 11, None),
                    placed(78, 12, Some("too big to show here (3 MiB)")),
                    placed(79, 2, None),
                ],
            }],
        })
        .unwrap()
        .unwrap();
    let grid = drawn(&part, &replica, true);
    let images: Vec<_> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Image { bounds, bitmap, .. } => Some((bitmap.id, *bounds)),
            _ => None,
        })
        .collect();
    assert_eq!(images.len(), 1, "only the one in view and sent: {images:?}");
    assert_eq!(images[0].0, 77);
    assert_eq!(
        images[0].1,
        cellix_render::Bounds::cells(f32::from(AREA.x + 2), f32::from(AREA.y + 1), 6.0, 1.0)
    );
    assert!(row(&grid, 3).contains("too big"), "{:?}", row(&grid, 3));
}
