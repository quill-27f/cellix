//! The window against a replica fed by hand, standing for the server.

use cellix_wire::state::{
    Change, Chunk, Delta, Head, Object, Shell, Snapshot, Start, Tab, VERSION, Watch,
};

use super::*;
use cellix_render::{CellMeasure, RegionKind, region};

const A: ObjectId = 7;
const B: ObjectId = 8;

struct Fixture {
    replica: Replica,
    window: Window,
    grid: Grid,
    seq: u64,
    revision: u64,
    sent: Vec<ClientMsg>,
    copied: Vec<String>,
}

fn head(text: &str, revision: u64) -> Head {
    Head {
        revision,
        lines: text.split('\n').count() as u32,
        bytes: text.len() as u64,
    }
}

fn tab(id: ObjectId, label: &str, dirty: bool) -> Tab {
    Tab {
        id,
        label: label.into(),
        path: label.into(),
        dirty,
        ..Tab::default()
    }
}

/// A window of 40 × 8 cells holding all of `text` as document A, beside an unwatched B.
fn fixture(text: &str) -> Fixture {
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 2,
        kinds: Vec::new(),
    });
    let applied = replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 1,
            objects: vec![
                Object::Shell(Shell {
                    revision: 1,
                    tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                }),
                Object::Document {
                    id: A,
                    head: head(text, 1),
                    generation: 0,
                    chunks: vec![Chunk {
                        first: 0,
                        start: 0,
                        text: text.into(),
                    }],
                },
            ],
            through: 0,
        })
        .unwrap();
    let mut window = Window::new((40, 8), 2);
    let mut f = Fixture {
        replica,
        window: Window::default(),
        grid: Grid::new(1, 1, Theme::named(None).text),
        seq: 1,
        revision: 1,
        sent: Vec::new(),
        copied: Vec::new(),
    };
    let out = window.applied(&mut f.replica, &applied);
    f.window = window;
    f.take(out);
    f.draw();
    f
}

impl Fixture {
    fn take(&mut self, out: Vec<Out>) {
        for out in out {
            match out {
                Out::Send(msg) => self.sent.push(msg),
                Out::Clipboard(text) => self.copied.push(text),
            }
        }
    }

    fn input(&mut self, input: Input) {
        let out = self.window.input(&mut self.replica, &input, &CellMeasure);
        self.take(out);
        self.draw();
    }

    fn key(&mut self, key: Key, ctrl: bool) {
        self.input(Input::Key {
            key,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
            repeat: false,
        });
    }

    fn press(&mut self, x: u16, y: u16) {
        self.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    }

    fn wheel(&mut self, down: bool) {
        self.input(Input::Mouse {
            kind: if down {
                MouseKind::ScrollDown
            } else {
                MouseKind::ScrollUp
            },
            steps: 1,
            x: 10.5,
            y: 3.5,
            mods: Mods::default(),
        });
    }

    fn draw(&mut self) {
        self.window
            .draw(&self.replica, &mut self.grid, &CellMeasure);
    }

    /// The server's batch: these changes on top of the last.
    fn batch(&mut self, through: u64, changes: Vec<Change>) {
        let applied = self
            .replica
            .delta(Delta {
                epoch: 2,
                base: self.seq,
                seq: self.seq + 1,
                through,
                changes,
            })
            .unwrap()
            .unwrap();
        self.seq += 1;
        let out = self.window.applied(&mut self.replica, &applied);
        self.take(out);
        self.draw();
    }

    /// A splice of one line's text, which leaves the line count as it is.
    fn splice(&mut self, at: u64, remove: u64, insert: &str, by: u64) -> Change {
        self.revision += 1;
        Change::Splice {
            id: A,
            from: self.revision - 1,
            to: self.revision,
            at,
            remove,
            lines: self.replica.doc(A).unwrap().head.lines,
            insert: insert.into(),
            by,
        }
    }

    fn row(&self, y: u16) -> String {
        (0..self.grid.width())
            .map(|x| self.grid.cell(x, y).symbol.as_str().to_string())
            .collect::<String>()
            .trim_end()
            .to_string()
    }

    /// What the window shows on text row `n`, after the line numbers' five columns.
    fn shown(&self, n: u16) -> String {
        self.row(n + 1).chars().skip(5).collect()
    }

    fn acts(&self) -> Vec<&Act> {
        (self.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Act(act) => Some(act),
                _ => None,
            })
            .collect()
    }
}

#[test]
fn the_tabs_and_lines_are_drawn_from_the_replica() {
    let f = fixture("alpha\nbeta\n");
    assert!(f.row(0).contains("a.txt"), "{}", f.row(0));
    assert!(f.row(0).contains("b.txt"), "{}", f.row(0));
    assert_eq!(f.shown(0), "alpha");
    assert_eq!(f.shown(1), "beta");
    assert!(f.row(7).contains("a.txt  Ln 1, Col 1"), "{}", f.row(7));
    let tabs: Vec<_> = (f.grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .map(|r| (r.label.clone(), r.state))
        .collect();
    assert_eq!(
        tabs,
        [
            (Some("a.txt".into()), region::SELECTED),
            (Some("b.txt".into()), 0)
        ]
    );
}

#[test]
fn a_typed_letter_shows_before_the_server_answers_and_stays_after() {
    let mut f = fixture("alpha\nbeta\n");
    f.key(Key::Char('x'), false);
    assert_eq!(f.shown(0), "xalpha", "shown at once");
    assert_eq!(f.window.pending(), 1);
    let act = f.acts()[0].clone();
    assert_eq!(act.revision, 1);
    assert_eq!(
        act.action,
        Action::Edit {
            at: 0,
            remove: 0,
            insert: "x".into()
        }
    );
    // A second letter before the first is confirmed goes after it.
    f.key(Key::Char('y'), false);
    assert_eq!(f.shown(0), "xyalpha");
    assert!(matches!(&f.acts()[1].action, Action::Edit { at: 1, .. }));
    let first = f.splice(0, 0, "x", 1);
    f.batch(1, vec![first]);
    assert_eq!(
        f.shown(0),
        "xyalpha",
        "no flicker when the first comes back"
    );
    let second = f.splice(1, 0, "y", 2);
    f.batch(2, vec![second]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.replica.doc(A).unwrap().line(0), Some("xyalpha"));
    assert!(f.row(7).contains("Col 3"), "{}", f.row(7));
}

#[test]
fn someone_elses_edit_first_moves_the_pending_one() {
    let mut f = fixture("alpha\nbeta\n");
    // The caret to the end of "beta".
    f.press(30, 2);
    f.key(Key::Char('!'), false);
    assert_eq!(f.shown(1), "beta!");
    // Another window put "> " at the top before this edit reached the server.
    let theirs = f.splice(0, 0, "> ", 0);
    f.batch(0, vec![theirs]);
    assert_eq!(f.shown(0), "> alpha");
    assert_eq!(f.shown(1), "beta!", "still shown, moved past theirs");
    // The server moved it the same way.
    let ours = f.splice(12, 0, "!", 1);
    f.batch(1, vec![ours]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.replica.doc(A).unwrap().line(1), Some("beta!"));
}

#[test]
fn an_overlapping_edit_stops_the_prediction_and_the_server_decides() {
    let mut f = fixture("alpha\n");
    f.key(Key::Delete, false);
    assert_eq!(f.shown(0), "lpha");
    let theirs = f.splice(0, 2, "AL", 0);
    f.batch(0, vec![theirs]);
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.shown(0), "ALpha", "what the server holds");
}

#[test]
fn the_wheel_scrolls_at_once_and_asks_for_lines_once_near_the_edge() {
    let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    // The first watch kept a screen either side of the view: lines 0..12 of six rows.
    assert_eq!(f.replica.doc(A).unwrap().held(), [Lines::new(0, 12)]);
    f.sent.clear();
    f.wheel(true);
    assert_eq!(f.shown(0), "line 3", "moved with no answer");
    assert!(f.sent.is_empty(), "still well inside what is held");
    f.wheel(true);
    let watches = |f: &Fixture| -> Vec<Watch> {
        (f.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Watch(w) => Some(w.clone()),
                _ => None,
            })
            .collect()
    };
    let asked = watches(&f);
    assert_eq!(asked.len(), 1, "{asked:?}");
    assert_eq!(asked[0].ranges, [Lines::new(0, 18)]);
    assert_eq!(asked[0].need, [Lines::new(12, 18)]);
    f.wheel(true);
    assert_eq!(
        watches(&f).len(),
        1,
        "nothing more while that is on its way"
    );
    assert_eq!(f.shown(0), "line 9");
    assert_eq!(f.shown(3), "…", "a line not here yet");
}

#[test]
fn a_press_on_a_tab_picks_it_and_on_its_cross_closes_it() {
    let mut f = fixture("alpha\n");
    f.sent.clear();
    let row = f.row(0);
    let b = row[..row.find("b.txt").unwrap()].chars().count() as u16;
    f.press(b + 1, 0);
    assert_eq!(f.window.active(), Some(B));
    let watched: Vec<_> = (f.sent.iter())
        .filter_map(|m| match m {
            ClientMsg::Watch(w) => Some((w.id, w.ranges.is_empty())),
            _ => None,
        })
        .collect();
    assert_eq!(watched, [(A, true), (B, false)], "A let go, B asked for");
    let cross = b + "b.txt".len() as u16 + 1;
    assert_eq!(f.window.hit(cross, 0), Some(Hit::Close(B)));
    f.press(cross, 0);
    let act = f.acts().last().copied().cloned().unwrap();
    assert_eq!((act.target, act.action), (B, Action::Close));
}

#[test]
fn copy_gives_the_selected_text_and_save_is_an_action() {
    let mut f = fixture("alpha\nbeta\n");
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied, ["alpha\nbeta\n"]);
    f.key(Key::Char('s'), true);
    assert_eq!(f.acts().last().unwrap().action, Action::Save);
}

/// Two panes side by side, each on its own document: the window watches both, a press in a
/// pane gives it the keyboard and its document the front tab, and a document no pane shows
/// any more is let go.
#[test]
fn panes_side_by_side_watch_both_documents() {
    let mut f = fixture("alpha\nbeta\n");
    f.sent.clear();
    f.window.panes.push(Pane::showing(Some(B)));
    let out = f.window.watch(&mut f.replica);
    f.take(out);
    f.draw();
    let watches = |f: &Fixture| -> Vec<(ObjectId, bool)> {
        (f.sent.iter())
            .filter_map(|m| match m {
                ClientMsg::Watch(w) => Some((w.id, w.ranges.is_empty())),
                _ => None,
            })
            .collect()
    };
    assert_eq!(watches(&f), [(B, false)], "B asked for, A still held");
    let layout = f.window.layout();
    assert_eq!(layout.panes.len(), 2);
    assert_eq!(layout.panes[0].w + layout.panes[1].w, 40);
    assert!(f.row(1).starts_with("  1  alpha"), "{}", f.row(1));
    let right = layout.panes[1];
    f.press(right.x + 6, right.y);
    assert_eq!((f.window.focus, f.window.active()), (1, Some(B)));
    let front: Vec<_> = (f.grid.regions().iter())
        .filter(|r| matches!(r.kind, RegionKind::Tab { .. }) && r.state & region::SELECTED != 0)
        .filter_map(|r| r.label.clone())
        .collect();
    assert_eq!(front, ["b.txt"]);
    // The right pane shows A too: B is let go, A asked for no more than it holds.
    f.sent.clear();
    f.window.panes[1].doc = Some(A);
    let out = f.window.watch(&mut f.replica);
    f.take(out);
    assert_eq!(watches(&f), [(B, true)]);
}

/// The tab and status rows take the window's own theme, which its client sets from the
/// person's appearance (plan §5), in the dark theme and the light alike.
#[test]
fn the_chrome_is_drawn_in_the_window_s_theme() {
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("one\ntwo\n");
        f.window.theme = theme;
        f.draw();
        let (w, h) = f.window.size;
        let row = f.grid.row_text(0);
        let behind = row.find("b.txt").expect("b.txt's tab") as u16;
        let front = row.find("a.txt").expect("a.txt's tab") as u16;
        // On cells the tab in front has the accent in its words, as every window's strip.
        let look = Look {
            theme: &theme,
            measure: &CellMeasure,
        };
        let (drawn, want) = (f.grid.cell(front, 0).style, crate::tabs::front_style(look));
        assert_eq!(
            (drawn.fg, drawn.bg, drawn.bold),
            (want.fg, want.bg, want.bold),
            "the tab in front"
        );
        assert_eq!(drawn.bg, theme.tab_active.bg);
        let behind = f.grid.cell(behind, 0).style;
        assert_eq!(
            (behind.fg, behind.bg),
            (theme.tab_behind(), theme.tab.bg),
            "a tab behind"
        );
        // The strip's row ends on the hairline every strip has under it, so its colours
        // are compared, not the line the cell carries.
        let after = f.grid.cell(w - 1, 0).style;
        assert_eq!(
            (after.fg, after.bg),
            (theme.tab.fg, theme.tab.bg),
            "the row after the tabs"
        );
        assert_eq!(f.grid.cell(0, h - 1).style, theme.status, "the status row");
        assert_eq!(
            f.grid.cell(w - 1, h - 1).style,
            theme.status,
            "the status row's end"
        );
    }
}

/// A pane's lines, line numbers, selection and the space below the last line take the
/// window's own theme, as its tabs and status row do, in the dark theme and the light alike.
#[test]
fn the_pane_is_drawn_in_the_window_s_theme() {
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("alpha\nbeta\n");
        f.window.theme = theme;
        f.draw();
        let row = f.grid.row_text(1);
        let text = row.find("alpha").expect("the first line") as u16;
        let (_, h) = f.window.size;
        assert_eq!(f.grid.cell(1, 1).style, theme.gutter, "a line number");
        assert_eq!(f.grid.cell(text, 1).style, theme.text, "a line's text");
        assert_eq!(
            f.grid.cell(text, h - 3).style.bg,
            theme.text.bg,
            "below the lines"
        );
        f.key(Key::Char('a'), true);
        let chosen = f.grid.cell(text, 1).style;
        assert_eq!(chosen.bg, theme.selection, "the selection");
        assert_eq!(chosen.fg, theme.text.fg, "selected text");
    }
}

/// A window holding lines `parts` of `text` as document A, each part a chunk of its own.
fn held_in(text: &str, parts: &[(u32, u32)]) -> Fixture {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let chunks = (parts.iter())
        .map(|&(first, end)| {
            let (from, to) = (starts[first as usize], starts[end as usize]);
            Chunk {
                first,
                start: from as u64,
                text: text[from..to].into(),
            }
        })
        .collect();
    let mut f = fixture("x\n");
    let applied = f
        .replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 2,
            objects: vec![
                Object::Shell(Shell {
                    revision: 2,
                    tabs: vec![tab(A, "a.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                }),
                Object::Document {
                    id: A,
                    head: head(text, 1),
                    generation: 0,
                    chunks,
                },
            ],
            through: 0,
        })
        .unwrap();
    f.seq = 2;
    let out = f.window.applied(&mut f.replica, &applied);
    f.take(out);
    f.draw();
    f.sent.clear();
    f
}

/// Copy takes the selected text across the chunks it was sent in, and where lines of the
/// selection aren't held yet it asks for them and copies once they come, never copying
/// nothing in their place (Codex's batch 1 review, 11).
#[test]
fn copy_takes_text_across_chunks_and_waits_for_lines_not_held() {
    // Held in two chunks with no gap, inside what the window watches: copied at once.
    let short: String = (0..10).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&short, &[(0, 5), (5, 10)]);
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied, [short.as_str()]);

    // Lines 12 on aren't held: they're asked for, and the copy waits for them.
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&text, &[(0, 5), (5, 12)]);
    f.key(Key::Char('a'), true);
    f.key(Key::Char('c'), true);
    assert!(f.copied.is_empty(), "not all of it is here: {:?}", f.copied);
    let watch = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("the missing lines asked for");
    assert_eq!(watch.need, [Lines::new(12, 61)]);
    let first_12: String = (0..12).map(|n| format!("line {n}\n")).collect();
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation: watch.generation,
            revision: 1,
            chunk: Chunk {
                first: 12,
                start: first_12.len() as u64,
                text: text[first_12.len()..].into(),
            },
        }],
    );
    assert_eq!(f.copied, [text], "copied once all of it came");

    // Both ends held and lines between them on their way: never an empty clipboard in their
    // place, and the copy once they come.
    let mut f = held_in(&short, &[(0, 4), (7, 10)]);
    f.window.panes[0].place((1, 0), false);
    f.window.panes[0].place((8, 2), true);
    f.key(Key::Char('c'), true);
    assert!(f.copied.is_empty(), "{:?}", f.copied);
    let generation = f.replica.doc(A).unwrap().generation;
    let at = |line: usize| short.match_indices('\n').nth(line - 1).unwrap().0 + 1;
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation,
            revision: 1,
            chunk: Chunk {
                first: 4,
                start: at(4) as u64,
                text: short[at(4)..at(7)].into(),
            },
        }],
    );
    assert_eq!(f.copied, [&short[at(1)..at(8) + 2]]);
}

const SRC: ObjectId = 30;
const DEEP: ObjectId = 31;

fn entry(name: &str, dir: bool, id: ObjectId) -> cellix_wire::state::Entry {
    cellix_wire::state::Entry {
        name: name.into(),
        dir,
        ignored: false,
        status: None,
        id,
    }
}

fn folder(id: ObjectId, path: &str, entries: Vec<cellix_wire::state::Entry>) -> Change {
    Change::Folder(cellix_wire::state::Folder {
        id,
        path: path.into(),
        revision: 1,
        entries,
    })
}

/// The tree's watches sent, each with whether it asks for the folder or lets it go.
fn folder_watches(f: &Fixture) -> Vec<(ObjectId, bool)> {
    use cellix_wire::state::TREE;
    (f.sent.iter())
        .filter_map(|m| match m {
            ClientMsg::Watch(w) if [TREE, SRC, DEEP].contains(&w.id) => {
                Some((w.id, !w.ranges.is_empty()))
            }
            _ => None,
        })
        .collect()
}

/// A window of 80 × 10 from a server that sends the tree: the workspace's folder holds src,
/// a.txt and b.txt, and a.txt is open.
fn with_tree() -> Fixture {
    use cellix_wire::state::TREE;
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 2,
        kinds: vec!["Shell".into(), "Document".into(), "Folder".into()],
    });
    let applied = replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 1,
            objects: vec![
                Object::Shell(Shell {
                    revision: 1,
                    tabs: vec![tab(A, "a.txt", false)],
                    active: Some(A),
                    root: "project".into(),
                    ..Shell::default()
                }),
                Object::Document {
                    id: A,
                    head: head("one\n", 1),
                    generation: 0,
                    chunks: vec![Chunk {
                        first: 0,
                        start: 0,
                        text: "one\n".into(),
                    }],
                },
            ],
            through: 0,
        })
        .unwrap();
    let mut f = Fixture {
        replica,
        window: Window::new((80, 10), 2),
        grid: Grid::new(1, 1, Theme::named(None).text),
        seq: 1,
        revision: 1,
        sent: Vec::new(),
        copied: Vec::new(),
    };
    let out = f.window.applied(&mut f.replica, &applied);
    f.take(out);
    let root = vec![
        entry("src", true, SRC),
        entry("a.txt", false, 0),
        entry("b.txt", false, 0),
    ];
    f.batch(0, vec![folder(TREE, "", root)]);
    f
}

/// The tree at the left watches the workspace's folder; pressing a folder opens it, watched,
/// with what it holds under it, and pressing it again closes it and lets go of it and of a
/// folder open inside it, which comes back open with it.
#[test]
fn the_tree_watches_the_folders_it_shows() {
    use cellix_wire::state::TREE;
    let mut f = with_tree();
    assert_eq!(folder_watches(&f), [(TREE, true)]);
    let tree = f.window.layout().tree.expect("a tree beside the file");
    assert!(
        f.window.layout().tabs.x >= tree.right(),
        "the tabs after it"
    );
    assert!(f.row(0).contains("PROJECT"), "{}", f.row(0));
    assert!(f.row(1).contains("src"), "{}", f.row(1));
    assert!(f.row(3).contains("b.txt"), "{}", f.row(3));

    f.sent.clear();
    f.press(4, 1);
    assert_eq!(folder_watches(&f), [(SRC, true)]);
    let src = vec![entry("deep", true, DEEP), entry("main.rs", false, 0)];
    f.batch(0, vec![folder(SRC, "src", src.clone())]);
    assert!(f.row(2).contains("deep"), "{}", f.row(2));
    assert!(f.row(3).contains("main.rs"), "{}", f.row(3));

    f.press(4, 2);
    f.batch(
        0,
        vec![folder(DEEP, "src/deep", vec![entry("x.rs", false, 0)])],
    );
    assert!(f.row(3).contains("x.rs"), "{}", f.row(3));

    f.sent.clear();
    f.press(4, 1);
    assert_eq!(folder_watches(&f), [(SRC, false), (DEEP, false)]);
    assert!(f.row(2).contains("a.txt"), "{}", f.row(2));

    f.sent.clear();
    f.press(4, 1);
    f.batch(0, vec![folder(SRC, "src", src)]);
    assert_eq!(folder_watches(&f), [(SRC, true), (DEEP, true)]);
}

/// A file pressed in the tree is asked of the server and put in front once the shell lists
/// it; one already open comes to the front at once, asking nothing.
#[test]
fn a_file_pressed_in_the_tree_opens_in_front() {
    use cellix_wire::state::SHELL;
    let mut f = with_tree();
    f.press(4, 3);
    let act = *f.acts().last().expect("an act");
    assert_eq!(
        (act.target, &act.action),
        (SHELL, &Action::Open("b.txt".into()))
    );
    // The server lists it, still hinting at a.txt.
    let shell = Shell {
        revision: 2,
        tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
        active: Some(A),
        root: "project".into(),
        ..Shell::default()
    };
    f.batch(act.serial, vec![Change::Shell(shell)]);
    assert_eq!(f.window.active(), Some(B));

    f.sent.clear();
    f.press(4, 2);
    assert_eq!(f.window.active(), Some(A));
    assert!(f.acts().is_empty(), "{:?}", f.acts());
}

/// A refused open says why, and the file the server lists later isn't put in front for it.
#[test]
fn a_refused_open_from_the_tree_says_why() {
    use cellix_wire::state::Outcome;
    let mut f = with_tree();
    f.press(4, 3);
    let serial = f.acts().last().expect("an act").serial;
    f.window.reply(&Reply {
        serial,
        outcome: Outcome::Rejected,
        revision: 0,
        correction: Some("Could not open b.txt".into()),
    });
    assert_eq!(f.window.said.as_deref(), Some("Could not open b.txt"));
    let shell = Shell {
        revision: 2,
        tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
        active: Some(A),
        root: "project".into(),
        ..Shell::default()
    };
    f.batch(serial, vec![Change::Shell(shell)]);
    assert_eq!(f.window.active(), Some(A));
}

/// Ctrl and Shift choose rows of the tree together and open nothing; Ctrl on the last row
/// chosen leaves nothing chosen, and a plain press chooses its row alone again.
#[test]
fn ctrl_and_shift_choose_rows_in_the_tree_without_opening() {
    let mut f = with_tree();
    let press = |f: &mut Fixture, y: u16, ctrl: bool, shift: bool| {
        f.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: 4.5,
            y: f32::from(y) + 0.5,
            mods: Mods {
                ctrl,
                shift,
                ..Mods::default()
            },
        });
    };
    let chosen = |f: &Fixture| -> Vec<String> {
        (f.grid.regions().iter())
            .filter(|r| r.kind == RegionKind::ListRow && r.state & region::SELECTED != 0)
            .filter_map(|r| r.label.clone())
            .collect()
    };
    f.sent.clear();
    // a.txt, then b.txt with Ctrl: both chosen, neither opened.
    press(&mut f, 2, true, false);
    press(&mut f, 3, true, false);
    assert_eq!(chosen(&f), ["a.txt", "b.txt"]);
    assert_eq!(f.window.tree.selection(), ["a.txt", "b.txt"]);
    // Ctrl on each again leaves nothing chosen.
    press(&mut f, 3, true, false);
    press(&mut f, 2, true, false);
    assert!(chosen(&f).is_empty(), "{:?}", chosen(&f));
    // Shift from src, the row last pressed without it, to b.txt.
    press(&mut f, 1, false, false);
    f.sent.clear();
    press(&mut f, 3, false, true);
    assert_eq!(chosen(&f), ["src", "a.txt", "b.txt"]);
    assert!(f.acts().is_empty(), "nothing opened: {:?}", f.acts());
    assert!(folder_watches(&f).is_empty(), "no folder opened");
    // A plain press chooses one row again.
    press(&mut f, 2, false, false);
    assert_eq!(chosen(&f), ["a.txt"]);
}

/// The workspace's question over the window takes its keys and presses: a letter no answer
/// starts with edits nothing, a press beside the dialog does nothing, Right and Enter answer
/// with the second button and Esc with Cancel, each naming the question it answers.
#[test]
fn the_question_takes_the_window_s_keys_and_answers_by_its_id() {
    use cellix_wire::state::{Button, Question};
    let mut f = with_tree();
    let button = |label: &str| Button {
        label: label.into(),
        destructive: false,
    };
    let question = Question {
        id: 40,
        title: "Save changes to a.txt?".into(),
        detail: "Your changes are lost if you don't save them.".into(),
        buttons: vec![button("Save"), button("Don't Save"), button("Cancel")],
    };
    f.batch(1, vec![Change::Question(question)]);
    f.draw();
    let screen: String = (0..10).map(|y| f.row(y)).collect();
    assert!(screen.contains("Save changes to a.txt?"), "{screen}");
    assert!(screen.contains("[Don't Save]"), "{screen}");
    assert_eq!(f.grid.caret, None, "no caret under the dialog");
    f.sent.clear();

    f.input(Input::Text("x".into()));
    f.press(4, 2);
    assert!(
        f.acts().is_empty(),
        "nothing typed or opened: {:?}",
        f.acts()
    );
    assert_eq!(f.window.pending(), 0);

    f.key(Key::Right, false);
    f.key(Key::Enter, false);
    f.key(Key::Esc, false);
    let answers: Vec<_> = (f.acts().iter())
        .map(|a| (a.target, a.action.clone()))
        .collect();
    assert_eq!(
        answers,
        [(40, Action::Answer(1)), (40, Action::Answer(2))],
        "Don't Save, then Cancel"
    );
}
