//! The window against a replica fed by hand, standing for the server.

use cellix_wire::state::{
    Change, Chunk, Delta, Head, Object, Shell, Snapshot, Start, Tab, VERSION, Watch, break_ends,
};

use super::pane::MOST_AHEAD;
use super::*;
use cellix_render::{CellMeasure, RegionKind, region};

mod hidden;
mod review;

const A: ObjectId = cellix_wire::state::FIRST_DOCUMENT;
const B: ObjectId = A + 1;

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
        // As the server counts them: a lone carriage return ends one too.
        lines: break_ends(text).count() as u32 + 1,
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
    fixture_named(text, "a.txt")
}

/// As `fixture`, with document A at `path`.
fn fixture_named(text: &str, path: &str) -> Fixture {
    let mut replica = Replica::new(&Start {
        version: VERSION,
        epoch: 2,
        kinds: Vec::new(),
        minor: 0,
    });
    let applied = replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(Shell {
                    revision: 1,
                    tabs: vec![tab(A, path, false), tab(B, "b.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                })),
                Object::Document {
                    id: A,
                    head: head(text, 1),
                    generation: 0,
                    // None of an empty file, as the server sends it.
                    chunks: (!text.is_empty())
                        .then(|| Chunk {
                            first: 0,
                            start: 0,
                            text: text.into(),
                        })
                        .into_iter()
                        .collect(),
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
                Out::CommentPicture(_) => panic!("unexpected clipboard request"),
            }
        }
    }

    fn input(&mut self, input: Input) {
        let out = self.window.input(&mut self.replica, &input, &CellMeasure);
        self.take(out);
        self.draw();
    }

    fn paste(&mut self, text: &str) {
        let out = self.window.paste(&mut self.replica, text, &CellMeasure);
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

    /// Draws the window and puts it on the screen, as a client does.
    fn draw(&mut self) {
        self.draw_only();
        self.window.presented();
    }

    /// Draws the window, not yet on the screen.
    fn draw_only(&mut self) {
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
        // Drawn as the client draws what came, on the screen at its next present.
        self.draw_only();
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

    /// What the window shows on text row `n`, after its first pane's line numbers and
    /// before the scrollbar's track in the last.
    fn shown(&self, n: u16) -> String {
        let first = self.window.layout().panes.first().map_or(1, |area| area.y);
        let row: String = self
            .row(first + n)
            .chars()
            .take(usize::from(self.grid.width()) - 1)
            .collect();
        let code = (self.window.panes.first()).map_or(0, |pane| pane.code_column());
        row.chars()
            .skip(usize::from(code))
            .collect::<String>()
            .trim_end()
            .to_string()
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
    assert!(f.row(7).contains("Ln 1, Col 1"), "{}", f.row(7));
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

/// The status row is the frame route's: its words in the interface's font, not the code's,
/// what's said at the left and where the caret is at the right, and no path, which the tab
/// already names (VS Code's status bar).
#[test]
fn the_status_row_says_where_the_caret_is_on_the_right_in_the_interface_font() {
    let mut f = fixture("alpha\nbeta\n");
    f.window.said = Some("Saved a.txt".into());
    f.draw();
    let width = f.grid.width();
    let row = f.row(7);
    assert!(
        !row.contains("a.txt  Ln"),
        "no path before the caret: {row:?}"
    );
    let said = row.find("Saved a.txt").expect("said");
    let caret = row.find("Ln 1, Col 1").expect("caret");
    assert!(said < caret, "said left of the caret: {row:?}");
    assert!(
        row.trim_end().ends_with("Ln 1, Col 1"),
        "the caret at the right: {row:?}"
    );
    assert!(
        usize::from(width) - row.trim_end().chars().count() >= 1,
        "a column after it: {row:?}"
    );
    let words: Vec<_> = (f.grid.paint.iter())
        .filter_map(|p| match p {
            cellix_render::Paint::Text { y, text, font, .. } if *y == 7 * cellix_render::UNIT => {
                Some((text.clone(), font.mono))
            }
            _ => None,
        })
        .collect();
    for wanted in ["Saved a.txt", "Ln 1, Col 1"] {
        assert!(
            words
                .iter()
                .any(|(text, mono)| text.contains(wanted) && !mono),
            "{wanted} not in the interface font: {words:?}"
        );
    }
}

/// The status row shares the window's foot with the terminal's workspace chips: its words
/// start after the room the chips take on the left and stop short of what they take on the
/// right, as the frame route's do (claude-panels' finding on the state route).
#[test]
fn the_status_row_leaves_the_workspace_chips_their_room() {
    let mut f = fixture("alpha\nbeta\n");
    let width = f.grid.width();
    f.window.chrome.room = (12, 6);
    f.window.said = Some("Saved".into());
    f.draw();
    let row = f.row(7);
    let chars: Vec<char> = row.chars().collect();
    assert!(
        chars.iter().take(13).all(|c| *c == ' '),
        "words under the left chips: {row:?}"
    );
    assert!(
        row.contains("Saved") && row.contains("Ln 1, Col 1"),
        "{row:?}"
    );
    assert!(
        chars.len() < usize::from(width - 6),
        "words under the right chips: {row:?}"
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
    let out = f.window.resize(&mut f.replica, (120, 12));
    f.take(out);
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
    let (left, right) = (layout.panes[0], layout.panes[1]);
    assert_eq!(left.right() + 1, right.x, "a column between");
    assert_eq!(right.right(), 120);
    assert_eq!(
        f.window.panes[0].code_column(),
        4,
        "a narrow pane's numbers"
    );
    assert!(f.row(1).starts_with("  1 alpha"), "{}", f.row(1));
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
        // The second line: the caret's, the first, is on the current line's ground.
        assert_eq!(f.grid.cell(1, 2).style, theme.gutter, "a line number");
        assert_eq!(f.grid.cell(text, 2).style, theme.text, "a line's text");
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
                Object::Shell(Box::new(Shell {
                    revision: 2,
                    tabs: vec![tab(A, "a.txt", false)],
                    active: Some(A),
                    ..Shell::default()
                })),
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
        minor: 0,
    });
    let applied = replica
        .snapshot(Snapshot {
            epoch: 2,
            seq: 1,
            objects: vec![
                Object::Shell(Box::new(Shell {
                    revision: 1,
                    tabs: vec![tab(A, "a.txt", false)],
                    active: Some(A),
                    root: "project".into(),
                    ..Shell::default()
                })),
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

/// The frame continues under the sidebar and through the terminal's
/// padding. The sheet and current line stop at the pane edge.
#[test]
fn the_state_sidebar_and_right_padding_share_the_frame_ground() {
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        for measure in [&CellMeasure as &dyn cellix_render::Measure, &Pictures] {
            let mut f = with_tree();
            f.window.theme = theme;
            let _ = f.window.resize(&mut f.replica, (140, 32));
            f.window.draw(&f.replica, &mut f.grid, measure);
            let layout = f.window.layout();
            let tree = layout.tree.unwrap();
            let pane = layout.panes[0];
            let bg = |x, y| f.grid.cell(x, y).style.bg;
            assert_eq!(bg(tree.x + 1, tree.y), theme.activity.bg);
            assert_eq!(bg(tree.x + 1, tree.bottom() - 1), theme.activity.bg);
            assert_eq!(bg(pane.right() - 1, pane.y), theme.line);
            assert_eq!(bg(pane.right() - 1, pane.bottom() - 1), theme.text.bg);
            assert_eq!(f.grid.edge, Some(theme.activity.bg));
        }
    }
}

#[test]
fn the_light_go_to_line_prompt_has_a_white_field_and_clear_sides() {
    let mut f = fixture(&("z".repeat(120) + "\n").repeat(15));
    let _ = f.window.resize(&mut f.replica, (144, 32));
    f.window.theme = Theme::named(Some("light"));
    f.window.draw(&f.replica, &mut f.grid, &Pictures);
    let (area, line) = crate::palette::prompt_area(f.window.palette_screen(&Pictures));
    let sides = [area.x - 1, area.right()];
    for x in sides {
        assert_eq!(f.grid.cell(x, line.y).symbol.as_str(), "z", "{x}");
    }
    f.key(Key::Char('l'), true);
    f.window.draw(&f.replica, &mut f.grid, &Pictures);
    for x in sides {
        assert_eq!(f.grid.cell(x, line.y).symbol.as_str(), " ");
    }
    assert_eq!(
        f.grid.cell(area.x, area.y).style.bg,
        cellix_render::Rgb(0xf3, 0xf4, 0xf7)
    );
    assert_eq!(
        f.grid.cell(line.x, line.y).style.bg,
        cellix_render::Rgb(255, 255, 255)
    );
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

/// A file still opening isn't put in front once the person has chosen another since: a file
/// already open pressed in the tree, a tab pressed, or Ctrl+1 for the first tab. The open
/// arrives behind what they chose.
#[test]
fn a_file_still_opening_gives_way_to_a_later_choice() {
    let listed = Shell {
        revision: 2,
        tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
        active: Some(A),
        root: "project".into(),
        ..Shell::default()
    };
    let tab_a = {
        let f = with_tree();
        let tabs = f.window.layout().tabs;
        (tabs.x + 2, tabs.y)
    };
    for (how, again) in [
        ("a.txt in the tree", Some((4, 2))),
        ("a.txt's tab", Some(tab_a)),
        ("Ctrl+1", None),
    ] {
        let mut f = with_tree();
        f.press(4, 3);
        let serial = f.acts().last().expect("an act").serial;
        match again {
            Some((x, y)) => f.press(x, y),
            None => f.key(Key::Number(1), true),
        }
        assert_eq!(f.window.active(), Some(A), "{how}");
        f.batch(serial, vec![Change::Shell(listed.clone())]);
        assert_eq!(f.window.active(), Some(A), "b.txt stayed behind {how}");
    }
}

/// A refused open says why, and the file the server lists later isn't put in front for it.
#[test]
fn a_refused_open_from_the_tree_says_why() {
    use cellix_wire::state::Outcome;
    let mut f = with_tree();
    f.press(4, 3);
    let serial = f.acts().last().expect("an act").serial;
    f.window.reply(
        &f.replica,
        &Reply {
            serial,
            outcome: Outcome::Rejected,
            revision: 0,
            correction: Some("Could not open b.txt".into()),
            refused: None,
        },
    );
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

/// A row chosen in the tree is let go once its folder's listing no longer has it, so a file
/// made again under its name isn't chosen; one under a closed folder is kept, as the window
/// can't see it, until that folder itself goes.
#[test]
fn a_deleted_row_leaves_the_tree_s_selection() {
    use cellix_wire::state::TREE;
    let mut f = with_tree();
    let ctrl = |f: &mut Fixture, y: u16| {
        f.input(Input::Mouse {
            kind: MouseKind::Left,
            steps: 1,
            x: 4.5,
            y: f32::from(y) + 0.5,
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
        });
    };
    let root = |b: bool| {
        let mut rows = vec![entry("src", true, SRC), entry("a.txt", false, 0)];
        if b {
            rows.push(entry("b.txt", false, 0));
        }
        rows
    };
    // src opened, and let go with Ctrl; then src/main.rs and b.txt chosen with it.
    f.press(4, 1);
    f.batch(
        0,
        vec![folder(SRC, "src", vec![entry("main.rs", false, 0)])],
    );
    ctrl(&mut f, 1);
    assert!(f.window.tree.selection().is_empty());
    ctrl(&mut f, 2);
    ctrl(&mut f, 4);
    assert_eq!(f.window.tree.selection(), ["src/main.rs", "b.txt"]);

    // b.txt deleted: it leaves the selection, and isn't chosen when made again.
    f.batch(0, vec![folder(TREE, "", root(false))]);
    assert_eq!(f.window.tree.selection(), ["src/main.rs"]);
    assert_eq!(f.window.tree.focus.as_deref(), Some("src/main.rs"));
    f.batch(0, vec![folder(TREE, "", root(true))]);
    assert_eq!(f.window.tree.selection(), ["src/main.rs"]);
    assert!(!f.window.tree.is_chosen("b.txt"));

    // src's main.rs deleted while src is open: it goes too.
    f.batch(0, vec![folder(SRC, "src", vec![entry("lib.rs", false, 0)])]);
    assert!(
        f.window.tree.selection().is_empty(),
        "{:?}",
        f.window.tree.selection()
    );

    // A row under a closed folder is kept: the window has no listing of it.
    f.press(4, 1);
    assert!(f.row(2).contains("a.txt"), "src closed: {}", f.row(2));
    f.window.tree.chosen = vec!["src/lib.rs".into(), "a.txt".into()];
    f.window.tree.focus = Some("src/lib.rs".into());
    f.batch(0, vec![folder(TREE, "", root(true))]);
    assert_eq!(f.window.tree.selection(), ["src/lib.rs", "a.txt"]);
    // Until src itself is gone.
    f.batch(0, vec![folder(TREE, "", vec![entry("a.txt", false, 0)])]);
    assert_eq!(f.window.tree.selection(), ["a.txt"]);
    assert_eq!(f.window.tree.focus.as_deref(), Some("a.txt"));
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
        waits: false,
    };
    let question = Question {
        id: 40,
        title: "Save changes to a.txt?".into(),
        detail: "Your changes are lost if you don't save them.".into(),
        buttons: vec![button("Save"), button("Don't Save"), button("Cancel")],
        default: None,
        cancel: None,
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

/// Waiting arms deliberate choices. It must not turn a letter meant for
/// an editor, or a shortcut, into permission to overwrite a comments file.
#[test]
fn state_dialog_letters_cannot_replace_a_file_even_after_the_wait() {
    use cellix_wire::state::{Button, Question};
    use std::time::{Duration, Instant};
    let mut f = with_tree();
    f.replica.minor = cellix_wire::MINOR;
    let question = Question {
        id: 47,
        title: "Keep your comments or theirs?".into(),
        detail: "The comments file changed.".into(),
        buttons: ["Cancel", "Take Theirs", "Save Mine"]
            .map(|label| Button {
                label: label.into(),
                destructive: false,
                waits: label != "Cancel",
            })
            .to_vec(),
        default: Some(0),
        cancel: Some(0),
    };
    f.batch(1, vec![Change::Question(question)]);
    f.draw_only();
    f.window
        .presented_at(Instant::now() - Duration::from_secs(2));
    f.sent.clear();
    f.input(Input::Text("s".into()));
    f.key(Key::Char('T'), false);
    f.key(Key::Char('n'), true);
    f.key(Key::Char('c'), true);
    assert!(f.acts().is_empty(), "{:?}", f.acts());
    f.key(Key::Char('n'), false);
    let actions: Vec<_> = f.acts().iter().map(|act| act.action.clone()).collect();
    assert!(
        matches!(
            actions[..],
            [Action::AnswerSeen {
                index: 0,
                ms: 300..
            }]
        ),
        "{actions:?}"
    );
}

/// Input answers only the question on the screen: a question that came after the last one
/// shown, not drawn yet or drawn but not yet presented, takes keys and presses but answers
/// nothing, nor after a resize until it's shown at the new size; and a pasted n is never an
/// answer (Codex's batch 8 review, 6).
#[test]
fn only_the_question_on_the_screen_is_answered() {
    use cellix_wire::state::{Button, Question};
    let mut f = with_tree();
    let ask = |id, title: &str| Question {
        id,
        title: title.into(),
        detail: "Your changes are lost if you don't save them.".into(),
        buttons: ["Save", "Don't Save", "Cancel"]
            .map(|label| Button {
                label: label.into(),
                destructive: false,
                waits: false,
            })
            .to_vec(),
        default: Some(0),
        cancel: Some(2),
    };
    f.batch(1, vec![Change::Question(ask(50, "Save changes to a.txt?"))]);
    f.draw();
    f.sent.clear();
    let answers = |f: &mut Fixture| -> Vec<(ObjectId, Action)> {
        let out = (f.acts().iter())
            .map(|a| (a.target, a.action.clone()))
            .collect();
        f.sent.clear();
        out
    };
    // Input alone, nothing drawn after it.
    let n = |f: &mut Fixture| {
        let out = f
            .window
            .input(&mut f.replica, &Input::Text("n".into()), &CellMeasure);
        f.take(out);
    };
    // The first answered elsewhere, the second come, nothing drawn since.
    f.batch(
        2,
        vec![
            Change::Gone(50),
            Change::Question(ask(51, "Save changes to b.txt?")),
        ],
    );
    n(&mut f);
    assert!(answers(&mut f).is_empty(), "the second, unseen, answered");
    f.draw_only();
    n(&mut f);
    assert!(answers(&mut f).is_empty(), "drawn, not on the screen yet");
    // A paste of n is text, never an answer.
    f.window.presented();
    let pasted = f.window.paste(&mut f.replica, "n", &CellMeasure);
    assert!(pasted.is_empty(), "{pasted:?}");
    assert_eq!(f.window.pending(), 0, "nothing typed under the question");
    // Resized: its buttons may stand elsewhere until shown again.
    let (w, h) = f.window.size;
    let _ = f.window.resize(&mut f.replica, (w - 4, h));
    n(&mut f);
    assert!(answers(&mut f).is_empty(), "a layout not seen yet");
    f.draw();
    n(&mut f);
    assert_eq!(
        answers(&mut f),
        [(51, Action::Answer(1))],
        "shown: n answers"
    );
}

#[test]
fn a_single_line_paste_waits_for_enter_in_commands_and_go_to_line() {
    for end in ["\n", "\r", "\r\n"] {
        let mut f = fixture("one\ntwo\nthree\n");
        let out = f.window.resize(&mut f.replica, (80, 24));
        f.take(out);
        f.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
            repeat: false,
        });
        f.sent.clear();
        f.paste(&format!("undo{end}redo"));
        assert!(f.acts().is_empty(), "paste ran a command: {:?}", f.acts());
        assert!(f.grid.text().contains("Edit: Undo"));
        assert!(!f.grid.text().contains("Duplicate Line"));
        f.key(Key::Enter, false);
        assert_eq!(f.acts().len(), 1);
        assert_eq!(f.acts()[0].action, Action::Command("undo".into()));

        f.key(Key::Char('l'), true);
        f.paste(&format!("3{end}1"));
        assert!(f.grid.text().contains("Go to line"));
        assert_eq!(f.window.panes[f.window.focus].view().caret, (0, 0));
        f.key(Key::Enter, false);
        assert_eq!(f.window.panes[f.window.focus].view().caret, (2, 0));
    }
}

#[test]
fn a_single_line_paste_edits_only_the_settings_filter_or_compass_question() {
    let mut f = fixture("alpha\n");
    let out = f.window.resize(&mut f.replica, (120, 30));
    f.take(out);
    f.batch(0, vec![Change::Settings(Box::default())]);
    f.sent.clear();
    f.paste("font size\r\nignored");
    assert_eq!(
        f.window.settings.as_ref().unwrap().page.filter.text(),
        "font size"
    );
    assert!(f.acts().is_empty());

    let mut f = fixture("alpha\n");
    let out = f.window.resize(&mut f.replica, (120, 30));
    f.take(out);
    let (shown, _) = crate::compass::tests::shown();
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    f.window.show_compass(&f.replica, true);
    f.window.compass.page.as_mut().unwrap().brief.typing = true;
    f.sent.clear();
    f.paste("what changed?\rignored");
    let brief = &f.window.compass.page.as_ref().unwrap().brief;
    assert_eq!(brief.question.text(), "what changed?");
    assert!(brief.typing);
    assert!(f.acts().is_empty());
}

/// What's pasted here goes to the file with the file's own line ends, whichever way each came,
/// as a frame window's paste does; and so does text that comes straight in, as Desktop's does.
/// The caret stands after it.
#[test]
fn a_line_put_in_a_state_window_ends_as_the_files_own_do() {
    let files = [
        ("a\nb\n", "\n"),
        ("a\r\nb\n", "\r\n"),
        ("a\nb\r\n", "\n"),
        ("a\rb\r\n", "\n"),
        ("a", "\n"),
        ("", "\n"),
    ];
    for (text, end) in files {
        for lines in ["one\rtwo\r", "one\r\ntwo\r\n", "one\ntwo\n"] {
            for pasted in [true, false] {
                let mut f = fixture(text);
                f.draw();
                if pasted {
                    let out = f.window.paste(&mut f.replica, lines, &CellMeasure);
                    f.take(out);
                } else {
                    f.input(Input::Text(lines.into()));
                }
                f.input(Input::Text("x".into()));
                let edits: Vec<_> = (f.acts().iter())
                    .filter_map(|act| match &act.action {
                        Action::Edit { at, insert, .. } => Some((*at, insert.clone())),
                        _ => None,
                    })
                    .collect();
                let whole = format!("one{end}two{end}");
                let after = whole.len() as u64;
                let what = format!("{lines:?} into {text:?}, pasted: {pasted}");
                assert_eq!(edits, [(0, whole), (after, "x".to_string())], "{what}");
            }
        }
    }
}

/// Enter ends a line so too, with its indent, and between a pair the closing one's line as well;
/// the caret stands on the new line, and Backspace there takes the whole end back (#348).
#[test]
fn enter_in_a_state_window_ends_a_line_as_the_files_own_do() {
    let edits = |f: &mut Fixture| -> Vec<(u64, u64, String)> {
        (f.acts().iter())
            .filter_map(|act| match &act.action {
                Action::Edit { at, remove, insert } => Some((*at, *remove, insert.clone())),
                _ => None,
            })
            .collect()
    };
    for end in ["\n", "\r\n"] {
        let long = end.len() as u64;
        let mut f = fixture_named(&format!("  a{end}"), "a.rs");
        f.draw();
        f.key(Key::Char('{'), false);
        f.key(Key::Enter, false);
        f.input(Input::Text("x".into()));
        let said = edits(&mut f);
        assert_eq!(said[1].2, format!("{end}    {end}"), "{end:?}");
        let caret = 1 + long + 4;
        assert_eq!(said[2], (caret, 0, "x".into()), "{end:?}");

        let mut f = fixture_named(&format!("a{end}"), "a.rs");
        f.draw();
        f.key(Key::Enter, false);
        f.key(Key::Backspace, false);
        let said = edits(&mut f);
        assert_eq!(said[0], (0, 0, end.into()));
        assert_eq!(said[1], (0, long, String::new()), "{end:?}");
    }
}

/// To a server of 1.35 an answer says how long its question had stood on the screen as the
/// key came, by this window's clock: from when it was first presented, and from the start
/// again once resized or behind another, so the server takes one that loses work only after
/// 300 ms of it (#149). To an older server it says nothing.
#[test]
fn an_answer_says_how_long_the_question_had_stood_on_the_screen() {
    use cellix_wire::state::{Button, Question};
    use std::time::{Duration, Instant};
    let mut f = with_tree();
    f.replica.minor = 35;
    let question = Question {
        id: 50,
        title: "Save changes to a.txt?".into(),
        detail: "Your changes are lost if you don't save them.".into(),
        buttons: ["Save", "Don't Save", "Cancel"]
            .map(|label| Button {
                label: label.into(),
                destructive: false,
                waits: false,
            })
            .to_vec(),
        default: Some(0),
        cancel: Some(2),
    };
    f.batch(1, vec![Change::Question(question)]);
    let n = |f: &mut Fixture| -> Vec<Action> {
        f.sent.clear();
        let out = f
            .window
            .input(&mut f.replica, &Input::Text("n".into()), &CellMeasure);
        f.take(out);
        f.acts().iter().map(|a| a.action.clone()).collect()
    };
    let stood = |answers: Vec<Action>| match answers[..] {
        [Action::AnswerSeen { index: 1, ms }] => ms,
        _ => panic!("one Don't Save with its time: {answers:?}"),
    };
    let ago = Instant::now() - Duration::from_secs(5);

    f.draw_only();
    f.window.presented_at(ago);
    // Presented again since, unmoved: its time stands from the first.
    f.draw();
    assert!(stood(n(&mut f)) >= 5_000, "from its first presenting");

    // Resized: its buttons moved, and their time starts again as they're shown.
    let (w, h) = f.window.size;
    let _ = f.window.resize(&mut f.replica, (w - 4, h));
    f.draw();
    assert!(stood(n(&mut f)) < 5_000, "from the new size");

    // Behind another: nothing answers it until it's shown, and its time starts again then.
    f.window.unseen();
    f.draw_only();
    f.window.presented_at(ago);
    assert!(stood(n(&mut f)) >= 5_000, "shown 5 s ago");
    f.window.unseen();
    assert!(n(&mut f).is_empty(), "unseen: no answer");
    f.draw();
    assert!(stood(n(&mut f)) < 5_000, "from its showing again");

    // An older server reads no time: the answer goes as before.
    f.replica.minor = 33;
    assert_eq!(n(&mut f), [Action::Answer(1)]);
}

/// Waiting in the event queue doesn't turn an early answer into a deliberate one.
#[test]
fn the_answer_is_timed_at_input_even_when_the_question_has_stood_longer_since() {
    use cellix_wire::state::{Button, Question};
    use std::time::{Duration, Instant};
    let mut f = with_tree();
    f.replica.minor = 35;
    f.batch(
        1,
        vec![Change::Question(Question {
            id: 50,
            title: "Save changes to a.txt?".into(),
            detail: "Your changes are lost if you don't save them.".into(),
            buttons: ["Save", "Don't Save", "Cancel"]
                .map(|label| Button {
                    label: label.into(),
                    destructive: label == "Don't Save",
                    waits: label == "Don't Save",
                })
                .to_vec(),
            default: Some(0),
            cancel: Some(2),
        })],
    );
    let shown = Instant::now() - Duration::from_secs(5);
    f.draw_only();
    f.window.presented_at(shown);
    let mut answer = |at| {
        f.sent.clear();
        let out = f
            .window
            .input_at(&mut f.replica, &Input::Text("n".into()), &CellMeasure, at);
        f.take(out);
        f.acts()
            .iter()
            .map(|a| a.action.clone())
            .collect::<Vec<_>>()
    };
    let one = Duration::from_millis(1);
    let wait = super::QUESTION_WAIT;
    assert!(answer(shown - one).is_empty());
    assert!(answer(shown + wait - one).is_empty());
    assert_eq!(
        answer(shown + wait + one),
        [Action::AnswerSeen {
            index: 1,
            ms: (wait + one).as_millis() as u32,
        }]
    );
}

/// A button that can't be taken back (`Button::waits`), pressed before its question has
/// stood 300 ms on the screen, isn't sent: it's drawn dimmed until then, and the window says
/// when to draw it again, as a frame window's dialog does. Save goes at once (#149).
#[test]
fn a_button_that_waits_pressed_too_soon_is_dimmed_until_it_can_be_pressed() {
    use cellix_wire::state::{Button, Question};
    use std::time::{Duration, Instant};
    let mut f = with_tree();
    f.replica.minor = 35;
    let button = |label: &str, waits| Button {
        label: label.into(),
        destructive: false,
        waits,
    };
    let question = Question {
        id: 50,
        title: "Save changes to a.txt?".into(),
        detail: "Your changes are lost if you don't save them.".into(),
        buttons: vec![
            button("Save", false),
            button("Don't Save", true),
            button("Cancel", false),
        ],
        default: Some(0),
        cancel: Some(2),
    };
    f.batch(1, vec![Change::Question(question)]);
    let typed = |f: &mut Fixture, letter: &str| -> Vec<Action> {
        f.sent.clear();
        let out = f
            .window
            .input(&mut f.replica, &Input::Text(letter.into()), &CellMeasure);
        f.take(out);
        f.acts().iter().map(|a| a.action.clone()).collect()
    };
    let dont_save = |f: &Fixture| {
        let y = (0..f.grid.height())
            .find(|y| f.row(*y).contains("Don't Save"))
            .expect("Don't Save drawn");
        let row = f.row(y);
        let x = row[..row.find("Don't Save").unwrap()].chars().count() as u16;
        f.grid.cell(x, y).style.fg
    };
    f.draw();
    let lit = dont_save(&f);
    let dim = f.window.theme.popup_dim;
    assert_ne!(lit, dim);
    assert_eq!(f.window.wake(), None);

    assert!(typed(&mut f, "n").is_empty(), "too soon: not sent");
    f.draw();
    assert_eq!(dont_save(&f), dim, "dimmed");
    let wake = f.window.wake().expect("drawn again when it can be pressed");
    assert!(wake > Instant::now() && wake <= Instant::now() + Duration::from_millis(300));
    // Save loses nothing: it goes at once.
    assert!(
        matches!(
            typed(&mut f, "y")[..],
            [Action::AnswerSeen { index: 0, .. }]
        ),
        "Save at once"
    );

    // Its time up: drawn then, lit again, and it answers.
    std::thread::sleep(wake.saturating_duration_since(Instant::now()));
    f.draw();
    assert_eq!(dont_save(&f), lit, "lit again");
    assert_eq!(f.window.wake(), None);
    assert!(
        matches!(typed(&mut f, "n")[..], [Action::AnswerSeen { index: 1, ms }] if ms >= 300),
        "Don't Save once it has stood"
    );
}

/// Enter and Esc answer as the frame window's dialog does, by what the server names: Enter
/// its default (Cancel on Delete, Keep control), Esc its cancel (Keep control, OK), never the
/// first button for being first. From a server that names neither, Enter answers only once
/// the pick has moved, and Esc only a Cancel (Codex's batch 8 review, 4).
#[test]
fn enter_and_esc_answer_with_the_question_s_default_and_cancel() {
    use cellix_wire::state::{Button, Question};
    let mut f = with_tree();
    let button = |label: &str, destructive| Button {
        label: label.into(),
        destructive,
        waits: false,
    };
    // Each in place of the one before.
    let ask = |f: &mut Fixture, seq, id: ObjectId, buttons, default, cancel| {
        f.batch(
            seq,
            vec![
                Change::Gone(id - 1),
                Change::Question(Question {
                    id,
                    title: "Asked".into(),
                    detail: "Answer it.".into(),
                    buttons,
                    default,
                    cancel,
                }),
            ],
        );
        f.draw();
        f.sent.clear();
    };
    let answers = |f: &mut Fixture| -> Vec<(ObjectId, Action)> {
        let out = (f.acts().iter())
            .map(|a| (a.target, a.action.clone()))
            .collect();
        f.sent.clear();
        out
    };
    // Delete, picked at Cancel.
    ask(
        &mut f,
        1,
        41,
        vec![button("Delete", true), button("Cancel", false)],
        Some(1),
        Some(1),
    );
    f.key(Key::Enter, false);
    assert_eq!(
        answers(&mut f),
        [(41, Action::Answer(1))],
        "Enter is Cancel"
    );
    // The browser handed back: Keep control is the pick and Esc's.
    ask(
        &mut f,
        2,
        42,
        vec![
            button("Let agent drive", false),
            button("Keep control", false),
            button("Reset access", false),
        ],
        Some(1),
        Some(1),
    );
    f.key(Key::Esc, false);
    assert_eq!(
        answers(&mut f),
        [(42, Action::Answer(1))],
        "Esc keeps control"
    );
    // A notice's one OK.
    ask(&mut f, 3, 43, vec![button("OK", false)], Some(0), Some(0));
    f.key(Key::Esc, false);
    assert_eq!(answers(&mut f), [(43, Action::Answer(0))], "Esc is OK");
    // From an older server: Enter waits for a pick the keys made.
    ask(
        &mut f,
        4,
        44,
        vec![button("Allow once", false), button("Don't allow", false)],
        None,
        None,
    );
    f.key(Key::Enter, false);
    f.key(Key::Esc, false);
    assert!(answers(&mut f).is_empty(), "nothing picked, no Cancel");
    f.key(Key::Right, false);
    f.key(Key::Enter, false);
    assert_eq!(answers(&mut f), [(44, Action::Answer(1))], "the pick moved");
}

/// A restart of the server feels like nothing happened: the window keeps the tab in front, its
/// scroll, caret and selection, found again by path since a new server gives new ids, and a
/// file renamed or deleted meanwhile is said where it was shown, not left a blank pane. It
/// started afresh, its caret at the top (batch 1's finding 2).
#[test]
fn a_window_keeps_its_place_by_path_when_the_server_restarts() {
    use crate::state::Client;
    use cellix_wire::ServerMsg;

    let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    let start = |epoch| {
        ServerMsg::StateStart(Start {
            version: VERSION,
            epoch,
            kinds: Vec::new(),
            minor: 0,
        })
    };
    let snapshot = |epoch, seq, tabs: Vec<Tab>, docs: Vec<ObjectId>| {
        let mut objects = Vec::new();
        if !tabs.is_empty() {
            let active = tabs.first().map(|t| t.id);
            objects.push(Object::Shell(Box::new(Shell {
                revision: 1,
                tabs,
                active,
                ..Shell::default()
            })));
        }
        for id in docs {
            objects.push(Object::Document {
                id,
                head: head(&text, 1),
                generation: 0,
                chunks: vec![Chunk {
                    first: 0,
                    start: 0,
                    text: text.clone(),
                }],
            });
        }
        ServerMsg::Snapshot(Snapshot {
            epoch,
            seq,
            objects,
            through: 0,
        })
    };
    let drawn = |client: &mut Client| {
        let mut grid = Grid::new(1, 1, Theme::named(None).text);
        client.draw(&mut grid, &cells());
        (0..grid.height())
            .map(|y| {
                (0..grid.width())
                    .map(|x| grid.cell(x, y).symbol.clone())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
    };
    let shift = |key| Input::Key {
        key,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    };
    let watched = |out: &[Out]| -> Vec<(ObjectId, Vec<Lines>)> {
        (out.iter())
            .filter_map(|o| match o {
                Out::Send(ClientMsg::Watch(w)) if !w.ranges.is_empty() => {
                    Some((w.id, w.ranges.clone()))
                }
                _ => None,
            })
            .collect()
    };

    // On the first server: a.txt in front, b.txt beside it; the person goes down to line 46
    // and selects its first three letters.
    let mut client = Client::new((40, 8));
    client.take(start(2));
    client.take(snapshot(
        2,
        1,
        vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
        vec![A],
    ));
    for _ in 0..45 {
        client.input(
            &Input::Key {
                key: Key::Down,
                mods: Mods::default(),
                repeat: false,
            },
            &CellMeasure,
        );
    }
    // The lines it stands on, as the server sends what's watched.
    client.take(snapshot(2, 2, vec![], vec![A]));
    for _ in 0..3 {
        client.input(&shift(Key::Right), &CellMeasure);
    }
    let before = client.window.panes[0].view();
    assert_eq!(before.caret, (45, 3));
    assert_eq!(before.anchor, Some((45, 0)));
    assert!(before.top > 30, "{before:?}");
    let rows = drawn(&mut client);
    let first = rows[1].clone();
    assert!(
        first.contains(&format!("line {}", before.top + 1)),
        "{rows:?}"
    );

    // The server restarts: new ids, the tabs in another order, b.txt the server's front.
    client.take(start(3));
    let out = client.take(snapshot(
        3,
        1,
        vec![tab(31, "b.txt", false), tab(30, "a.txt", false)],
        vec![],
    ));
    assert_eq!(client.window.active(), Some(30), "a.txt in front again");
    let asked = watched(&out);
    assert!(
        asked.iter().any(|(id, r)| *id == 30
            && r.iter()
                .any(|l| l.start <= before.top && before.top < l.end)),
        "its lines are asked for where it stood: {asked:?}"
    );
    client.take(snapshot(3, 2, vec![], vec![30]));
    assert_eq!(
        client.window.panes[0].view(),
        before,
        "scroll, caret and selection"
    );
    let rows = drawn(&mut client);
    assert_eq!(rows[1], first, "the same first line");
    assert!(rows.last().unwrap().contains("Ln 46, Col 4"), "{rows:?}");

    // Restarted again with a.txt gone: the pane says so, and so does the status row.
    client.take(start(4));
    client.take(snapshot(4, 1, vec![tab(41, "b.txt", false)], vec![]));
    let rows = drawn(&mut client).join("\n");
    assert!(rows.contains("a.txt"), "{rows}");
    assert!(rows.contains("renamed or deleted"), "{rows}");
}

/// A restored window stands only where a path names one tab: a tab with no file (its path
/// empty) or a path two tabs share isn't guessed at. With the file in front gone, Ctrl+Tab and
/// Ctrl+Shift+Tab step to the first and the last tab, and the word that it's gone goes as soon
/// as it comes back. A pathless tab's view went to a file of its title, and Ctrl+Tab did
/// nothing from a gone file (batch 5's review, 11).
#[test]
fn a_restored_window_takes_only_unambiguous_paths_and_steps_on_from_a_gone_file() {
    use crate::state::Client;
    use cellix_wire::ServerMsg;

    let text: String = (1..=40).map(|n| format!("line {n}\n")).collect();
    let start = |epoch| {
        ServerMsg::StateStart(Start {
            version: VERSION,
            epoch,
            kinds: Vec::new(),
            minor: 0,
        })
    };
    let snapshot = |epoch, seq, tabs: Vec<Tab>, docs: Vec<ObjectId>| {
        let mut objects = Vec::new();
        if !tabs.is_empty() {
            let active = tabs.first().map(|t| t.id);
            objects.push(Object::Shell(Box::new(Shell {
                revision: seq,
                tabs,
                active,
                ..Shell::default()
            })));
        }
        for id in docs {
            objects.push(Object::Document {
                id,
                head: head(&text, 1),
                generation: 0,
                chunks: vec![Chunk {
                    first: 0,
                    start: 0,
                    text: text.clone(),
                }],
            });
        }
        ServerMsg::Snapshot(Snapshot {
            epoch,
            seq,
            objects,
            through: 0,
        })
    };
    let status = |client: &mut Client| {
        let mut grid = Grid::new(1, 1, Theme::named(None).text);
        client.draw(&mut grid, &cells());
        let y = grid.height() - 1;
        (0..grid.width())
            .map(|x| grid.cell(x, y).symbol.clone())
            .collect::<String>()
    };
    let key = |key, ctrl| Input::Key {
        key,
        mods: Mods {
            ctrl,
            ..Mods::default()
        },
        repeat: false,
    };
    let pathless = |id| Tab {
        path: String::new(),
        ..tab(id, "untitled", false)
    };

    // A test's output in front, titled untitled and with no file, beside a file named untitled;
    // the person goes down in the output.
    let mut client = Client::new((40, 8));
    client.take(start(2));
    client.take(snapshot(
        2,
        1,
        vec![pathless(1), tab(2, "untitled", false)],
        vec![1],
    ));
    for _ in 0..5 {
        client.input(&key(Key::Down, false), &CellMeasure);
    }
    assert_eq!(client.window.panes[0].view().caret, (5, 0));
    // The status row says where the caret is; the tab names it, by its label with no path.
    assert!(
        status(&mut client).contains("Ln 6, Col 1"),
        "{}",
        status(&mut client)
    );
    // Restarted with the file alone: the output's place isn't the file's, and nothing is gone.
    client.take(start(3));
    client.take(snapshot(3, 1, vec![tab(30, "untitled", false)], vec![30]));
    assert_eq!(client.window.active(), Some(30));
    assert_eq!(
        client.window.panes[0].view().caret,
        (0, 0),
        "the output's place"
    );
    assert!(
        !status(&mut client).contains("renamed"),
        "{}",
        status(&mut client)
    );

    // The file untitled gone: Ctrl+Tab goes to the first tab, and on to a.txt. Then a server
    // with two tabs of a.txt's path: neither is picked for it.
    client.take(start(4));
    client.take(snapshot(
        4,
        1,
        vec![tab(40, "b.txt", false), tab(41, "a.txt", false)],
        vec![41],
    ));
    assert_eq!(client.window.active(), None);
    client.input(&key(Key::Tab, true), &CellMeasure);
    assert_eq!(client.window.active(), Some(40));
    client.input(&key(Key::Tab, true), &CellMeasure);
    assert_eq!(client.window.active(), Some(41));
    for _ in 0..5 {
        client.input(&key(Key::Down, false), &CellMeasure);
    }
    client.take(start(5));
    client.take(snapshot(
        5,
        1,
        vec![tab(50, "a.txt", false), tab(51, "a.txt", false)],
        vec![50, 51],
    ));
    assert_eq!(client.window.active(), Some(50), "the server's own front");
    assert_eq!(
        client.window.panes[0].view().caret,
        (0, 0),
        "a place guessed"
    );

    // a.txt gone, b.txt and c.txt left: Ctrl+Shift+Tab goes to the last tab.
    client.input(&key(Key::Tab, true), &CellMeasure);
    client.take(start(6));
    client.take(snapshot(
        6,
        1,
        vec![tab(60, "b.txt", false), tab(61, "c.txt", false)],
        vec![],
    ));
    assert_eq!(client.window.active(), None);
    assert!(status(&mut client).contains("renamed or deleted"));
    client.input(&key(Key::BackTab, true), &CellMeasure);
    assert_eq!(client.window.active(), Some(61));
    // c.txt gone, b.txt and d.txt left: Ctrl+Tab goes to the first.
    client.take(start(7));
    client.take(snapshot(
        7,
        1,
        vec![tab(70, "b.txt", false), tab(71, "d.txt", false)],
        vec![],
    ));
    assert_eq!(client.window.active(), None);
    client.input(&key(Key::Tab, true), &CellMeasure);
    assert_eq!(client.window.active(), Some(70));

    // b.txt gone, then back with no key pressed: the word that it's gone goes with it.
    client.take(start(8));
    client.take(snapshot(8, 1, vec![tab(80, "d.txt", false)], vec![]));
    assert!(status(&mut client).contains("renamed or deleted"));
    client.take(snapshot(
        8,
        2,
        vec![tab(80, "d.txt", false), tab(81, "b.txt", false)],
        vec![],
    ));
    assert_eq!(client.window.active(), Some(81));
    assert!(
        !status(&mut client).contains("renamed"),
        "{}",
        status(&mut client)
    );
}

/// Typing over Select All replaces the whole document, though only its first screen is held:
/// the edit is bytes 0 to its end at the selected revision, shown at once, and the server's
/// answer leaves just what was typed. It sent nothing, the last line's end not being held
/// (Codex's batch 2 review, 10).
#[test]
fn typing_over_select_all_replaces_the_whole_document_with_lines_not_held() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&text, &[(0, 12)]);
    f.key(Key::Char('a'), true);
    f.key(Key::Char('X'), false);
    let acts = f.acts();
    assert_eq!(acts.len(), 1, "{:?}", f.sent);
    assert_eq!(acts[0].revision, 1);
    assert_eq!(
        acts[0].action,
        Action::Edit {
            at: 0,
            remove: text.len() as u64,
            insert: "X".into()
        }
    );
    assert_eq!(f.shown(0), "X", "shown at once");
    assert_eq!(f.shown(1), "", "nothing after it");
    assert!(f.row(7).contains("Ln 1, Col 2"), "{}", f.row(7));
    // The server's answer: one line left.
    f.batch(
        1,
        vec![Change::Splice {
            id: A,
            from: 1,
            to: 2,
            at: 0,
            remove: text.len() as u64,
            lines: 1,
            insert: "X".into(),
            by: 1,
        }],
    );
    assert_eq!(f.window.pending(), 0);
    assert_eq!(f.replica.doc(A).unwrap().line(0), Some("X"));
    assert_eq!(f.shown(0), "X");
}

/// A copy's lines are let go once it's copied, or once it can't be: the window watched the
/// whole selection after and stayed pinned to it, every view inside what was asked (Codex's
/// batch 2 review, 9).
#[test]
fn a_copy_lets_go_of_the_lines_it_asked_for_once_done() {
    let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let narrow = |f: &Fixture| {
        let watch = (f.sent.iter().rev())
            .find_map(|m| match m {
                ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
                _ => None,
            })
            .expect("a watch");
        // What the pane shows, and the caret's own line, where the selection ended, with the
        // line either side of it.
        watch
            .ranges
            .iter()
            .all(|r| r.end <= 20 || r.end - r.start <= 3)
    };
    for changed in [false, true] {
        let mut f = held_in(&text, &[(0, 12)]);
        f.window.panes[0].place((1, 0), false);
        f.window.panes[0].place((150, 2), true);
        f.key(Key::Char('c'), true);
        assert!(!narrow(&f), "the selection's lines asked for");
        let generation = f.replica.doc(A).unwrap().generation;
        let changes = if changed {
            // Someone types at the top first: the copy can't be made.
            vec![f.splice(0, 0, "y", 0)]
        } else {
            vec![Change::Chunk {
                id: A,
                generation,
                revision: 1,
                chunk: Chunk {
                    first: 12,
                    start: starts[12] as u64,
                    text: text[starts[12]..starts[151]].into(),
                },
            }]
        };
        f.sent.clear();
        f.batch(0, changes);
        assert_eq!(f.copied.len(), usize::from(!changed), "{:?}", f.copied);
        assert!(narrow(&f), "let go of: {:?}", f.sent);
        assert!(
            f.replica.doc(A).unwrap().held_bytes() < text.len() / 4,
            "held {} bytes",
            f.replica.doc(A).unwrap().held_bytes()
        );
    }
}

/// A window made shorter keeps the caret in view, as an editor does: the caret on a row past
/// the new height was left off the screen, and what was typed there with it, until the next
/// key moved it (the restart PTY test, when its resize came before its typing).
#[test]
fn a_shorter_window_keeps_the_caret_in_view() {
    let text: String = (0..100).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    // The line's number, in the gutter, whether its text is held or not.
    let numbered = |f: &Fixture| f.grid.text().lines().any(|row| row.starts_with("  26 "));
    let out = f.window.resize(&mut f.replica, (40, 30));
    f.take(out);
    f.window.panes[0].place((25, 2), false);
    f.draw();
    assert!(numbered(&f), "{}", f.grid.text());
    let out = f.window.resize(&mut f.replica, (40, 8));
    f.take(out);
    f.draw();
    let view = f.window.panes[0].view();
    assert!(
        view.top <= 25 && 25 < view.top + f.window.panes[0].rows(),
        "{view:?}"
    );
    assert!(numbered(&f), "{}", f.grid.text());
}

/// Typing where the caret's line isn't held yet waits for that line, and goes in order once
/// it comes, keys after it waiting behind it. It was dropped: keys typed after the caret ran
/// ahead of the lines, or after a resize, were lost (the restart PTY test).
#[test]
fn typing_waits_for_the_carets_line() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Char('a'), false);
    f.key(Key::Char('b'), false);
    f.key(Key::Right, false);
    f.key(Key::Char('c'), false);
    assert!(f.acts().is_empty(), "nothing edited yet: {:?}", f.sent);
    let watch = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("a watch");
    assert!(
        watch.need.iter().any(|r| r.start <= 40 && 40 < r.end),
        "the caret's line asked for: {watch:?}"
    );
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation: watch.generation,
            revision: 1,
            chunk: Chunk {
                first: 30,
                start: starts[30] as u64,
                text: text[starts[30]..starts[50]].into(),
            },
        }],
    );
    let at = starts[40] as u64;
    let edits: Vec<_> = (f.acts().iter())
        .map(|a| match &a.action {
            Action::Edit { at, insert, .. } => (*at, insert.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        edits,
        [
            (at, "a".to_string()),
            (at + 1, "b".to_string()),
            (at + 3, "c".to_string())
        ]
    );
    let shown = f.window.panes[0].view();
    assert_eq!(shown.caret, (40, 4));

    // A line that came and went is asked for again once typing waits on it, though the
    // window had asked for it: nothing else would bring it, and the typing would wait for
    // good.
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Right, false);
    let generation = f.replica.doc(A).unwrap().generation;
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation,
            revision: 1,
            chunk: Chunk {
                first: 30,
                start: starts[30] as u64,
                text: text[starts[30]..starts[50]].into(),
            },
        }],
    );
    let doc = f.replica.doc_mut(A).unwrap();
    doc.evict(&[Lines::new(0, 12)]);
    assert!(
        doc.line(40).is_none() && !doc.coming(40),
        "gone, and not on its way"
    );
    f.sent.clear();
    f.key(Key::Char('a'), false);
    let again = (f.sent.iter())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("asked again");
    assert!(
        again.need.iter().any(|r| r.start <= 40 && 40 < r.end),
        "{again:?}"
    );
}

/// Typing that waits for a line already on its way doesn't ask for it again each time a
/// batch comes: asking again makes the answer on its way an older watch's, which is dropped,
/// so under load every answer was overtaken by the next question and the typing waited for
/// good (the restart PTY test, in verify).
#[test]
fn typing_waiting_for_a_line_on_its_way_doesnt_ask_again() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .collect();
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Char('a'), false);
    let watches = |f: &Fixture| {
        (f.sent.iter())
            .filter(|m| matches!(m, ClientMsg::Watch(w) if w.id == A))
            .count()
    };
    let asked = watches(&f);
    assert!(asked >= 1);
    assert!(f.row(7).contains("Waiting"), "it says so: {}", f.row(7));
    let generation = f.replica.doc(A).unwrap().generation;
    let chunk = |generation, first: usize, end: usize| Change::Chunk {
        id: A,
        generation,
        revision: 1,
        chunk: Chunk {
            first: first as u32,
            start: starts[first] as u64,
            text: text[starts[first]..starts[end]].into(),
        },
    };
    // Something else comes first, here lines far from the caret: the line is still on its
    // way, so nothing is asked again.
    f.batch(0, vec![chunk(generation, 12, 14)]);
    f.key(Key::Char('b'), false);
    assert_eq!(watches(&f), asked, "{:?}", f.sent);
    // Its answer comes, and the typing goes in.
    f.batch(0, vec![chunk(generation, 30, 50)]);
    let at = starts[40] as u64;
    let edits: Vec<_> = (f.acts().iter())
        .map(|a| match &a.action {
            Action::Edit { at, insert, .. } => (*at, insert.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(edits, [(at, "a".to_string()), (at + 1, "b".to_string())]);
    assert!(!f.row(7).contains("Waiting"), "{}", f.row(7));
}

/// The lines of `text` from `first` to `end` as a chunk of `id`, at revision 1.
fn chunk_of(id: ObjectId, generation: u32, text: &str, first: u32, end: u32) -> Change {
    let starts: Vec<usize> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i + 1))
        .chain(std::iter::once(text.len()))
        .collect();
    let (from, to) = (starts[first as usize], starts[end as usize]);
    Change::Chunk {
        id,
        generation,
        revision: 1,
        chunk: Chunk {
            first,
            start: from as u64,
            text: text[from..to].into(),
        },
    }
}

fn edits(f: &Fixture) -> Vec<(ObjectId, u64, u64, String)> {
    (f.acts().iter())
        .filter_map(|a| match &a.action {
            Action::Edit { at, remove, insert } => Some((a.target, *at, *remove, insert.clone())),
            _ => None,
        })
        .collect()
}

/// Typing and a Save that wait for a file's lines are for that file: closed elsewhere before
/// its lines come, what waited is dropped and the window says so. It went into the file in
/// front after, here B, and saved it (Codex's batch 6 review, 5).
#[test]
fn input_waiting_for_a_file_that_closes_is_dropped_and_said() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let other = "other\n";
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Char('a'), false);
    f.key(Key::Char('s'), true);
    assert!(f.acts().is_empty(), "{:?}", f.sent);
    // Another window closes A: B is in front now.
    f.batch(
        0,
        vec![
            Change::Shell(Shell {
                revision: 3,
                tabs: vec![tab(B, "b.txt", false)],
                ..Shell::default()
            }),
            Change::Gone(A),
        ],
    );
    assert_eq!(f.window.active(), Some(B));
    let generation = f.replica.doc(B).map_or(0, |d| d.generation);
    f.batch(
        0,
        vec![
            Change::Invalidate {
                id: B,
                head: head(other, 1),
            },
            chunk_of(B, generation, other, 0, 2),
        ],
    );
    assert!(f.acts().is_empty(), "nothing done to B: {:?}", f.acts());
    let said = f.window.said.clone().unwrap_or_default();
    assert!(said.contains("a.txt"), "{said}");
    assert!(!f.row(7).contains("Waiting"), "{}", f.row(7));
    // Typing now goes into B.
    f.key(Key::Char('b'), false);
    assert_eq!(edits(&f), [(B, 0, 0, "b".to_string())]);
}

/// Select All covers the text it highlighted: another writer's text after it isn't taken in
/// by typing over it, and a window restored after a restart doesn't carry it. Typing removed
/// all six bytes, three of them never highlighted (Codex's batch 6 review, 6).
#[test]
fn select_all_covers_only_the_text_it_highlighted() {
    let mut f = fixture("abc");
    f.key(Key::Char('a'), true);
    assert!(
        (f.window.kept(&f.replica).panes[0].views.iter())
            .all(|(_, v)| v.whole == DocView::default().whole),
        "not carried to another server"
    );
    let append = f.splice(3, 0, "xyz", 0);
    f.batch(0, vec![append]);
    f.key(Key::Char('X'), false);
    assert_eq!(edits(&f), [(A, 0, 3, "X".to_string())]);
    assert_eq!(f.acts()[0].revision, 2);
}

/// A file not yet known, as a tab just picked, isn't taken for an empty one: typing and Select
/// All wait for its head and lines. Its stand-in head of one empty line let Ctrl+A then x put
/// x in at 0, removing nothing (Codex's batch 6 review, 7).
#[test]
fn a_file_not_yet_known_is_not_edited_as_an_empty_one() {
    let other = "hello\nworld\n";
    for select in [false, true] {
        let mut f = fixture("alpha\nbeta\n");
        f.key(Key::Tab, true);
        assert_eq!(f.window.active(), Some(B));
        assert!(!f.replica.doc(B).unwrap().known);
        if select {
            f.key(Key::Char('a'), true);
        }
        f.key(Key::Char('x'), false);
        assert!(edits(&f).is_empty(), "{:?}", f.acts());
        let generation = f.replica.doc(B).unwrap().generation;
        f.batch(
            0,
            vec![
                Change::Invalidate {
                    id: B,
                    head: head(other, 1),
                },
                chunk_of(B, generation, other, 0, 2),
            ],
        );
        let remove = if select { other.len() as u64 } else { 0 };
        assert_eq!(edits(&f), [(B, 0, remove, "x".to_string())], "{select}");
    }
}

/// A selection whose far end isn't held asks for that end's line, and typing over it goes in
/// once it comes; an end past a file another writer shortened comes inside it. Only the
/// caret's line was asked for, so the edit waited for good, and every key behind it
/// (Codex's batch 6 review, 8).
#[test]
fn a_selections_far_end_is_asked_for_and_kept_inside_the_file() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let starts: Vec<u64> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i as u64 + 1))
        .collect();
    let mut f = held_in(&text, &[(0, 60)]);
    f.window.panes[0].place((2, 0), false);
    f.window.panes[0].place((50, 0), true);
    f.window.panes[0].show_caret();
    f.replica.doc_mut(A).unwrap().evict(&[Lines::new(44, 60)]);
    f.key(Key::Char('x'), false);
    assert!(edits(&f).is_empty(), "{:?}", f.acts());
    let watch = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("a watch");
    assert!(
        watch.need.iter().any(|r| r.start <= 2 && 2 < r.end),
        "the anchor's line asked for: {watch:?}"
    );
    // The server's answer: what the watch needs.
    let answer = (watch.need.iter())
        .map(|r| chunk_of(A, watch.generation, &text, r.start, r.end))
        .collect();
    f.batch(0, answer);
    assert_eq!(
        edits(&f),
        [(A, starts[2], starts[50] - starts[2], "x".to_string())]
    );

    // Another writer cuts the file to ten lines under a selection of lines 50 to 55.
    let mut f = held_in(&text, &[(0, 60)]);
    f.window.panes[0].place((50, 0), false);
    f.window.panes[0].place((55, 0), true);
    f.batch(
        0,
        vec![Change::Splice {
            id: A,
            from: 1,
            to: 2,
            at: starts[10],
            remove: text.len() as u64 - starts[10],
            lines: 11,
            insert: String::new(),
            by: 0,
        }],
    );
    assert_eq!(f.window.panes[0].view().anchor, Some((10, 0)));
    // The lines it cut are asked for again, and come.
    let generation = f.replica.doc(A).unwrap().generation;
    let cut = &text[..starts[10] as usize];
    f.batch(
        0,
        vec![Change::Chunk {
            id: A,
            generation,
            revision: 2,
            chunk: Chunk {
                first: 0,
                start: 0,
                text: cut.into(),
            },
        }],
    );
    f.key(Key::Char('y'), false);
    assert_eq!(edits(&f), [(A, starts[10], 0, "y".to_string())]);
}

/// A line the server can't send, too long for any batch, is said, and typing that waited
/// for it is dropped rather than left waiting for good (Codex's batch 6 review, 9).
#[test]
fn a_line_refused_drops_what_waited_and_says_why() {
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Char('a'), false);
    assert!(!f.window.waiting.is_empty());
    let refuse = |f: &mut Fixture| {
        f.window.reply(
            &f.replica,
            &Reply {
                serial: 0,
                outcome: cellix_wire::state::Outcome::Rejected,
                revision: 1,
                correction: Some("Line 41 of a.txt is too long to show".into()),
                // From a server before 1.30, which doesn't say what it's about.
                refused: None,
            },
        );
        f.draw();
    };
    refuse(&mut f);
    assert!(f.window.waiting.is_empty());
    assert_eq!(
        f.window.said.as_deref(),
        Some("Line 41 of a.txt is too long to show: what waited for lines was dropped")
    );
    let generation = f.replica.doc(A).unwrap().generation;
    f.batch(0, vec![chunk_of(A, generation, &text, 30, 40)]);
    assert!(edits(&f).is_empty(), "{:?}", f.acts());
    // Typed there again, the line, still marked as on its way, is asked for again rather
    // than waited for, and refused again: the window doesn't wait for good.
    f.sent.clear();
    f.key(Key::Char('b'), false);
    let watch = (f.sent.iter())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("asked again");
    assert!(
        watch.need.iter().any(|r| r.start <= 40 && 40 < r.end),
        "{watch:?}"
    );
    refuse(&mut f);
    assert!(f.window.waiting.is_empty());
    f.key(Key::Up, false);
    assert_eq!(f.window.panes[0].view().caret, (39, 0), "keys go in again");
}

/// Ctrl+Shift+P opens the command palette over the window, as a frame window's does: what's
/// typed goes into its field, not the file, and picks out the commands it fits, the keys
/// move the pick over the headings, and Enter sends the command picked to the file in front
/// by its id. Select All is the window's own and sends nothing. Esc and a press outside close
/// it, and the command run last leads the list the next time, under RECENTLY USED.
#[test]
fn the_palette_runs_a_command_on_the_file_in_front() {
    let mut f = fixture("one\ntwo\n");
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    f.draw();
    let open = |f: &mut Fixture| {
        f.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
            repeat: false,
        })
    };
    let screen = |f: &Fixture| (0..24).map(|y| f.row(y)).collect::<Vec<_>>().join("\n");
    let commands = |f: &Fixture| -> Vec<(ObjectId, Action)> {
        (f.acts().iter())
            .map(|a| (a.target, a.action.clone()))
            .collect()
    };
    open(&mut f);
    let shown = screen(&f);
    assert!(f.window.palette.is_open());
    assert!(shown.contains("Type to search"), "{shown}");
    assert!(shown.contains("Edit: Duplicate Line"), "{shown}");
    let menu = region::key((
        std::mem::discriminant(&RegionKind::Menu),
        region::key("palette"),
    ));
    assert!(
        (f.grid.regions().iter()).any(|r| r.kind == RegionKind::Menu && r.id == menu),
        "drawn as the palette"
    );
    f.sent.clear();

    f.input(Input::Text("undo".into()));
    let shown = screen(&f);
    assert!(
        shown.contains("Edit: Undo") && shown.contains("Ctrl+Z"),
        "{shown}"
    );
    assert!(!shown.contains("Duplicate Line"), "{shown}");
    assert_eq!(f.window.pending(), 0, "nothing typed into the file");
    assert!(f.acts().is_empty(), "{:?}", f.acts());
    f.key(Key::Enter, false);
    assert!(!f.window.palette.is_open(), "closed once a command runs");
    assert_eq!(commands(&f), [(A, Action::Command("undo".into()))]);
    f.sent.clear();

    open(&mut f);
    let shown = screen(&f);
    let lines: Vec<&str> = shown.lines().collect();
    let at = (lines.iter())
        .position(|l| l.contains("RECENTLY USED"))
        .unwrap_or_else(|| panic!("{shown}"));
    assert!(lines[at + 1].contains("Edit: Undo"), "{shown}");
    assert!(lines[at + 2].contains("OTHER COMMANDS"), "{shown}");
    // Down steps over the heading to the first of the other commands.
    // It's Accept Proposed Change, which only a server of this version takes.
    f.replica.minor = cellix_wire::MINOR;
    f.key(Key::Down, false);
    f.key(Key::Enter, false);
    let first = commands(&f);
    assert_eq!(first.len(), 1, "{first:?}");
    assert!(
        matches!(&first[0].1, Action::Command(id) if id != "undo"),
        "{first:?}"
    );
    f.sent.clear();

    open(&mut f);
    f.input(Input::Text("select all".into()));
    f.key(Key::Enter, false);
    assert!(f.acts().is_empty(), "the window selects: {:?}", f.acts());
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied, ["one\ntwo\n"], "all of it was selected");

    open(&mut f);
    f.key(Key::Esc, false);
    assert!(!f.window.palette.is_open(), "Esc closes it");
    open(&mut f);
    f.press(0, 23);
    assert!(!f.window.palette.is_open(), "a press outside closes it");
    assert!(f.acts().is_empty(), "{:?}", f.acts());
}

/// The palette offers what works on the workspace, as the agents and the terminal, and sends
/// those to the shell even with a file in front: a window with no file sent them nowhere, and
/// didn't list them (Desktop's restart and reconnect tests found no "Open Codex").
#[test]
fn the_palette_sends_the_agents_and_the_terminal_to_the_shell() {
    use cellix_wire::state::SHELL;
    let mut f = fixture("one\n");
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    f.draw();
    for (typed, id) in [
        ("Open Codex", "open_codex"),
        ("Open Claude Code", "open_claude"),
        ("New Terminal", "new_terminal"),
    ] {
        f.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
            repeat: false,
        });
        f.input(Input::Text(typed.into()));
        let shown = (0..24).map(|y| f.row(y)).collect::<Vec<_>>().join("\n");
        assert!(shown.contains(typed), "{shown}");
        f.sent.clear();
        f.key(Key::Enter, false);
        let sent: Vec<(ObjectId, Action)> = (f.acts().iter())
            .map(|a| (a.target, a.action.clone()))
            .collect();
        assert_eq!(sent, [(SHELL, Action::Command(id.into()))], "{typed}");
    }
}

/// Git: Review Changes is offered, and sent to the shell, only by a window whose server sends
/// Review's diff pages (1.49, #134): before it, the palette doesn't list it, and neither the
/// palette nor its key sends it, so the window says nothing it can't do. Cellix 0.41.0 is such
/// a server, and calls itself 1.46.
#[test]
fn review_changes_is_offered_only_by_a_server_that_sends_diff_pages() {
    use cellix_wire::state::{REVIEW_SINCE, SHELL};
    let mut f = fixture("one\n");
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    f.draw();
    for (minor, offered) in [(46, false), (47, false), (48, false), (REVIEW_SINCE, true)] {
        f.replica.minor = minor;
        f.input(Input::Key {
            key: Key::Char('p'),
            mods: Mods {
                ctrl: true,
                shift: true,
                ..Mods::default()
            },
            repeat: false,
        });
        // Not its whole name, which the field would show whatever the list has.
        f.input(Input::Text("review chan".into()));
        let shown = (0..24).map(|y| f.row(y)).collect::<Vec<_>>().join("\n");
        assert_eq!(
            shown.contains("Git: Review Changes"),
            offered,
            "{minor}: {shown}"
        );
        f.sent.clear();
        f.key(Key::Enter, false);
        f.key(Key::Esc, false);
        let review = |f: &Fixture| {
            (f.acts().iter())
                .filter(|a| a.target == SHELL && a.action == Action::Command("open_diff".into()))
                .count()
        };
        assert_eq!(
            review(&f),
            usize::from(offered),
            "{minor}: from the palette"
        );
        // And as the key that runs it, where the palette isn't open.
        f.sent.clear();
        let ran = f.window.command(
            &mut f.replica,
            cellix_input::Command::OpenDiff,
            &CellMeasure,
        );
        assert_eq!(ran.is_some(), offered, "{minor}: by its key");
        if let Some(out) = ran {
            f.take(out);
        }
        assert_eq!(review(&f), usize::from(offered), "{minor}: by its key");
    }
}

/// A refusal that says what it's about (1.30) drops only what waited for those lines of that
/// document under that watch: typing, Save and a copy waiting in another file, or for other
/// lines, go on once their lines come (Codex's batch 7 review, 5).
#[test]
fn a_refusal_drops_only_what_waited_for_its_own_lines() {
    use cellix_wire::state::{Outcome, Refused};
    let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
    let starts: Vec<u64> = std::iter::once(0)
        .chain(text.match_indices('\n').map(|(i, _)| i as u64 + 1))
        .collect();
    let refusal = |id, generation, line| Reply {
        serial: 0,
        outcome: Outcome::Rejected,
        revision: 1,
        correction: Some("Line is too long to show".into()),
        refused: Some(Refused {
            id,
            generation,
            lines: Lines::new(line, line + 1),
        }),
    };
    for (about, line, stale) in [(B, 40, false), (A, 55, false), (A, 40, true)] {
        let mut f = held_in(&text, &[(0, 12)]);
        f.window.panes[0].place((40, 0), false);
        f.key(Key::Char('a'), false);
        f.key(Key::Char('s'), true);
        assert_eq!(f.window.waiting.len(), 2);
        let generation = f.replica.doc(A).unwrap().generation;
        let generation = if stale {
            generation.wrapping_sub(1)
        } else {
            generation
        };
        f.window
            .reply(&f.replica, &refusal(about, generation, line));
        assert_eq!(f.window.waiting.len(), 2, "kept: {about} {line} {stale}");
        let generation = f.replica.doc(A).unwrap().generation;
        f.batch(0, vec![chunk_of(A, generation, &text, 30, 50)]);
        assert_eq!(edits(&f), [(A, starts[40], 0, "a".to_string())]);
        assert!(
            (f.acts().iter()).any(|a| a.action == Action::Save),
            "{:?}",
            f.acts()
        );
    }
    // About the line typing waits for, under the watch it was asked with: it's dropped.
    let mut f = held_in(&text, &[(0, 12)]);
    f.window.panes[0].place((40, 0), false);
    f.key(Key::Char('a'), false);
    let generation = f.replica.doc(A).unwrap().generation;
    f.window.reply(&f.replica, &refusal(A, generation, 40));
    assert!(f.window.waiting.is_empty());
    assert_eq!(f.window.said.as_deref(), Some("Line is too long to show"));
}

/// Typing on the empty line after a file's last line end, once the line before it was let go
/// of, asks for that line too: the empty line is known only from it, and no chunk holds it,
/// so asked for alone nothing came and the typing waited for good (Codex's batch 7 review, 6).
#[test]
fn typing_on_the_empty_last_line_asks_for_the_line_before_it() {
    let text: String = (0..300).map(|n| format!("line {n}\n")).collect();
    let mut f = held_in(&text, &[(0, 300)]);
    f.window.panes[0].place((300, 0), false);
    f.window.panes[0].show_caret();
    // The wheel, which leaves the caret where it is.
    for _ in 0..20 {
        f.window.panes[0].scroll(301, -20);
        let out = f.window.watch(&mut f.replica);
        f.take(out);
    }
    let doc = f.replica.doc(A).unwrap();
    assert!(doc.line(299).is_none(), "the line before let go of");
    assert!(
        doc.line(300).is_none(),
        "and with it what the empty line is known by"
    );
    f.key(Key::Char('x'), false);
    assert!(edits(&f).is_empty(), "{:?}", f.acts());
    let watch = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        })
        .expect("a watch");
    // The server's answer: the lines the watch needs that hold bytes, as it sends no chunk
    // for the empty last line.
    let answer: Vec<Change> = (watch.need.iter())
        .filter(|r| r.start < 300)
        .map(|r| chunk_of(A, watch.generation, &text, r.start, r.end.min(300)))
        .collect();
    assert!(!answer.is_empty(), "the line before asked for: {watch:?}");
    f.batch(0, answer);
    assert_eq!(edits(&f), [(A, text.len() as u64, 0, "x".to_string())]);
}

/// End, and other keys that move by a line's length, wait for a line not here yet, in order
/// with what's typed after them: taking an unknown line as empty put End at column 0, and
/// the typing after it before the line's text (Codex's batch 7 review, 7).
#[test]
fn a_move_by_a_line_not_here_yet_waits_for_it_with_the_typing_after() {
    let mut f = held_in("abc\ndef\n", &[]);
    f.key(Key::End, false);
    f.key(Key::Char('x'), false);
    assert!(edits(&f).is_empty(), "{:?}", f.acts());
    let generation = f.replica.doc(A).unwrap().generation;
    f.batch(0, vec![chunk_of(A, generation, "abc\ndef\n", 0, 2)]);
    assert_eq!(edits(&f), [(A, 3, 0, "x".to_string())]);

    // Shift+End selects to the end once the line comes, and typing replaces it.
    let mut f = held_in("abc\ndef\n", &[]);
    f.input(Input::Key {
        key: Key::End,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    f.key(Key::Char('y'), false);
    let generation = f.replica.doc(A).unwrap().generation;
    f.batch(0, vec![chunk_of(A, generation, "abc\ndef\n", 0, 2)]);
    assert_eq!(edits(&f), [(A, 0, 3, "y".to_string())]);

    // Down to a line not here keeps its column once it comes.
    let mut f = held_in("abcdef\nxy\nlonger\n", &[(0, 1)]);
    f.window.panes[0].place((0, 5), false);
    f.key(Key::Down, false);
    f.key(Key::Char('z'), false);
    let generation = f.replica.doc(A).unwrap().generation;
    f.batch(
        0,
        vec![chunk_of(A, generation, "abcdef\nxy\nlonger\n", 1, 3)],
    );
    assert_eq!(edits(&f), [(A, 9, 0, "z".to_string())]);
}

/// A pane's text, line numbers, selection and missing lines are drawn in the window's own
/// theme, as its tabs are: a light window's panes were dark, a fixed style under a light tab
/// row (claude-dstate's Desktop scene in the light theme).
#[test]
fn a_panes_body_is_drawn_in_the_windows_theme() {
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let text: String = (0..60).map(|n| format!("line {n}\n")).collect();
        let mut f = held_in(&text, &[(0, 3)]);
        f.window.theme = theme;
        f.window.panes[0].place((0, 0), false);
        f.window.panes[0].place((0, 4), true);
        f.draw();
        let (w, h) = f.window.size;
        let y = (0..h)
            .find(|y| f.grid.row_text(*y).contains("line 0"))
            .expect("line 0 drawn");
        let x = f.grid.row_text(y).find("line 0").unwrap() as u16;
        assert_eq!(f.grid.cell(x, y).style.bg, theme.selection, "the selection");
        // The caret's line, on the current line's ground with its number emphasised.
        let ground = Style {
            bg: theme.line,
            ..theme.text
        };
        assert_eq!(f.grid.cell(x + 4, y).style, ground, "the text after it");
        let number = Style {
            fg: theme.number_active,
            bg: theme.line,
            ..theme.gutter
        };
        assert_eq!(f.grid.cell(x - 4, y).style, number, "the line number");
        assert_eq!(
            f.grid.cell(w - 1, y).style.bg,
            theme.line,
            "the row's end, under the scrollbar"
        );
        let missing = (0..h)
            .find(|y| f.grid.row_text(*y).contains('…'))
            .expect("a line not here");
        assert_eq!(f.grid.cell(w - 1, missing).style.bg, theme.text.bg);
        let _ = w;
    }
}

/// A document's lines are drawn in the colours the server's highlighter gave them, through
/// the window's own theme, in the dark theme and the light alike.
#[test]
fn a_documents_code_is_coloured_by_the_windows_theme() {
    use cellix_wire::state::{Run, Token};
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("fn main() {}\n");
        f.window.theme = theme;
        let runs = vec![
            Run {
                start: 0,
                end: 2,
                token: Token::Keyword,
            },
            Run {
                start: 3,
                end: 7,
                token: Token::Function,
            },
        ];
        f.batch(
            0,
            vec![Change::Colours {
                id: A,
                revision: 1,
                lines: vec![(0, runs)],
            }],
        );
        f.draw();
        let y = (0..f.grid.height())
            .find(|y| f.grid.row_text(*y).contains("fn main"))
            .expect("the line drawn");
        let x = f.grid.row_text(y).find("fn main").unwrap() as u16;
        assert_eq!(f.grid.cell(x, y).style.fg, theme.keyword, "fn");
        assert_eq!(f.grid.cell(x + 3, y).style.fg, theme.function, "main");
        assert_eq!(f.grid.cell(x + 7, y).style.fg, theme.text.fg, "(");
        // The caret's line, on the current line's ground.
        assert_eq!(f.grid.cell(x, y).style.bg, theme.line);
    }
}

const PROGRAM: ObjectId = 9;

/// A window of 120 × 12 holding `hello` as document A, whose shell lists a shell program
/// with `$ ls` on its screen, as the server sends one once it's watched.
fn with_program() -> Fixture {
    use cellix_wire::state::ProgramTab;
    use cellix_wire::state::program::{Cursor, Head as ProgramHead, Line, Row, Shape, Span};
    let mut f = fixture("hello\n");
    let out = f.window.resize(&mut f.replica, (120, 12));
    f.take(out);
    // One started later opens no pane by itself: the person's own does.
    f.window.side.bring();
    f.window.side.focused = false;
    f.batch(
        0,
        vec![Change::Shell(Shell {
            revision: 2,
            tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
            programs: vec![ProgramTab {
                id: PROGRAM,
                label: "zsh".into(),
                shell: true,
                ..ProgramTab::default()
            }],
            ..Shell::default()
        })],
    );
    let generation = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == PROGRAM => Some(w.generation),
            _ => None,
        })
        .expect("the program in front is watched");
    let line = |at, text: &str| Line {
        at,
        row: Row {
            spans: vec![Span {
                text: text.into(),
                ..Span::default()
            }],
        },
    };
    f.batch(
        0,
        vec![
            Change::Program {
                id: PROGRAM,
                head: ProgramHead {
                    columns: 50,
                    rows: 9,
                    epoch: 1,
                    cursor: Some(Cursor {
                        column: 2,
                        row: 0,
                        shape: Shape::Bar,
                        blinks: false,
                    }),
                    ..ProgramHead::default()
                },
            },
            Change::Lines {
                id: PROGRAM,
                generation,
                lines: vec![line(0, "$ ls")],
            },
        ],
    );
    f
}

fn run(f: &mut Fixture, command: cellix_input::Command) {
    f.draw();
    let out = (f.window.command(&mut f.replica, command, &CellMeasure)).expect("it has a way");
    f.take(out);
    f.draw();
}

/// A split shows the file twice, the new pane with the keyboard. Its file closing takes the
/// pane with it, and the last pane stays.
/// As on frames, what's said goes before the caret's place, and says where it was cut.
#[test]
fn a_state_message_too_long_for_its_row_goes_first_and_ends_in_dots() {
    let mut f = with_program();
    let out = f.window.resize(&mut f.replica, (45, 12));
    f.take(out);
    f.draw_only();
    let y = f.window.layout().status.y;
    assert!(f.row(y).contains("Ln 1, Col 1"), "{}", f.row(y));
    f.window.said =
        Some("Still runs: cargo test, paper-mill. 1 asked to end: 1 still runs.".into());
    f.draw_only();
    let status = f.row(y);
    assert!(status.contains("Still runs: cargo"), "{status}");
    assert!(status.contains('…') && !status.contains("Ln 1"), "{status}");
    let kept = status.split_once('…').unwrap().0;
    let last = kept.split_whitespace().last().unwrap();
    let message = "Still runs: cargo test, paper-mill. 1 asked to end: 1 still runs.";
    assert!(
        message.split_whitespace().any(|word| word == last),
        "cut at a word: {status}"
    );
}

#[test]
fn a_state_split_stands_beside_the_file_and_goes_with_its_own() {
    use cellix_input::Command;
    let mut f = with_program();
    run(&mut f, Command::SplitPane);
    assert_eq!((f.window.panes.len(), f.window.focus), (2, 1));
    assert_eq!(f.row(1).matches("hello").count(), 2, "{}", f.row(1));
    f.window.panes[1].doc = Some(B);
    run(&mut f, Command::FocusNextPane);
    assert_eq!(f.window.active(), Some(A));
    let without_b = Shell {
        revision: 3,
        tabs: vec![tab(A, "a.txt", false)],
        programs: f.replica.shell.programs.clone(),
        ..Shell::default()
    };
    f.batch(0, vec![Change::Shell(without_b)]);
    assert_eq!((f.window.panes.len(), f.window.active()), (1, Some(A)));
    // Too narrow for two: it says so, and one there already keeps to the one in front.
    run(&mut f, Command::SplitPane);
    let out = f.window.resize(&mut f.replica, (45, 12));
    f.take(out);
    let widths: Vec<u16> = f.window.layout().panes.iter().map(|p| p.w).collect();
    assert_eq!(widths[0], 0);
    assert!(widths[1] >= 40, "{widths:?}");
    run(&mut f, Command::SplitPane);
    assert_eq!(f.window.panes.len(), 2);
    let status = f.row(f.window.layout().status.y);
    assert!(status.contains("Not enough room to split"), "{status}");
}

/// Where the two don't fit side by side the pane stands under the file, whether or not it has
/// the keyboard, and in a window too short for that it has the window while it does.
#[test]
fn the_side_pane_stands_under_the_file_in_a_narrow_window() {
    let mut f = with_program();
    f.window.tree_on = true;
    for w in 60..88 {
        let out = f.window.resize(&mut f.replica, (w, 20));
        f.take(out);
        assert!(!f.window.side.focused);
        let layout = f.window.layout();
        let side = layout.side.unwrap();
        let rail = if w < 70 { 0 } else { 4 };
        assert!(side.under, "{w}");
        assert_eq!(side.tabs, Rect::new(rail, 11, w - rail, 1), "{w}");
        assert_eq!(side.body, Rect::new(rail + 1, 12, w - rail - 1, 7), "{w}");
        assert_eq!((layout.tabs.x, layout.tabs.w), (rail, w - rail));
        assert_eq!(layout.panes[0].bottom(), 11, "{w}");
    }
    let out = f.window.resize(&mut f.replica, (88, 20));
    f.take(out);
    assert!(!f.window.layout().side.unwrap().under);
    let out = f.window.resize(&mut f.replica, (72, 16));
    f.take(out);
    assert!(f.window.layout().side.is_none(), "too short for both");
    f.window.side.focused = true;
    let side = f.window.layout().side.unwrap();
    assert_eq!((side.under, side.tabs.y, side.tabs.w), (false, 0, 68));
}

#[test]
fn the_side_pane_keeps_the_views_and_the_tree_can_open_in_a_crowded_window() {
    let mut f = with_program();
    f.replica.kinds.push("Folder".into());
    f.window.tree_on = true;
    let out = f.window.resize(&mut f.replica, (119, 30));
    f.take(out);
    let layout = f.window.layout();
    assert!(layout.tree.is_none());
    assert_eq!(layout.tabs.x, 4);
    assert_eq!(layout.side.unwrap().divider.x, 67);
    run(&mut f, cellix_input::Command::ToggleSidebar);
    assert!(f.window.layout().tree.is_some());
    run(&mut f, cellix_input::Command::ToggleSidebar);
    assert_eq!(f.window.layout(), layout);
}

#[test]
fn the_side_divider_stays_with_the_program_ports_and_comments() {
    use cellix_input::Command;
    let mut f = with_program();
    f.replica.minor = cellix_wire::MINOR;
    let area = f.window.layout().side.unwrap();
    for command in [Command::ShowComments, Command::ShowPorts] {
        run(&mut f, command);
        assert!(f.window.side.active.is_none());
        assert_eq!(f.window.layout().side, Some(area));
        assert_eq!(area.panel(), Rect::new(65, 1, 55, 10));
        assert_eq!(area.screen(), Rect::new(66, 1, 54, 10));
        f.press(area.divider.x, 5);
        assert!(f.window.side.dragging);
        f.input(Input::Mouse {
            kind: MouseKind::Up,
            x: area.divider.x as f32 + 0.5,
            y: 5.5,
            steps: 1,
            mods: Mods::default(),
        });
        assert!(!f.window.side.dragging);
    }
    let tab = f
        .window
        .hits
        .iter()
        .find(|(_, hit)| *hit == Hit::Program(PROGRAM))
        .unwrap()
        .0;
    f.press(tab.x + 1, tab.y);
    assert_eq!(f.window.side.active, Some(PROGRAM));
    assert_eq!(f.window.layout().side, Some(area));
}

#[test]
fn a_cell_program_keeps_its_words_clear_of_the_file_scrollbar_and_window_edge() {
    use cellix_wire::state::program::{Head, Line, Row, Span};
    let mut f = with_program();
    let area = f.window.layout().side.unwrap();
    let track = f.window.panes[0].track().unwrap();
    assert_eq!(track.right(), area.divider.x);
    let generation = f
        .sent
        .iter()
        .rev()
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == PROGRAM => Some(w.generation),
            _ => None,
        })
        .unwrap();
    let line = |at, text| Line {
        at,
        row: Row {
            spans: vec![Span {
                text,
                ..Span::default()
            }],
        },
    };
    f.batch(
        0,
        vec![
            Change::Program {
                id: PROGRAM,
                head: Head {
                    columns: 54,
                    rows: 10,
                    epoch: 1,
                    ..Head::default()
                },
            },
            Change::Lines {
                id: PROGRAM,
                generation,
                lines: vec![
                    line(0, format!("left{:>49}", "right")),
                    line(1, format!("{:>54}", "end")),
                ],
            },
        ],
    );
    assert_eq!(f.grid.cell(area.divider.x, 1).symbol.as_str(), " ");
    assert_eq!(f.grid.cell(66, 1).symbol.as_str(), "l");
    assert_eq!(f.grid.cell(118, 1).symbol.as_str(), "t");
    assert_eq!(f.grid.cell(119, 1).symbol.as_str(), " ");
    // A program that uses its very last column can still write it.
    assert_eq!(f.grid.cell(119, 2).symbol.as_str(), "d");
}

/// A second press on a tab gives the editor the window, and what opens behind it gives the
/// window back.
#[test]
fn a_state_editor_given_the_window_gives_it_back_for_what_opens_behind() {
    use cellix_input::Command;
    let mut f = with_program();
    f.replica.minor = cellix_wire::MINOR;
    let tab = f.window.layout().tabs;
    f.press(tab.x + 3, 0);
    f.press(tab.x + 3, 0);
    let layout = f.window.layout();
    assert!(layout.side.is_none() && layout.tree.is_none());
    assert_eq!(layout.panes[0].right(), 120);
    f.draw_only();
    let status = f.row(layout.status.y);
    assert!(
        status.contains("Sidebar and panes hidden while a.txt is"),
        "{status}"
    );
    run(&mut f, Command::MaximizePane);
    f.draw_only();
    let status = f.row(layout.status.y);
    assert!(status.contains("a.txt hidden while the pane"), "{status}");
    let side = f.window.layout().side.expect("the pane took the window");
    assert_eq!(side.tabs.right(), 120);
    assert!(f.window.side.maximized && f.window.side.focused);
    run(&mut f, Command::MaximizeEditor);
    assert!(f.window.layout().side.is_none());
    run(&mut f, Command::ShowComments);
    assert!(
        f.window.layout().side.is_some(),
        "Comments came out from behind"
    );
    f.draw_only();
    let status = f.row(layout.status.y);
    assert!(!status.contains("hidden while"), "{status}");
}

/// A program's cursor, a cell tall on the first row, stands off the line under the tabs where
/// there's room, as on frames: the pane's ground is painted over the row's top, and the line
/// over that.
#[test]
fn a_state_programs_first_row_stands_clear_of_the_tabs_line() {
    use cellix_render::{FontMeasure, Paint};
    let mut f = with_program();
    let mut painted = |measure: &dyn Measure| {
        let mut grid = Grid::new(120, 12, Style::default());
        f.window.draw(&f.replica, &mut grid, measure);
        f.window.draw(&f.replica, &mut grid, measure);
        let body = f.window.layout().side.expect("the side pane").body;
        let top = i32::from(body.y) * cellix_render::UNIT;
        let left = i32::from(body.x) * cellix_render::UNIT;
        let band = grid.paint.iter().rposition(
            |p| matches!(p, Paint::Image { bounds, .. } if (bounds.x, bounds.y) == (left, top)),
        );
        let line = grid.paint.iter().rposition(
            |p| matches!(p, Paint::Hairline { bounds, .. } if bounds.y == top && bounds.x <= left),
        );
        (band, line)
    };
    let (band, line) = painted(&FontMeasure::new(17, 50).with_type_row(37));
    assert!(band.expect("a band") < line.expect("the tabs' line"));
    assert_eq!(painted(&FontMeasure::new(17, 37)).0, None, "a tight row");
    assert_eq!(painted(&CellMeasure).0, None);
}

/// A press on a line's number takes the caret to where the line starts, as on frames.
#[test]
fn a_press_on_a_line_number_goes_to_where_its_line_starts() {
    let mut f = fixture("alpha\nbeta\n");
    f.press(1, 2);
    assert_eq!(f.window.panes[0].view().caret, (1, 0));
    let code = f.window.panes[0].code_column();
    f.press(code + 3, 1);
    assert_eq!(f.window.panes[0].view().caret, (0, 3));
    f.press(code - 1, 1);
    assert_eq!(f.window.panes[0].view().caret, (0, 0));
}

/// A file indented with tabs keeps its shape, a line stands down each level of indentation,
/// and a press lands on the character under it.
#[test]
fn a_state_file_keeps_its_indentation_and_shows_its_levels() {
    let mut f = fixture_named("fn a() {\n\tif b {\n\t\tgo();\n\n    ok\n", "src/a.go");
    let mut shell = f.replica.shell.clone();
    shell.revision += 1;
    shell.tabs[0].facts = Some(cellix_wire::state::Facts {
        tabs: true,
        indent: 4,
        ..Default::default()
    });
    f.batch(0, vec![Change::Shell(shell)]);
    f.draw();
    let code = f.window.panes[0].code_column();
    let row = |f: &Fixture, y| {
        (f.grid.row_text(y).chars())
            .skip(usize::from(code))
            .collect::<String>()
    };
    assert!(row(&f, 1).starts_with("fn a() {"), "{}", f.grid.text());
    assert!(row(&f, 2).starts_with("│   if b {"), "{}", f.grid.text());
    assert!(row(&f, 3).starts_with("│   │   go();"), "{}", f.grid.text());
    assert!(!row(&f, 4).contains('│'), "a blank line has none");
    assert!(row(&f, 5).starts_with("│   ok"), "{}", f.grid.text());
    f.press(code + 8, 3);
    assert_eq!(f.window.panes[0].view().caret, (2, 2));
    f.press(code + 5, 3);
    assert_eq!(f.window.panes[0].view().caret, (2, 1), "in the second tab");
}

/// Comments, the terminal and the layouts are in reach at the window's top right, over the files' tabs or
/// on the side pane's row before its own button, and neither row's tabs run under them.
#[test]
fn a_state_windows_top_right_opens_its_comments_and_terminal() {
    let mut f = with_program();
    let out = f.window.resize(&mut f.replica, (120, 30));
    f.take(out);
    f.draw();
    let at = |f: &Fixture, i| {
        let found = f.window.hits.iter().find(|(_, hit)| *hit == Hit::Corner(i));
        found
            .unwrap_or_else(|| panic!("no {i}: {}", f.grid.text()))
            .0
    };
    let clear = |f: &Fixture| {
        let tabs = |hit: &Hit| {
            matches!(
                hit,
                Hit::Tab(_) | Hit::Close(_) | Hit::Program(_) | Hit::StartProgram
            )
        };
        let end = (f.window.hits.iter())
            .filter(|(cell, hit)| tabs(hit) && cell.x < at(f, 0).x + 20)
            .map(|(cell, _)| cell.right())
            .max();
        assert!(end.is_none_or(|end| end <= at(f, 0).x), "{}", f.grid.text());
    };
    let shown = |f: &Fixture| (f.window.hits.iter()).any(|(_, hit)| matches!(hit, Hit::Corner(_)));
    assert!(!shown(&f), "a server with no comments to show");
    f.replica.minor = cellix_wire::comments::SINCE;
    f.draw();
    let side = f.window.layout().side.expect("the side pane");
    assert!(at(&f, 0).x > side.tabs.x && at(&f, 4).right() < side.tabs.right());
    clear(&f);
    // With the pane put away they stand at the end of the files' tabs.
    f.window.side.put_away();
    f.draw();
    assert!(f.window.layout().side.is_none());
    // The button that shows the pane again is the last thing in the row, after them.
    let toggle = (f.window.hits.iter()).find(|(_, hit)| *hit == Hit::SideToggle);
    let toggle = toggle.expect("what shows the pane").0;
    assert_eq!(toggle.right(), 119, "{}", f.grid.text());
    assert!(at(&f, 4).right() <= toggle.x, "{}", f.grid.text());
    clear(&f);
    f.sent.clear();
    let cell = at(&f, 1);
    f.press(cell.x + 1, 0);
    let sent = (f.sent.iter())
        .any(|m| matches!(m, ClientMsg::Act(act) if act.action == Action::Command("toggle_terminal".into())));
    assert!(sent, "{:?}", f.sent);
    let cell = at(&f, 0);
    f.press(cell.x + 1, 0);
    assert!(
        f.window.side.shows(side::Panel::Comments),
        "{}",
        f.grid.text()
    );
    let cell = at(&f, 0);
    f.press(cell.x + 1, 0);
    assert!(!f.window.side.shows(side::Panel::Comments), "pressed again");
    // No room beside a tab, in a window too short for the pane to stand under the file: none,
    // rather than one over it.
    f.window.side.focused = true;
    let out = f.window.resize(&mut f.replica, (24, 14));
    f.take(out);
    assert!(f.window.layout().side.is_some());
    f.draw();
    assert!(!shown(&f), "{}", f.grid.text());
}

/// The file's path stands under its tab where there's room, as on frames, and a page of the
/// app's own has the row to itself.
#[test]
fn a_state_file_says_where_it_is_under_its_tab() {
    let mut f = fixture_named("one\ntwo\n", "src/deep/a.txt");
    assert_eq!(f.window.layout().panes[0].y, 1, "no room at 40 by 8");
    let out = f.window.resize(&mut f.replica, (120, 30));
    f.take(out);
    f.draw();
    assert!(
        f.grid.row_text(1).contains("src › deep › a.txt"),
        "{}",
        f.grid.text()
    );
    assert_eq!(f.window.layout().panes[0].y, 2);
    assert!(f.grid.row_text(2).contains("one"), "{}", f.grid.text());
}

/// With something maximized the views keep their columns, and one brings the sidebar back
/// rather than put away what isn't seen, as on frames.
#[test]
fn a_state_sidebar_comes_back_by_its_view_from_behind_what_is_maximized() {
    use cellix_input::Command;
    let mut f = with_program();
    f.replica.minor = cellix_wire::MINOR;
    f.window.tree_on = true;
    f.window.lay_out();
    let tree = f.window.layout().tree.expect("a sidebar");
    for (command, view) in [(Command::MaximizePane, 0), (Command::MaximizeEditor, 0)] {
        run(&mut f, command);
        let layout = f.window.layout();
        assert!(layout.tree.is_none());
        assert_eq!(layout.tabs.x.max(layout.side.map_or(0, |s| s.tabs.x)), 4);
        f.draw_only();
        assert!(f.window.hits.iter().any(|(_, hit)| *hit == Hit::View(view)));
        f.press(1, 0);
        assert_eq!(f.window.layout().tree, Some(tree), "{command:?}");
    }
    run(&mut f, Command::MaximizeEditor);
    run(&mut f, Command::ToggleSidebar);
    assert_eq!(f.window.layout().tree, Some(tree));
    // Put away by itself, its views stay too.
    run(&mut f, Command::ToggleSidebar);
    assert_eq!(
        (f.window.layout().tree, f.window.layout().tabs.x),
        (None, 4)
    );
}

/// An agent working in a pane given the window opens a file: the file shows, and the
/// keyboard stays with the agent, as on frames.
#[test]
fn a_state_file_an_agent_opens_leaves_the_keyboard_with_the_agent() {
    use cellix_input::Command;
    let mut f = with_program();
    f.replica.minor = cellix_wire::MINOR;
    run(&mut f, Command::MaximizePane);
    assert!(f.window.side.maximized && f.window.side.focused);
    assert_eq!(f.window.active(), Some(A));
    f.batch(0, vec![Change::Brought { id: B, line: None }]);
    assert_eq!(f.window.active(), Some(B));
    assert!(!f.window.side.maximized && f.window.side.focused);
    assert!(f.window.layout().panes[0].w > 0);
}

/// Close Side Pane hides it and leaves it hidden; Show Agents hides and shows it, as on frames.
#[test]
fn the_side_pane_is_hidden_and_shown_by_name() {
    use cellix_input::Command;
    let mut f = with_program();
    f.draw();
    assert!(f.window.layout().side.is_some());
    for (command, shown) in [
        (Command::CloseDock, false),
        (Command::CloseDock, false),
        (Command::ShowAgents, true),
        (Command::ShowAgents, false),
    ] {
        assert!(f.window.run_command(&mut f.replica, command).is_some());
        f.draw();
        assert_eq!(f.window.layout().side.is_some(), shown, "{command:?}");
    }
}

/// The side pane stands at the window's right, beside the editor, as the frame route's does:
/// its program's tab and screen there, the editor's tabs and text left of the line between
/// them, the status row under both, and the program sized to the pane's body.
#[test]
fn a_window_shows_its_side_panes_program_beside_the_editor() {
    let f = with_program();
    let layout = f.window.layout();
    let side = layout.side.expect("the side pane shows");
    assert_eq!(side.tabs.right(), 120);
    assert!(side.body.w >= 40, "{side:?}");
    // With no sidebar, 55 of 120 columns belong to the pane including its
    // divider. On cells the PTY uses all 54 beyond it, through column 119.
    assert_eq!(side.divider.x, 65);
    assert_eq!((side.body.x, side.body.right(), side.body.w), (66, 120, 54));
    assert_eq!(layout.tabs.right(), side.divider.x);
    assert!(layout.panes.iter().all(|p| p.right() <= side.divider.x));
    assert_eq!(layout.status.w, 120, "the status row runs under both");
    let tabs_row = f.row(0);
    assert!(
        tabs_row[side.tabs.x as usize..].contains("zsh"),
        "{tabs_row}"
    );
    let screen = f.row(side.body.y);
    assert!(
        screen[side.body.x as usize..].starts_with("$ ls"),
        "{screen}"
    );
    assert!(f.row(1)[..side.divider.x as usize].contains("hello"));
    let sized = f.acts().into_iter().any(|a| {
        a.target == PROGRAM
            && a.action
                == Action::Resize {
                    columns: side.body.w,
                    rows: side.body.h,
                }
    });
    assert!(sized, "{:?}", f.acts());
}

#[test]
fn a_state_window_matches_uploads_to_the_request_and_checks_the_server_version() {
    use cellix_wire::{FileItem, Paste, STORE_PASTE_SINCE};
    let mut f = fixture("text");
    let request = |f: &mut Fixture| {
        f.window.paste_data(
            &mut f.replica,
            Paste::Files(vec![FileItem {
                name: "notes".into(),
                bytes: vec![1],
            }]),
            &CellMeasure,
        )
    };
    f.replica.minor = STORE_PASTE_SINCE - 1;
    assert!(request(&mut f).is_empty());
    assert!(
        f.window
            .said
            .as_deref()
            .unwrap()
            .contains("Update the server")
    );
    f.replica.minor = STORE_PASTE_SINCE;
    let number = |f: &mut Fixture| match request(f).as_slice() {
        [Out::Send(ClientMsg::StorePaste { number, .. })] => *number,
        other => panic!("expected an upload, got {other:?}"),
    };
    let first = number(&mut f);
    let second = number(&mut f);
    assert_ne!(first, second);
    let receive = |f: &mut Fixture, id, name: &str| {
        let out = f
            .window
            .stored_paste(&mut f.replica, id, vec![name.into()], None);
        f.take(out);
        f.draw();
    };
    receive(&mut f, first, "first");
    receive(&mut f, first, "duplicate");
    receive(&mut f, second, "second");
    assert_eq!(f.shown(0), "firstsecondtext");
}

#[test]
fn a_state_window_drops_paths_only_on_the_named_program_and_never_as_keys() {
    use cellix_wire::Dropped;
    let mut f = with_program();
    f.press(8, 2);
    assert!(!f.window.side.focused);
    let body = f.window.layout().side.unwrap().body;
    let at = (f32::from(body.x + 2), f32::from(body.y + 1));
    f.sent.clear();
    let out = f
        .window
        .drop_items(&mut f.replica, at, &[Dropped::Path("two words".into())]);
    f.take(out);
    let acts = f.acts();
    assert_eq!(acts.len(), 1);
    assert_eq!(acts[0].target, PROGRAM);
    assert_eq!(acts[0].action, Action::Paste("two\\ words".into()));
    assert!(!f.window.side.focused);
    let out = f
        .window
        .drop_items(&mut f.replica, at, &[Dropped::Path("name\n".into())]);
    assert!(out.is_empty());
    assert!(
        f.window
            .said
            .as_deref()
            .unwrap()
            .contains("control character")
    );
}

/// A press in the side pane gives it the keyboard: keys go to the program, never into the
/// file, and the file's caret is drawn as unfocused. A press in the file takes it back.
/// Ctrl+J puts the pane away from the program and brings it back with the keyboard, as the
/// frame route's terminal key does.
#[test]
fn the_side_pane_takes_the_keyboard_when_pressed_and_ctrl_j_puts_it_away() {
    let mut f = with_program();
    let side = f.window.layout().side.unwrap();
    f.press(side.body.x + 2, side.body.y + 1);
    assert!(f.window.side.focused);
    f.sent.clear();
    f.key(Key::Char('x'), false);
    let acts = f.acts();
    assert!(
        acts.iter().any(|a| a.target == PROGRAM
            && matches!(
                a.action,
                Action::Key {
                    key: Key::Char('x'),
                    ..
                }
            )),
        "{acts:?}"
    );
    assert!(
        acts.iter().all(|a| a.target == PROGRAM),
        "nothing typed into the file"
    );
    assert_eq!(
        f.grid.cursor, None,
        "the file's caret is drawn as unfocused"
    );
    let cursor = f.grid.term_cursors.first().expect("the program's cursor");
    assert_eq!(cursor.at, (side.body.x + 2, side.body.y));
    // Back to the file.
    f.press(8, 2);
    assert!(!f.window.side.focused);
    f.sent.clear();
    f.key(Key::Char('y'), false);
    assert!(f.acts().iter().all(|a| a.target == A), "{:?}", f.acts());
    // Ctrl+J: to the program, then away, its watch let go.
    f.key(Key::Char('j'), true);
    assert!(f.window.side.focused);
    f.sent.clear();
    f.key(Key::Char('j'), true);
    assert_eq!(f.window.layout().side, None);
    assert!(!f.window.side.focused);
    assert!(
        (f.sent.iter()).any(|m| matches!(m, ClientMsg::Watch(w) if w.id == PROGRAM)),
        "{:?}",
        f.sent
    );
    assert!(f.row(0).contains("a.txt"));
    assert!(!f.row(0).contains("zsh"));
    f.key(Key::Char('j'), true);
    assert!(f.window.layout().side.is_some() && f.window.side.focused);
}

/// The line between the editor and the side pane is dragged to size it, each side keeping
/// its least, and the program is sized again to fit; a question over the window still takes
/// the keys before the side pane does.
/// The pointer says what a press does where it is, as the frame route's (`App::pointer`): a
/// bar over text, the editor's and a program's, a hand over tabs and the tree's rows, and the
/// two-way arrow on the side pane's line and while it's dragged. Desktop and the terminal ask
/// it after each input.
#[test]
fn the_pointer_says_what_a_press_does_where_it_is() {
    use cellix_wire::Pointer;
    let mut f = with_program();
    let side = f.window.layout().side.unwrap();
    let moved = |f: &mut Fixture, x: u16, y: u16| {
        f.input(Input::Mouse {
            kind: MouseKind::Move,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
        f.window.pointer(&f.replica)
    };
    assert_eq!(
        f.window.pointer(&f.replica),
        Pointer::Default,
        "not moved yet"
    );
    let editor_tab = f.row(0).find("a.txt").unwrap() as u16;
    assert_eq!(
        moved(&mut f, editor_tab, 0),
        Pointer::Pointer,
        "the editor's tab"
    );
    assert_eq!(moved(&mut f, 10, 2), Pointer::Text, "the code");
    assert_eq!(
        moved(&mut f, side.divider.x, 5),
        Pointer::EwResize,
        "the line"
    );
    let program_tab = side.tabs.x as usize + f.row(0)[side.tabs.x as usize..].find("zsh").unwrap();
    assert_eq!(
        moved(&mut f, program_tab as u16, 0),
        Pointer::Pointer,
        "the program's tab"
    );
    assert_eq!(
        moved(&mut f, side.body.x + 2, side.body.y + 1),
        Pointer::Text,
        "its screen"
    );
    let foot = f.window.layout().status.y;
    assert_eq!(moved(&mut f, 1, foot), Pointer::Default, "the foot");
    // Dragged, the arrow stays with it off the line.
    f.press(side.divider.x, 5);
    f.input(Input::Mouse {
        kind: MouseKind::Drag,
        steps: 1,
        x: 80.5,
        y: 5.5,
        mods: Mods::default(),
    });
    assert_eq!(f.window.pointer(&f.replica), Pointer::EwResize);
    f.input(Input::Mouse {
        kind: MouseKind::Up,
        steps: 1,
        x: 80.5,
        y: 5.5,
        mods: Mods::default(),
    });
    let line = f.window.layout().side.unwrap().divider.x;
    assert_eq!(
        moved(&mut f, line - 3, 5),
        Pointer::Text,
        "let go, the code again"
    );

    let mut f = with_tree();
    let tree = f.window.layout().tree.expect("the tree shows");
    assert_eq!(
        moved(&mut f, tree.x + 2, tree.y + 1),
        Pointer::Pointer,
        "a row of the tree"
    );
}

#[test]
fn the_side_panes_line_is_dragged_and_a_question_comes_first() {
    use cellix_wire::state::{Button, Question};
    let mut f = with_program();
    let side = f.window.layout().side.unwrap();
    let drag = |f: &mut Fixture, kind, x: u16| {
        f.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: 5.5,
            mods: Mods::default(),
        })
    };
    drag(&mut f, MouseKind::Left, side.divider.x);
    drag(&mut f, MouseKind::Drag, 80);
    drag(&mut f, MouseKind::Up, 80);
    let dragged = f.window.layout().side.unwrap();
    assert_eq!(dragged.divider.x, 80);
    // As on frames the divider takes the first of 40 columns. The PTY has the other 39.
    assert_eq!(
        (dragged.tabs.w, dragged.body.x, dragged.body.w),
        (39, 81, 39)
    );
    assert!(f.acts().iter().any(|a| a.target == PROGRAM
        && a.action
            == Action::Resize {
                columns: 39,
                rows: dragged.body.h
            }));
    drag(&mut f, MouseKind::Left, 80);
    drag(&mut f, MouseKind::Drag, 2);
    assert!(
        f.window.layout().panes[0].w >= 20,
        "the editor keeps its least"
    );
    // A question first.
    f.press(dragged.body.x + 2, dragged.body.y + 1);
    f.batch(
        1,
        vec![Change::Question(Question {
            id: 40,
            title: "Allow this site to read the clipboard?".into(),
            detail: String::new(),
            buttons: vec![Button {
                label: "Allow".into(),
                destructive: false,
                waits: false,
            }],
            default: None,
            cancel: None,
        })],
    );
    f.sent.clear();
    f.key(Key::Char('x'), false);
    assert!(
        f.acts().iter().all(|a| a.target != PROGRAM),
        "the question takes the key: {:?}",
        f.acts()
    );
}

/// With no program in the side pane, Ctrl+J asks the server for a terminal, as the frame
/// route's key starts one, and the pane shows it with the keyboard once the shell lists it.
#[test]
fn ctrl_j_with_no_program_starts_a_terminal_in_the_side_pane() {
    use cellix_wire::state::ProgramTab;
    let mut f = fixture("hello\n");
    let out = f.window.resize(&mut f.replica, (120, 12));
    f.take(out);
    f.sent.clear();
    f.key(Key::Char('j'), true);
    let asked = f
        .acts()
        .into_iter()
        .any(|a| a.target == A && a.action == Action::Command("toggle_terminal".into()));
    assert!(asked, "{:?}", f.acts());
    assert_eq!(f.window.layout().side, None, "nothing to show yet");
    f.batch(
        0,
        vec![Change::Shell(Shell {
            revision: 2,
            tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
            programs: vec![ProgramTab {
                id: PROGRAM,
                label: "zsh".into(),
                shell: true,
                ..ProgramTab::default()
            }],
            ..Shell::default()
        })],
    );
    assert!(f.window.layout().side.is_some());
    assert!(f.window.side.focused, "it has the keyboard");
}

/// The caret's line is drawn on the theme's current-line ground, to the code's last column,
/// with its number emphasised, as the frame route's editor draws it; only while the pane has
/// the keyboard.
#[test]
fn the_carets_line_is_marked_and_its_number_emphasised() {
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("one\ntwo\nthree\n");
        f.window.theme = theme;
        f.key(Key::Down, false);
        f.draw();
        let pane = f.window.layout().panes[0];
        let (caret, other) = (pane.y + 1, pane.y + 2);
        assert_eq!(
            f.grid.cell(pane.x + 5, caret).style.bg,
            theme.line,
            "its text"
        );
        assert_eq!(
            f.grid.cell(pane.right() - 1, caret).style.bg,
            theme.line,
            "to the end"
        );
        assert_eq!(f.grid.cell(pane.x + 2, caret).style.fg, theme.number_active);
        assert_eq!(f.grid.cell(pane.x + 2, other).style.fg, theme.gutter.fg);
        assert_eq!(f.grid.cell(pane.x + 5, other).style.bg, theme.text.bg);
    }
    // Not where the keyboard is in the side pane.
    let mut f = with_program();
    let side = f.window.layout().side.unwrap();
    f.press(side.body.x + 2, side.body.y + 1);
    f.draw();
    let pane = f.window.layout().panes[0];
    let theme = f.window.theme;
    assert_eq!(f.grid.cell(pane.x + 5, pane.y).style.bg, theme.text.bg);
    assert_eq!(f.grid.cell(pane.x + 2, pane.y).style.fg, theme.gutter.fg);
}

/// A file longer than its pane shows a thumb in the pane's last column, as long as the pane
/// is to the file, which the code stops a column short of so it never meets the thumb or the
/// line beside it, and
/// which moves down as the pane scrolls. A file that fits shows none.
#[test]
fn a_pane_shows_how_much_of_its_file_it_shows_with_a_scrollbar() {
    let text: String = (1..=30)
        .map(|n| format!("line {n} {}\n", "x".repeat(60)))
        .collect();
    let mut f = fixture(&text);
    let pane = f.window.layout().panes[0];
    let track = pane.right() - 1;
    let thumb = |f: &Fixture| -> Vec<u16> {
        (pane.y..pane.bottom())
            .filter(|y| f.grid.cell(track, *y).symbol.as_str() == "▐")
            .collect()
    };
    let top = thumb(&f);
    assert_eq!(top.first(), Some(&pane.y), "{top:?}");
    assert!(top.len() < usize::from(pane.h), "{top:?}");
    assert_eq!(
        f.grid.cell(track - 2, pane.y).symbol.as_str(),
        "x",
        "the code"
    );
    assert_eq!(
        f.grid.cell(track - 1, pane.y).symbol.as_str(),
        " ",
        "a column short of it"
    );
    f.wheel(true);
    f.wheel(true);
    f.draw();
    let down = thumb(&f);
    assert!(down.first() > top.first(), "{top:?} then {down:?}");
    let f = fixture("hello\n");
    assert!(thumb(&f).is_empty(), "a file that fits");
}

/// The terminal's cells as a client's own measure.
fn cells() -> std::rc::Rc<dyn cellix_render::Measure> {
    std::rc::Rc::new(CellMeasure)
}

/// A measure with pictures that lays words out as cells do.
struct Pictures;

impl cellix_render::Measure for Pictures {
    fn advances(&self, text: &str, font: cellix_render::Font) -> std::rc::Rc<Vec<f32>> {
        CellMeasure.advances(text, font)
    }

    fn in_cells(&self) -> bool {
        false
    }
}

/// Where there are pictures the editor and the side pane are sheets on the frame, as the
/// frame route draws them: each with its corners cut round in the frame's colour and the
/// theme's line round it, the side pane's starting half way across the column between
/// them, which is the frame's. On cells there are none: the column's line says it.
#[test]
fn the_editor_and_the_side_pane_are_sheets_on_the_frame() {
    use cellix_render::{Bounds, Paint};
    let mut f = with_program();
    let theme = f.window.theme;
    f.window.draw(&f.replica, &mut f.grid, &Pictures);
    let layout = f.window.layout();
    let side = layout.side.unwrap();
    let edges = |f: &Fixture| -> Vec<Bounds> {
        (f.grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    radius,
                    fill: None,
                    border: Some(line),
                    ..
                } if *line == theme.border && *radius > 0 => Some(*bounds),
                _ => None,
            })
            .collect()
    };
    let rows = f32::from(layout.status.y);
    let left = f32::from(layout.tabs.x);
    let divider = f32::from(side.divider.x);
    let w = f32::from(f.window.size.0);
    let main = Bounds::cells(left, 0.0, divider - left, rows);
    let pane = Bounds::cells(divider + 0.5, 0.0, w - divider - 0.5, rows);
    assert_eq!(edges(&f), [main, pane]);
    let cut = (f.grid.paint.iter())
        .filter(|p| matches!(p, Paint::Corners { color, .. } if *color == theme.activity.bg))
        .count();
    assert_eq!(cut, 2, "each sheet's corners");
    // The column's half beside the file is the frame's.
    assert_eq!(f.grid.cell(side.divider.x, 3).style.bg, theme.activity.bg);
    f.draw();
    assert!(edges(&f).is_empty(), "none on cells");
}

/// Past the grid's right edge, where a terminal lets a row's picture run on over its padding,
/// is the frame's colour, as on the frame route: an added row of Review's ran on past the
/// sheet's line to the window's edge (108-state-review-88).
#[test]
fn past_a_state_windows_right_edge_is_the_frames_colour() {
    let mut f = with_program();
    let theme = f.window.theme;
    f.window.draw(&f.replica, &mut f.grid, &Pictures);
    assert_eq!(f.grid.edge, Some(theme.activity.bg));
}

/// The commands the window sent its server, in order.
fn commands(f: &Fixture) -> Vec<cellix_wire::WireCommand> {
    (f.sent.iter())
        .filter_map(|m| match m {
            ClientMsg::Command(command) => Some(command.clone()),
            _ => None,
        })
        .collect()
}

/// The cell where `words` start on row `y`, counted in cells, not bytes.
fn at_words(f: &Fixture, y: u16, words: &str) -> Option<u16> {
    let row = f.row(y);
    let byte = row.find(words)?;
    Some(row[..byte].chars().count() as u16)
}

/// Compass in a state window (#115 step 5): where the server sends it (1.32), a button at the
/// status row's right end, after the caret, opens All projects as the window's own tab over
/// the panes, and says so to the server's view, as Desktop's Show Compass does. Keys on the
/// page never edit the file under it. A project's row opens its page here, and what asks the
/// workspace (the look at it) goes to the server's Compass as an act. The tab's × and Escape
/// close it; the server's view saying it's open (Desktop's menu) opens it, sending nothing.
#[test]
fn compass_opens_from_the_status_row_as_the_windows_own_tab() {
    use cellix_wire::WireCommand;
    use cellix_wire::compass::Press;
    use cellix_wire::state::COMPASS;

    let mut f = fixture("alpha\nbeta\n");
    let out = f.window.resize(&mut f.replica, (120, 30));
    f.take(out);
    f.draw();
    let foot = 29;
    assert!(
        !f.row(foot).contains("Compass"),
        "no button before the server sends Compass: {:?}",
        f.row(foot)
    );
    let (mut shown, root) = crate::compass::tests::shown();
    // A decision open in the project, which the button counts.
    shown.projects[0].needs_you[0].kind = cellix_wire::compass::NeedKind::Decide;
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let row = f.row(foot);
    let button = at_words(&f, foot, "Compass").expect("the button");
    let caret = at_words(&f, foot, "Ln 1, Col 1").expect("the caret");
    assert!(caret < button, "the caret before the button: {row:?}");
    assert!(row.contains("1 needs you"), "{row:?}");

    f.press(button, foot);
    assert_eq!(commands(&f), [WireCommand::ShowCompass(true)]);
    let text = f.grid.text();
    assert!(f.row(0).contains("Compass"), "its tab: {:?}", f.row(0));
    assert!(
        !f.row(0).contains("a.txt"),
        "alone on the row: {:?}",
        f.row(0)
    );
    assert!(text.contains("All projects"), "{text}");
    assert!(!text.contains("alpha"), "over the file: {text}");

    // Typing on the page edits nothing.
    f.key(Key::Char('x'), false);
    f.input(Input::Text("yz".into()));
    assert!(edits(&f).is_empty(), "{:?}", edits(&f));

    // A project's row opens its page, and the look at it is the server's.
    let y = (2..foot)
        .find(|y| f.row(*y).trim_start().starts_with("sync"))
        .unwrap_or_else(|| panic!("a row for sync: {}", f.grid.text()));
    let x = at_words(&f, y, "sync").unwrap();
    f.press(x + 1, y);
    assert!(f.row(0).contains("Compass: sync"), "{:?}", f.row(0));
    let looked: Vec<_> = (f.acts().into_iter())
        .filter(|a| a.target == COMPASS)
        .map(|a| a.action.clone())
        .collect();
    assert_eq!(looked, [Action::Compass(Press::Looked(vec![root]))]);

    // The tab's × closes it.
    let tab = (f.grid.regions().iter())
        .find(|r| matches!(r.kind, RegionKind::Tab { .. }))
        .map(|r| r.bounds)
        .unwrap();
    let unit = cellix_render::UNIT;
    f.press(((tab.x + tab.w) / unit) as u16 - 2, 0);
    assert_eq!(
        commands(&f),
        [
            WireCommand::ShowCompass(true),
            WireCommand::ShowCompass(false)
        ]
    );
    assert_eq!(f.shown(0), "alpha");
    assert!(f.row(0).contains("a.txt"), "{:?}", f.row(0));

    // The server's view says it's open, as Desktop's menu leaves it: nothing goes back.
    f.sent.clear();
    f.window.show_compass(&f.replica, true);
    f.draw();
    assert!(f.grid.text().contains("All projects"));
    assert!(f.sent.is_empty(), "{:?}", f.sent);
    f.key(Key::Esc, false);
    assert!(!f.grid.text().contains("All projects"));
    assert_eq!(commands(&f), [WireCommand::ShowCompass(false)]);
}

/// A Ctrl or Cmd press on what a program's output names opens it, as on frames (1.33): a file
/// and its line go to the server as `OpenFrom` on the program, which reads it from the
/// program's folder, and the document it says it opened comes to the front with its caret on
/// that line, the keys with it. A path the program printed past the row's edge is read whole,
/// and a web address goes the same way. With Ctrl held the pointer is a hand over them, and
/// not over a word that names nothing. A server before 1.33 is asked to open the file from
/// the workspace's folder instead, without the line.
#[test]
fn a_ctrl_press_on_a_path_in_a_programs_output_opens_it_at_its_line() {
    use cellix_wire::Pointer;
    use cellix_wire::state::program::{Line, Row, Span};
    let mut f = with_program();
    f.replica.minor = 33;
    let generation = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == PROGRAM => Some(w.generation),
            _ => None,
        })
        .unwrap();
    let line = |at, text: String| Line {
        at,
        row: Row {
            spans: vec![Span {
                text,
                ..Span::default()
            }],
        },
    };
    // The program is 50 columns wide: the third line fills its row and runs on.
    let long = format!("{} src/lo", "a".repeat(43));
    assert_eq!(long.len(), 50);
    f.batch(
        0,
        vec![Change::Lines {
            id: PROGRAM,
            generation,
            lines: vec![
                line(1, "error at src/b.txt:3:7 here".into()),
                line(2, "see https://example.com/docs now".into()),
                line(3, long),
                line(4, "ng.rs:9 done".into()),
            ],
        }],
    );
    let body = f.window.layout().side.unwrap().body;
    let at = |column: u16, line: u16| (body.x + column, body.y + line);
    let mouse = |f: &mut Fixture, kind, (x, y): (u16, u16), ctrl: bool| {
        f.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods {
                ctrl,
                ..Mods::default()
            },
        });
    };
    let last = |f: &Fixture| {
        let act = f.acts().last().copied().cloned().unwrap();
        (act.target, act.action)
    };

    // The hand, with Ctrl held, over a path and an address; not over a plain word.
    mouse(&mut f, MouseKind::Move, at(12, 1), false);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Text, "no Ctrl");
    mouse(&mut f, MouseKind::Move, at(12, 1), true);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Pointer, "a path");
    mouse(&mut f, MouseKind::Move, at(25, 1), true);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Text, "a word");
    mouse(&mut f, MouseKind::Move, at(8, 2), true);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Pointer, "a link");

    // A file and its line, read from the program's folder by the server.
    mouse(&mut f, MouseKind::Left, at(12, 1), true);
    assert_eq!(
        last(&f),
        (
            PROGRAM,
            Action::OpenFrom {
                name: "src/b.txt".into(),
                line: Some(3)
            }
        )
    );
    assert_eq!(
        f.window.active(),
        Some(A),
        "nothing moves before the server says"
    );
    let serial = f.window.serial;
    f.batch(
        serial,
        vec![Change::Opened {
            id: B,
            line: Some(3),
        }],
    );
    assert_eq!(f.window.active(), Some(B));
    assert_eq!(f.window.panes[0].view().caret, (2, 0), "on its third line");
    assert!(!f.window.side.focused, "the keys go to the file");

    // A web address, and a path run on past the row's edge.
    mouse(&mut f, MouseKind::Left, at(8, 2), true);
    assert_eq!(
        last(&f),
        (
            PROGRAM,
            Action::OpenFrom {
                name: "https://example.com/docs".into(),
                line: None
            }
        )
    );
    mouse(&mut f, MouseKind::Left, at(1, 4), true);
    assert_eq!(
        last(&f),
        (
            PROGRAM,
            Action::OpenFrom {
                name: "src/long.rs".into(),
                line: Some(9)
            }
        )
    );

    // A document not listed yet comes to the front once it is.
    let serial = f.window.serial;
    f.batch(serial, vec![Change::Opened { id: 40, line: None }]);
    assert_eq!(f.window.active(), Some(B), "not listed yet");
    f.batch(
        serial,
        vec![Change::Shell(Shell {
            revision: 3,
            tabs: vec![
                tab(A, "a.txt", false),
                tab(B, "b.txt", false),
                tab(40, "src/long.rs", false),
            ],
            programs: f.replica.shell.programs.clone(),
            active: Some(A),
            ..Shell::default()
        })],
    );
    assert_eq!(f.window.active(), Some(40));

    // A server before 1.33 opens the file from the workspace's folder, at its top.
    f.replica.minor = 32;
    mouse(&mut f, MouseKind::Left, at(12, 1), true);
    assert_eq!(last(&f), (SHELL, Action::Open("src/b.txt".into())));
}

/// Find in a file (1.33): Ctrl+F opens the bar over the pane with the keyboard, the words
/// typed go to the server as a search, and the matches it sends are marked, the one after
/// the caret selected and counted; Enter and Shift+Enter go round them. Matches the server
/// sent before it took the search are of the last one and wait. A press in the text gives
/// the keyboard back to the file, Esc closes the bar and stops the search, a selection opens
/// it with its words, the file in front is the one looked through, and a server before 1.33
/// says it can't.
#[test]
fn find_asks_the_server_and_marks_and_goes_round_its_matches() {
    use cellix_wire::Pointer;
    use cellix_wire::state::Match;
    let mut f = fixture("one fn\ntwo\nfn three fn\nfour");
    let out = f.window.resize(&mut f.replica, (80, 10));
    f.take(out);
    let searches = |f: &Fixture| -> Vec<(ObjectId, String, bool)> {
        (f.acts().into_iter())
            .filter_map(|act| match &act.action {
                Action::Search { query, case, .. } => Some((act.target, query.clone(), *case)),
                _ => None,
            })
            .collect()
    };
    let m = |from: (u32, u32), to: (u32, u32)| Match { from, to };
    let found = vec![m((0, 4), (0, 6)), m((2, 0), (2, 2)), m((2, 9), (2, 11))];
    let matches = |f: &mut Fixture, through: u64, matches: Vec<Match>| {
        let revision = f.revision;
        f.batch(
            through,
            vec![Change::Matches {
                id: A,
                revision,
                matches,
                invalid: None,
            }],
        );
    };
    let code = |f: &Fixture| f.window.panes[0].code_column();
    let bg = |f: &Fixture, line: u16, column: u16| f.grid.cell(code(f) + column, 1 + line).style.bg;

    // A server before 1.33 has no Find.
    f.key(Key::Char('f'), true);
    assert_eq!(
        f.window.said.as_deref(),
        Some("This server can't find in files")
    );
    assert!(f.window.finding.is_none() && searches(&f).is_empty());
    f.replica.minor = 33;

    f.key(Key::Down, false);
    f.key(Key::Char('f'), true);
    assert!(f.window.finding.as_ref().is_some_and(|f| f.focused));
    assert!(searches(&f).is_empty(), "nothing to look for yet");
    f.input(Input::Text("fn".into()));
    assert_eq!(searches(&f), vec![(A, "fn".to_string(), false)]);
    // The bar has the keyboard, so the caret is in its field, and the caret's line in the
    // file stays marked, as on the frame route.
    assert_eq!(bg(&f, 1, 0), f.window.theme.line);
    assert_ne!(
        f.grid.cursor,
        Some((code(&f), 2)),
        "not at the file's caret"
    );
    let asked = f.acts().last().unwrap().serial;
    let bar = f.window.find_area().unwrap();
    assert_eq!(bar.y, 2, "over the pane's top right");
    let row = f.row(bar.y);
    assert!(row.contains("fn") && row.contains("No results"), "{row}");

    // Matches of the search before wait; those of this one come and are marked.
    matches(&mut f, asked - 1, vec![m((3, 0), (3, 1))]);
    assert!(f.row(bar.y).contains("No results"));
    matches(&mut f, asked, found.clone());
    assert!(f.row(bar.y).contains("2 of 3"), "{}", f.row(bar.y));
    assert_eq!(f.window.panes[0].selection(), Some(((2, 0), (2, 2))));
    let theme = f.window.theme;
    assert_eq!(bg(&f, 2, 0), theme.current_match());
    assert_eq!(bg(&f, 2, 9), theme.found);
    assert_eq!(bg(&f, 0, 4), theme.found);
    assert_ne!(bg(&f, 0, 2), theme.found);
    // Where there are pixels it's ringed in the focus colour, as the frame route rings it.
    let rings = |f: &mut Fixture| -> Vec<cellix_render::Bounds> {
        f.window.draw(&f.replica, &mut f.grid, &Pictures);
        (f.grid.paint.iter())
            .filter_map(|p| match p {
                cellix_render::Paint::Panel {
                    bounds,
                    fill: None,
                    border: Some(ring),
                    ..
                } if *ring == theme.focus => Some(*bounds),
                _ => None,
            })
            .collect()
    };
    let at = f32::from(code(&f));
    assert_eq!(
        rings(&mut f),
        [cellix_render::Bounds::cells(at, 3.0, 2.0, 1.0)]
    );
    f.draw();
    assert!(f.grid.paint.iter().all(|p| !matches!(p,
        cellix_render::Paint::Panel { border: Some(ring), fill: None, .. } if *ring == theme.focus)));

    // Enter goes on, Shift+Enter back, and round past the ends.
    f.key(Key::Enter, false);
    assert_eq!(f.window.panes[0].selection(), Some(((2, 9), (2, 11))));
    assert_eq!(bg(&f, 2, 9), theme.current_match());
    assert_eq!(bg(&f, 2, 0), theme.found);
    f.key(Key::Enter, false);
    assert!(f.row(bar.y).contains("1 of 3"));
    f.input(Input::Key {
        key: Key::Enter,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert!(f.row(bar.y).contains("3 of 3"));

    // Alt+C asks again with case; found again after an edit, it stays where it was.
    f.input(Input::Key {
        key: Key::Char('c'),
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert_eq!(searches(&f).last(), Some(&(A, "fn".to_string(), true)));
    let asked = f.acts().last().unwrap().serial;
    matches(&mut f, asked, found.clone());
    let on = f.window.finding.as_ref().unwrap().current;
    matches(&mut f, asked, found[1..].to_vec());
    assert_eq!(f.window.finding.as_ref().unwrap().current, on.min(1));

    // The pointer: a bar over its words, the arrow over its buttons.
    let (field, ..) = crate::find::layout(bar, false);
    f.input(Input::Mouse {
        kind: MouseKind::Move,
        steps: 1,
        x: f32::from(field.x) + 1.5,
        y: f32::from(bar.y) + 0.5,
        mods: Mods::default(),
    });
    assert_eq!(f.window.pointer(&f.replica), Pointer::Text);
    f.input(Input::Mouse {
        kind: MouseKind::Move,
        steps: 1,
        x: f32::from(bar.right()) - 1.5,
        y: f32::from(bar.y) + 0.5,
        mods: Mods::default(),
    });
    assert_eq!(f.window.pointer(&f.replica), Pointer::Default);

    // A press in the text gives the file the keyboard, the bar staying.
    let sent = f.acts().len();
    f.press(code(&f), 4);
    f.input(Input::Text("x".into()));
    assert!(f.window.finding.as_ref().is_some_and(|f| !f.focused));
    // It asks what completes the word too, at 1.33.
    let acts = f.acts();
    let edits = acts[sent..]
        .iter()
        .filter(|a| matches!(a.action, Action::Edit { .. }));
    assert_eq!(edits.count(), 1, "typed into the file");

    // Esc closes it, and the server stops looking; the marks go with it.
    f.key(Key::Esc, false);
    assert!(f.window.finding.is_none());
    assert_eq!(searches(&f).last(), Some(&(A, String::new(), false)));
    assert_ne!(bg(&f, 2, 9), theme.found);

    // Opened again on a selection it looks for those words, through the file in front,
    // which follows the tabs.
    f.key(Key::Home, false);
    f.input(Input::Key {
        key: Key::Right,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    f.key(Key::Char('f'), true);
    let words = f
        .window
        .finding
        .as_ref()
        .unwrap()
        .find
        .query
        .text()
        .to_string();
    assert_eq!(words, "x", "of the line typed into, now xfour");
    assert_eq!(searches(&f).last(), Some(&(A, "x".to_string(), false)));
    f.key(Key::PageDown, true);
    assert_eq!(f.window.active(), Some(B));
    assert_eq!(searches(&f).last(), Some(&(B, "x".to_string(), false)));
}

/// A wheel run down a long file over a link that answers each watch `lag` notches after it's
/// asked: how many notches show a line in view as waiting (`…`) after the first `ramp`, and
/// the widest range asked for.
fn wheel_run(lag: usize, notches: usize, ramp: usize) -> (usize, u32) {
    wheel_run_at_height(lag, notches, ramp, 6)
}

fn wheel_run_at_height(lag: usize, notches: usize, ramp: usize, rows: u16) -> (usize, u32) {
    let text: String = (0..2000).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    if rows != 6 {
        let out = f.window.resize(&mut f.replica, (40, rows + 2));
        for msg in out {
            if let Out::Send(ClientMsg::Watch(w)) = msg
                && w.id == A
            {
                let answer = w
                    .need
                    .iter()
                    .map(|r| chunk_of(A, w.generation, &text, r.start, r.end))
                    .collect();
                f.batch(0, answer);
            }
        }
    }
    let mut on_the_way: Vec<(usize, Watch)> = Vec::new();
    let (mut late, mut widest) = (0, 0);
    for notch in 0..notches {
        f.sent.clear();
        f.wheel(true);
        for msg in std::mem::take(&mut f.sent) {
            if let ClientMsg::Watch(w) = msg
                && w.id == A
            {
                widest = widest.max(w.ranges.iter().map(|r| r.end - r.start).sum());
                on_the_way.push((notch + lag, w));
            }
        }
        let (due, later) = on_the_way.into_iter().partition(|(at, _)| *at <= notch);
        on_the_way = later;
        for (_, w) in due {
            let answer: Vec<Change> = (w.need.iter())
                .map(|r| chunk_of(A, w.generation, &text, r.start, r.end))
                .collect();
            if !answer.is_empty() {
                f.batch(0, answer);
            }
        }
        f.draw();
        if notch >= ramp && (0..rows).any(|n| f.shown(n).contains('…')) {
            late += 1;
        }
    }
    (late, widest)
}

/// A wheel run faster than the link answers (#111): the pane looks further ahead the way it's
/// going each time it outruns what it asked for, so after a few notches every line it shows
/// is here. Over a link that answers before the next notch it asks as it did, a screen
/// either side.
#[test]
fn a_wheel_run_faster_than_the_link_looks_further_ahead() {
    let (late, widest) = wheel_run(4, 100, 12);
    assert_eq!(
        late, 0,
        "notches showing a line not here yet, after the first 12"
    );
    assert!(
        widest <= (2 * MOST_AHEAD + 1) * 6,
        "{widest} lines asked for at once"
    );
    let (late, widest) = wheel_run(0, 100, 0);
    assert_eq!(late, 0);
    assert!(
        widest <= 18 + 3,
        "{widest}: a screen either side of six rows, and the caret's line either side"
    );
}

/// At twenty notches a second, 450 ms of lag moves a six-row pane four
/// and a half screens. Asking at half of an eight-screen lead is too late.
#[test]
fn a_short_pane_asks_before_the_link_uses_up_its_lead() {
    let (late, widest) = wheel_run(9, 120, 28);
    assert_eq!(
        late, 0,
        "lines still waiting after two round trips and half a second"
    );
    assert!(widest <= (MOST_AHEAD + 2) * 6 + 3, "{widest} lines at once");
}

#[test]
fn a_wheel_run_does_not_spend_its_lead_twice_before_asking_again() {
    // The Desktop test's 21 visible rows, with replies 700 ms behind the wheel.
    let (late, _) = wheel_run_at_height(14, 150, 38, 21);
    assert_eq!(late, 0);
}

/// How many lines each watch of `id` sent so far asked for.
fn asked_widths(f: &Fixture, id: ObjectId) -> Vec<u32> {
    (f.sent.iter())
        .filter_map(|m| match m {
            ClientMsg::Watch(w) if w.id == id => {
                Some(w.ranges.iter().map(|r| r.end - r.start).sum())
            }
            _ => None,
        })
        .collect()
}

/// Ten notches down over a link that hasn't answered: the pane outruns it, and looks further
/// ahead than a screen.
fn outrun(f: &mut Fixture) {
    f.sent.clear();
    for _ in 0..10 {
        f.wheel(true);
    }
    let widths = asked_widths(f, A);
    assert!(widths.iter().any(|w| *w > 18 + 3), "{widths:?}");
}

/// A jump past everything asked for, as the scrollbar or Find makes, isn't a wheel outrunning
/// the link: what's asked for there is a screen either side, not `MOST_AHEAD` screens, even
/// after a wheel run that did outrun it.
#[test]
fn a_jump_far_away_asks_for_a_screen_either_side() {
    let text: String = (0..2000).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    outrun(&mut f);
    let focus = f.window.focus;
    f.window.panes[focus].set_view(
        A,
        DocView {
            top: 1500,
            caret: (1500, 0),
            ..DocView::default()
        },
    );
    f.sent.clear();
    f.wheel(true);
    let widths = asked_widths(&f, A);
    assert_eq!(widths.len(), 1, "{widths:?}");
    assert!(widths[0] <= 18 + 3, "{widths:?}");
    assert_eq!(f.shown(0).trim(), "…", "not here yet");
}

/// How far a pane looks ahead is its own in each document: one it outran the link in doesn't
/// make it ask further ahead, or the same way, in the next it shows (claude-state's review
/// of 9822c3af).
#[test]
fn a_pane_looks_ahead_in_each_document_by_its_own_pace() {
    let text: String = (0..2000).map(|n| format!("line {n}\n")).collect();
    let f = fixture(&text);
    let doc = f.replica.doc(A).unwrap();
    assert!(
        doc.line(11).is_some() && doc.line(12).is_none(),
        "held: 0 to 12"
    );
    let mut pane = Pane::showing(Some(A));
    pane.set_area(Rect {
        x: 0,
        y: 1,
        w: 40,
        h: 6,
    });
    let asked = [Lines::new(0, 12)];
    let at = |pane: &mut Pane, top| {
        pane.set_view(
            A,
            DocView {
                top,
                ..DocView::default()
            },
        );
    };
    // Down past what's here: it outran the link, and looks `MOST_AHEAD` screens down.
    at(&mut pane, 4);
    pane.pace(doc, Some(&asked));
    at(&mut pane, 10);
    pane.pace(doc, Some(&asked));
    let (wanted, _) = pane.wanted(2000);
    assert_eq!(wanted, Lines::new(4, 10 + 6 + MOST_AHEAD * 6), "in A");
    // In B it looks a screen either side.
    pane.doc = Some(B);
    pane.set_view(
        B,
        DocView {
            top: 100,
            ..DocView::default()
        },
    );
    assert_eq!(pane.wanted(2000).0, Lines::new(94, 112), "in B");
}

/// Find's Replace (1.39): Ctrl+R opens the bar with its replace row, Tab takes the keyboard
/// into its box, and Enter there sends the match the bar is on, in bytes, for the server to
/// replace. Once the server has found again after its edit, the bar goes on from where the
/// match was, round to the first past the last, as the frame route's does; matches found
/// before the edit don't move it. Alt+Enter replaces every one and says how many, and the
/// chevron hides the row. A server before 1.39 finds only, and says it can't replace.
#[test]
fn replace_sends_the_match_the_bar_is_on_and_goes_on_from_it() {
    use cellix_wire::state::Match;
    let mut f = fixture("one fn\ntwo\nfn three fn\nfour");
    let out = f.window.resize(&mut f.replica, (80, 10));
    f.take(out);
    type Sent = (String, String, Option<(u64, u64)>);
    let replaces = |f: &Fixture| -> Vec<Sent> {
        (f.acts().into_iter())
            .filter_map(|act| match &act.action {
                Action::Replace {
                    query, with, only, ..
                } => Some((query.clone(), with.clone(), *only)),
                _ => None,
            })
            .collect()
    };
    let m = |from: (u32, u32), to: (u32, u32)| Match { from, to };
    let found = vec![m((0, 4), (0, 6)), m((2, 0), (2, 2)), m((2, 9), (2, 11))];
    let matches = |f: &mut Fixture, through: u64, matches: Vec<Match>| {
        let revision = f.revision;
        f.batch(
            through,
            vec![Change::Matches {
                id: A,
                revision,
                matches,
                invalid: None,
            }],
        );
    };
    let current = |f: &Fixture| f.window.finding.as_ref().unwrap().current;

    // Before 1.39 the bar finds only.
    f.replica.minor = 38;
    f.key(Key::Char('r'), true);
    assert_eq!(
        f.window.said.as_deref(),
        Some("This server can't replace in files")
    );
    let finding = f.window.finding.as_ref().unwrap();
    assert!(finding.find.replace.is_none() && !finding.find.replaces());
    f.key(Key::Esc, false);

    f.replica.minor = 39;
    f.key(Key::Char('r'), true);
    let bar = f.window.find_area().unwrap();
    assert_eq!(bar.h, 2, "with its replace row");
    assert!(f.row(bar.y + 1).contains("Replace"), "{}", f.row(bar.y + 1));
    f.input(Input::Text("fn".into()));
    let asked = f.acts().last().unwrap().serial;
    matches(&mut f, asked, found.clone());
    assert!(f.row(bar.y).contains("1 of 3"), "{}", f.row(bar.y));
    // Shift+Enter goes round to the last.
    f.input(Input::Key {
        key: Key::Enter,
        mods: Mods {
            shift: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert_eq!(current(&f), 2);

    // Tab takes the keyboard to the replace box: what's typed goes there.
    f.key(Key::Tab, false);
    f.input(Input::Text("go".into()));
    let finding = f.window.finding.as_ref().unwrap();
    assert_eq!(finding.find.query.text(), "fn");
    assert!(f.row(bar.y + 1).contains("go"), "{}", f.row(bar.y + 1));
    assert!(replaces(&f).is_empty());
    f.key(Key::Enter, false);
    assert_eq!(
        replaces(&f),
        vec![("fn".to_string(), "go".to_string(), Some((20, 22)))]
    );
    let serial = f.acts().last().unwrap().serial;
    // Matches from before the edit leave the bar where it is.
    matches(&mut f, serial, found.clone());
    assert_eq!(current(&f), 2);
    // The server's edit, then its matches after it: past the last, the bar goes round.
    let edit = f.splice(20, 2, "go", 0);
    f.batch(serial, vec![edit]);
    matches(&mut f, serial, found[..2].to_vec());
    assert_eq!(current(&f), 0);
    assert_eq!(f.window.panes[0].selection(), Some(((0, 4), (0, 6))));
    assert!(f.row(bar.y).contains("1 of 2"), "{}", f.row(bar.y));

    // Alt+Enter replaces every one, and says how many.
    f.input(Input::Key {
        key: Key::Enter,
        mods: Mods {
            alt: true,
            ..Mods::default()
        },
        repeat: false,
    });
    assert_eq!(
        replaces(&f).last(),
        Some(&("fn".to_string(), "go".to_string(), None))
    );
    assert_eq!(f.window.said.as_deref(), Some("Replaced 2"));

    // The chevron hides the row.
    f.press(bar.x + 1, bar.y);
    assert!(f.window.finding.as_ref().unwrap().find.replace.is_none());
    assert_eq!(f.window.find_area().unwrap().h, 1);
}

#[test]
fn typing_a_word_asks_the_server_what_completes_it_and_tab_puts_the_picked_one_in() {
    use cellix_wire::state::{Suggestion, SuggestionKind};
    let mut f = fixture("let counter = 1;\nc");
    let out = f.window.resize(&mut f.replica, (80, 12));
    f.take(out);
    let asks = |f: &Fixture| -> Vec<(ObjectId, u64, bool)> {
        (f.acts().into_iter())
            .filter_map(|act| match act.action {
                Action::Suggest { at, forced } => Some((act.target, at, forced)),
                _ => None,
            })
            .collect()
    };
    let edits = |f: &Fixture| -> Vec<(u64, u64, String)> {
        (f.acts().into_iter())
            .filter_map(|act| match &act.action {
                Action::Edit { at, remove, insert } => Some((*at, *remove, insert.clone())),
                _ => None,
            })
            .collect()
    };
    let item = |label: &str, kind| Suggestion {
        label: label.into(),
        kind,
    };
    let words = vec![
        item("counter", SuggestionKind::Word),
        item("count_of", SuggestionKind::Symbol),
    ];
    // The server's answer, after the splices of the edits it took before the ask.
    let mut confirmed = 0;
    let mut answer = |f: &mut Fixture, through: u64, items: Vec<Suggestion>| {
        let taken: Vec<(u64, u64, u64, String)> = (f.acts().into_iter())
            .filter(|act| act.serial > confirmed && act.serial <= through)
            .filter_map(|act| match &act.action {
                Action::Edit { at, remove, insert } => {
                    Some((act.serial, *at, *remove, insert.clone()))
                }
                _ => None,
            })
            .collect();
        confirmed = confirmed.max(through);
        let mut changes: Vec<Change> = (taken.into_iter())
            .map(|(serial, at, remove, insert)| f.splice(at, remove, &insert, serial))
            .collect();
        changes.push(Change::Suggestions {
            id: A,
            typed: 3,
            items,
            more: false,
        });
        f.batch(through, changes);
    };
    let last = |f: &Fixture| f.acts().last().unwrap().serial;
    f.key(Key::Down, false);
    f.key(Key::End, false);

    // A server before 1.33 isn't asked.
    f.key(Key::Char('o'), false);
    assert!(asks(&f).is_empty() && f.window.suggesting.is_none());
    f.replica.minor = 33;

    // A letter asks, at the caret's byte after it.
    f.key(Key::Char('u'), false);
    assert_eq!(asks(&f), vec![(A, 20, false)]);
    let asked = last(&f);
    assert!(f.window.suggest_area().is_none(), "nothing to show yet");
    // Words for an ask before this one wait; this one's show at the caret, two rows down.
    answer(&mut f, asked - 1, words.clone());
    assert!(f.window.suggest_area().is_none());
    answer(&mut f, asked, words.clone());
    let area = f.window.suggest_area().unwrap();
    let caret = f.window.panes[0].code_column() + 3;
    assert_eq!((area.x, area.y), (caret, 4), "under the caret");
    let (first, second) = (f.row(area.y), f.row(area.y + 1));
    assert!(
        first.contains("counter") && first.contains("word"),
        "{first}"
    );
    assert!(
        second.contains("count_of") && second.contains("symbol"),
        "{second}"
    );
    let theme = f.window.theme;
    assert_eq!(f.grid.cell(area.x + 2, area.y).style.bg, theme.pick);
    assert_eq!(f.grid.cell(area.x + 2, area.y + 1).style.bg, theme.popup);

    // Up and Down go round it; Tab puts the picked one in place of what's typed.
    f.key(Key::Up, false);
    assert_eq!(f.window.suggesting.as_ref().unwrap().selected, 1);
    f.key(Key::Down, false);
    f.key(Key::Down, false);
    assert_eq!(f.window.suggesting.as_ref().unwrap().selected, 1);
    let sent = edits(&f).len();
    f.key(Key::Tab, false);
    assert_eq!(edits(&f)[sent..], [(17, 3, "count_of".to_string())]);
    assert!(f.window.suggesting.is_none());
    assert_eq!(f.shown(1), "count_of");
    assert_eq!(f.window.panes[0].view().caret, (1, 8));

    // Esc closes it, and Enter takes the picked one outside prose.
    f.key(Key::Char('x'), false);
    let through = last(&f);
    answer(&mut f, through, words.clone());
    assert!(f.window.suggest_area().is_some());
    f.key(Key::Esc, false);
    assert!(f.window.suggesting.is_none());
    let asked_before = asks(&f).len();
    f.key(Key::Backspace, false);
    assert_eq!(
        asks(&f).len(),
        asked_before,
        "Backspace asks only while it shows"
    );
    f.key(Key::Char('y'), false);
    let through = last(&f);
    answer(&mut f, through, words.clone());
    let sent = edits(&f).len();
    f.key(Key::Enter, false);
    assert_eq!(edits(&f)[sent..].len(), 1);
    assert_eq!(edits(&f)[sent].2, "counter");

    // A press on a row puts that one in; a key that moves closes it.
    f.key(Key::Char('z'), false);
    let through = last(&f);
    answer(&mut f, through, words.clone());
    let area = f.window.suggest_area().unwrap();
    let sent = edits(&f).len();
    f.press(area.x + 4, area.y + 1);
    assert_eq!(edits(&f)[sent].2, "count_of");
    f.key(Key::Char('w'), false);
    let through = last(&f);
    answer(&mut f, through, words.clone());
    f.key(Key::Left, false);
    assert!(f.window.suggesting.is_none());
    let asked_before = asks(&f).len();
    f.key(Key::Char(','), false);
    assert_eq!(
        asks(&f).len(),
        asked_before,
        "a mark outside a paper doesn't ask"
    );

    // Ctrl+Space asks however little is typed; an empty answer closes the list.
    f.key(Key::Char(' '), true);
    assert!(asks(&f).last().is_some_and(|a| a.2));
    let through = last(&f);
    answer(&mut f, through, Vec::new());
    assert!(f.window.suggest_area().is_none());
    // Nothing completes the word as typed, so nothing will as it grows: typing on in it
    // doesn't ask, and a letter costs only its edit. A move asks again from the next word.
    let asked_before = asks(&f).len();
    f.key(Key::Char('q'), false);
    f.key(Key::Char('q'), false);
    f.key(Key::Backspace, false);
    assert_eq!(asks(&f).len(), asked_before);
    f.key(Key::Right, false);
    f.key(Key::Char('q'), false);
    assert_eq!(asks(&f).len(), asked_before + 1);
    // Typed into the start of a word, it doesn't ask: the word would complete itself.
    f.key(Key::Home, false);
    f.key(Key::Char('z'), false);
    assert_eq!(asks(&f).len(), asked_before + 1);
}

/// The scrollbar, pressed and dragged as the frame route's: a press on its column brings the
/// place of the file it stands for to the middle of the pane, a drag follows the pointer up
/// and down it, and the caret stays where it was. Over it the pointer is the arrow.
#[test]
fn a_press_and_drag_on_the_scrollbar_scroll_through_the_file() {
    use cellix_wire::Pointer;
    let text: String = (0..300).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    let out = f.window.resize(&mut f.replica, (80, 12));
    f.take(out);
    let focus = f.window.focus;
    let area = f.window.panes[focus].area();
    let x = area.right() - 1;
    let mouse = |f: &mut Fixture, kind: MouseKind, x: u16, y: u16| {
        f.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    };
    let top = |f: &Fixture| f.window.panes[focus].view().top;
    let (lines, rows) = (301, u32::from(area.h));
    // Where a press on row `y` of the track puts the view's top, as the frame route's.
    let expected = |y: u16| {
        let line = u32::from(y - area.y) * lines / rows;
        line.saturating_sub(rows / 2).min(lines - rows)
    };
    let caret = f.window.panes[focus].view().caret;

    mouse(&mut f, MouseKind::Left, x, area.y + area.h / 2);
    assert_eq!(top(&f), expected(area.y + area.h / 2));
    assert!(top(&f) > 100, "about the middle of the file: {}", top(&f));
    // Its first row is that line's, though its text isn't here yet.
    let number = (top(&f) + 1).to_string();
    let row = f.row(area.y);
    assert!(row.trim_start().starts_with(&number), "{row}");
    // A drag follows the pointer down the track, and up to its top.
    mouse(&mut f, MouseKind::Drag, x, area.bottom() - 1);
    assert_eq!(top(&f), expected(area.bottom() - 1));
    mouse(&mut f, MouseKind::Drag, x, area.y);
    assert_eq!(top(&f), 0);
    mouse(&mut f, MouseKind::Up, x, area.y);
    assert_eq!(f.window.panes[focus].view().caret, caret, "the caret stays");
    assert_eq!(f.window.panes[focus].selection(), None);

    // Once let go, a drag is the text's again.
    mouse(&mut f, MouseKind::Drag, x, area.bottom() - 1);
    assert_eq!(top(&f), 0);

    // The arrow over it, the text bar over the code.
    mouse(&mut f, MouseKind::Move, x, area.y + 2);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Default);
    mouse(&mut f, MouseKind::Move, area.x + 8, area.y + 2);
    assert_eq!(f.window.pointer(&f.replica), Pointer::Text);
}

/// While a language server may still answer (1.39), an answer with no words neither stops the
/// window asking as the word grows nor closes a list asked for before a word: the language
/// server may know words no file here has. Once one comes with no more to come, it does.
#[test]
fn a_language_server_still_to_answer_keeps_the_window_asking() {
    let mut f = fixture("let counter = 1;\nc");
    let out = f.window.resize(&mut f.replica, (80, 12));
    f.take(out);
    f.replica.minor = 39;
    let asks = |f: &Fixture| {
        (f.acts().into_iter())
            .filter(|act| matches!(act.action, Action::Suggest { .. }))
            .count()
    };
    let last = |f: &Fixture| f.acts().last().unwrap().serial;
    // The server's answer, after the splices of the edits it took before the ask.
    let mut confirmed = 0;
    let mut answer = |f: &mut Fixture, typed: u32, more: bool| {
        let through = f.acts().last().unwrap().serial;
        let taken: Vec<(u64, u64, u64, String)> = (f.acts().into_iter())
            .filter(|act| act.serial > confirmed && act.serial <= through)
            .filter_map(|act| match &act.action {
                Action::Edit { at, remove, insert } => {
                    Some((act.serial, *at, *remove, insert.clone()))
                }
                _ => None,
            })
            .collect();
        confirmed = confirmed.max(through);
        let mut changes: Vec<Change> = (taken.into_iter())
            .map(|(serial, at, remove, insert)| f.splice(at, remove, &insert, serial))
            .collect();
        changes.push(Change::Suggestions {
            id: A,
            typed,
            items: Vec::new(),
            more,
        });
        f.batch(through, changes);
    };
    f.key(Key::Down, false);
    f.key(Key::End, false);

    // None yet, with more to come: the next letter asks again.
    f.key(Key::Char('q'), false);
    assert_eq!(asks(&f), 1);
    answer(&mut f, 2, true);
    f.key(Key::Char('z'), false);
    assert_eq!(asks(&f), 2, "a language server may still know it");
    // None, and no more to come: typing on doesn't ask.
    answer(&mut f, 3, false);
    f.key(Key::Char('z'), false);
    assert_eq!(asks(&f), 2);

    // Asked for with Ctrl+Space before a word, none yet keeps the list waiting; none and no
    // more closes it.
    f.key(Key::Home, false);
    f.key(Key::Char(' '), true);
    assert_eq!(asks(&f), 3);
    let asked = last(&f);
    answer(&mut f, 0, true);
    assert!(
        f.window.suggesting.is_some(),
        "waits for the language server"
    );
    assert!(f.window.suggest_area().is_none(), "nothing to show yet");
    assert_eq!(last(&f), asked);
    answer(&mut f, 0, false);
    assert!(f.window.suggesting.is_none());
}

/// A measure with pictures whose rows are Cellix's own, taller than the terminal's line.
struct Airy;

impl cellix_render::Measure for Airy {
    fn advances(&self, text: &str, font: cellix_render::Font) -> std::rc::Rc<Vec<f32>> {
        CellMeasure.advances(text, font)
    }

    fn in_cells(&self) -> bool {
        false
    }

    fn row_air(&self) -> f32 {
        1.5
    }
}

/// A window's grid says its rows are roomy where its measure's are, as the frame route's
/// does, so a field or a button stands in the middle of its row rather than drawn for a
/// terminal's short line: Settings' filter stood 4 px from its edge without it.
#[test]
fn a_window_grid_is_roomy_where_its_rows_are() {
    let mut f = fixture("hello\n");
    f.window.draw(&f.replica, &mut f.grid, &Airy);
    assert!(f.grid.roomy, "rows of Cellix's own");
    f.window.draw(&f.replica, &mut f.grid, &Pictures);
    assert!(!f.grid.roomy, "the terminal's line");
}

/// Ctrl and a reported digit shows that tab of the row, Ctrl+9 the last, past the last
/// nothing, by the default keymap the window reads its keys through (#139, 1.38).
#[test]
fn ctrl_and_a_digit_shows_that_tab() {
    let mut f = fixture("a\n");
    assert_eq!(f.window.active(), Some(A));
    f.key(Key::Number(2), true);
    assert_eq!(f.window.active(), Some(B));
    f.key(Key::Number(1), true);
    assert_eq!(f.window.active(), Some(A));
    f.key(Key::Number(9), true);
    assert_eq!(f.window.active(), Some(B));
    f.key(Key::Number(5), true);
    assert_eq!(f.window.active(), Some(B), "past the last");
}

/// The keys the shell carries for the window's view are its keys (1.38): one the person
/// bound runs its command, the default it replaced no longer does, and the palette shows the
/// person's key beside the command, as a frame window's does.
#[test]
fn the_views_bindings_are_the_windows_keys() {
    let mut f = fixture("one\ntwo\n");
    let out = f.window.resize(&mut f.replica, (80, 24));
    f.take(out);
    let serial = f.window.serial;
    let mut keybindings = std::collections::BTreeMap::new();
    keybindings.insert("Edit: Undo".to_string(), vec!["Ctrl+Shift+8".to_string()]);
    f.batch(
        serial,
        vec![Change::Shell(Shell {
            revision: 3,
            tabs: f.replica.shell.tabs.clone(),
            active: Some(A),
            keybindings,
            ..Shell::default()
        })],
    );
    let undo = |f: &Fixture| {
        (f.acts().iter())
            .filter(|a| matches!(&a.action, Action::Command(id) if id == "undo"))
            .count()
    };
    let ctrl = |shift| Mods {
        ctrl: true,
        shift,
        ..Mods::default()
    };
    let press = |f: &mut Fixture, key, mods| {
        f.input(Input::Key {
            key,
            mods,
            repeat: false,
        })
    };
    press(&mut f, Key::Char('8'), ctrl(true));
    assert_eq!(undo(&f), 1, "the person's key");
    press(&mut f, Key::Char('z'), ctrl(false));
    assert_eq!(undo(&f), 1, "the default it replaced");
    press(&mut f, Key::Char('p'), ctrl(true));
    f.input(Input::Text("undo".into()));
    let shown = (0..24).map(|y| f.row(y)).collect::<Vec<_>>().join("\n");
    assert!(
        shown.contains("Edit: Undo") && shown.contains("Ctrl+Shift+8"),
        "{shown}"
    );
    assert!(!shown.contains("Ctrl+Z"), "{shown}");
}

/// Compass's Open (1.38): a press on a project's file in its page, here a section of the
/// paper, asks the server to open it from that project's folder at the section's line, and
/// the page makes way for the file, which comes to the front as the server says (as 1.33's
/// `Opened`). A server before 1.38 can't, and the window says so, leaving the page up.
#[test]
fn a_projects_file_pressed_in_compass_is_opened_by_the_server() {
    use cellix_wire::WireCommand;
    use cellix_wire::compass::{Kind, Press, Research, Section};
    use cellix_wire::state::COMPASS;

    let mut f = fixture("alpha\nbeta\n");
    let out = f.window.resize(&mut f.replica, (120, 70));
    f.take(out);
    let (mut shown, root) = crate::compass::tests::shown();
    shown.projects[0].kind = Kind::Research;
    shown.projects[0].research = Some(Research {
        paper: Some("paper/main.md".into()),
        manuscript: vec![Section {
            title: "Method".into(),
            file: "paper/main.md".into(),
            line: 12,
            words: 300,
            todo: false,
            empty: false,
            out_of_date: false,
        }],
        ..Research::default()
    });
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let foot = 69;
    let open_page = |f: &mut Fixture| {
        let button = at_words(f, foot, "Compass").expect("the button");
        f.press(button, foot);
        let y = (2..foot)
            .find(|y| f.row(*y).trim_start().starts_with("sync"))
            .unwrap_or_else(|| panic!("a row for sync: {}", f.grid.text()));
        let x = at_words(f, y, "sync").unwrap();
        f.press(x + 1, y);
        // The paper is in the Research view.
        let tabs = (2..foot)
            .find(|y| f.row(*y).contains("Brief") && f.row(*y).contains("Research"))
            .unwrap_or_else(|| panic!("the views: {}", f.grid.text()));
        let x = at_words(f, tabs, "Research").unwrap();
        f.press(x + 1, tabs);
        (2..foot)
            .find(|y| f.row(*y).contains("› Method"))
            .unwrap_or_else(|| panic!("the paper's section: {}", f.grid.text()))
    };
    let opens = |f: &Fixture| -> Vec<Press> {
        (f.acts().into_iter())
            .filter(|a| a.target == COMPASS)
            .filter_map(|a| match &a.action {
                Action::Compass(press @ Press::Open { .. }) => Some(press.clone()),
                _ => None,
            })
            .collect()
    };

    // Before 1.38 it says it can't, and the page stays.
    f.replica.minor = 33;
    let y = open_page(&mut f);
    let x = at_words(&f, y, "Method").unwrap();
    f.press(x, y);
    assert!(opens(&f).is_empty());
    assert!(
        f.grid
            .text()
            .contains("isn't in this window with this server yet"),
        "{}",
        f.grid.text()
    );
    assert!(f.row(0).contains("Compass: sync"), "{:?}", f.row(0));
    f.key(Key::Esc, false);

    f.sent.clear();
    f.replica.minor = cellix_wire::compass::OPEN_SINCE;
    let y = open_page(&mut f);
    let x = at_words(&f, y, "Method").unwrap();
    f.press(x, y);
    assert_eq!(
        opens(&f),
        [Press::Open {
            root,
            file: "paper/main.md".into(),
            line: Some(12),
            evidence: false,
        }]
    );
    assert_eq!(
        commands(&f),
        [
            WireCommand::ShowCompass(true),
            WireCommand::ShowCompass(false)
        ]
    );
    assert!(
        f.row(0).contains("a.txt"),
        "the file's tabs: {:?}",
        f.row(0)
    );
}

/// A research paper's figures in a state window (1.43): the Research view asks the server
/// for the project's figures once, decoded for this window, and draws each the server sends
/// as the bitmap it names, at its size in cells, where there are pixels; on cells, or before
/// it comes, the figure's caption and its Open. A server before 1.43 isn't asked.
#[test]
fn a_research_papers_figures_are_asked_for_once_and_drawn_as_the_server_sent_them() {
    use cellix_render::Paint;
    use cellix_wire::compass::{Kind, PaperFigure, Pictured, Press, Research};
    use cellix_wire::state::COMPASS;

    let mut f = fixture("alpha\nbeta\n");
    let out = f.window.resize(&mut f.replica, (120, 70));
    f.take(out);
    let (mut shown, root) = crate::compass::tests::shown();
    shown.projects[0].kind = Kind::Research;
    shown.projects[0].research = Some(Research {
        paper: Some("paper/main.tex".into()),
        figures: vec![PaperFigure {
            named: "loss".into(),
            path: Some("paper/loss.png".into()),
            caption: "Loss falls with depth".into(),
            file: "paper/main.tex".into(),
            line: 40,
        }],
        ..Research::default()
    });
    f.batch(0, vec![Change::Compass(Box::new(shown.clone()))]);
    let foot = 69;
    let open_research = |f: &mut Fixture| {
        let button = at_words(f, foot, "Compass").expect("the button");
        f.press(button, foot);
        let y = (2..foot)
            .find(|y| f.row(*y).trim_start().starts_with("sync"))
            .unwrap_or_else(|| panic!("a row for sync: {}", f.grid.text()));
        let x = at_words(f, y, "sync").unwrap();
        f.press(x + 1, y);
        let tabs = (2..foot)
            .find(|y| f.row(*y).contains("Brief") && f.row(*y).contains("Research"))
            .unwrap_or_else(|| panic!("the views: {}", f.grid.text()));
        let x = at_words(f, tabs, "Research").unwrap();
        f.press(x + 1, tabs);
    };
    let asked = |f: &Fixture| -> Vec<Press> {
        (f.acts().into_iter())
            .filter(|a| a.target == COMPASS)
            .filter_map(|a| match &a.action {
                Action::Compass(press @ Press::Pictures(_)) => Some(press.clone()),
                _ => None,
            })
            .collect()
    };
    let images = |f: &mut Fixture| -> Vec<(u64, cellix_render::Bounds)> {
        f.window.draw(&f.replica, &mut f.grid, &Pictures);
        (f.grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Image { bitmap, bounds, .. } => Some((bitmap.id, *bounds)),
                _ => None,
            })
            .collect()
    };

    // Before 1.43 it isn't asked, and the figure is its caption and Open.
    f.replica.minor = 39;
    open_research(&mut f);
    assert!(asked(&f).is_empty(), "{:?}", asked(&f));
    assert!(
        f.grid.text().contains("Loss falls with depth"),
        "{}",
        f.grid.text()
    );
    f.key(Key::Esc, false);

    f.sent.clear();
    f.replica.minor = cellix_wire::compass::PICTURES_SINCE;
    open_research(&mut f);
    assert_eq!(asked(&f), [Press::Pictures(root.clone())]);
    // Once: Compass coming again, or the page drawn again, doesn't ask again.
    f.batch(0, vec![Change::Compass(Box::new(shown.clone()))]);
    f.draw();
    assert_eq!(asked(&f), [Press::Pictures(root.clone())]);
    assert!(images(&mut f).is_empty(), "nothing to draw until it comes");

    shown.pictures = vec![Pictured {
        path: root.join("paper/loss.png"),
        bitmap: 0x5eed,
        width: 30.0,
        height: 6.0,
    }];
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let drawn = images(&mut f);
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    let (id, bounds) = drawn[0];
    assert_eq!(id, 0x5eed);
    let size = cellix_render::Bounds::cells(0.0, 0.0, 30.0, 6.0);
    assert_eq!(
        (bounds.w, bounds.h),
        (size.w, size.h),
        "30 by 6 cells: {bounds:?}"
    );
    // On cells it stays its caption and Open.
    f.draw();
    assert!(
        f.grid.text().contains("Loss falls with depth"),
        "{}",
        f.grid.text()
    );
    assert!(
        f.grid
            .paint
            .iter()
            .all(|p| !matches!(p, Paint::Image { .. }))
    );
    assert_eq!(asked(&f), [Press::Pictures(root)]);
}

/// A secondary press on a web address in a program's output opens the frame route's menu under
/// the pointer, with Open Link and Copy Link, as on frames; on what looks like a file, Open
/// File and Copy Path. Open Link asks the server to open it, as a Ctrl+press does, and Copy
/// Link puts it on the clipboard. While it's open the menu takes the keys: Down and Enter pick,
/// Esc closes it. A secondary press on a plain word opens none.
#[test]
fn a_secondary_press_on_a_link_in_a_programs_output_opens_its_menu() {
    use cellix_wire::state::program::{Line, Row, Span};
    let mut f = with_program();
    f.replica.minor = 33;
    let generation = (f.sent.iter().rev())
        .find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == PROGRAM => Some(w.generation),
            _ => None,
        })
        .unwrap();
    let line = |at, text: &str| Line {
        at,
        row: Row {
            spans: vec![Span {
                text: text.into(),
                ..Span::default()
            }],
        },
    };
    f.batch(
        0,
        vec![Change::Lines {
            id: PROGRAM,
            generation,
            lines: vec![
                line(1, "see https://example.com/term/a now"),
                line(2, "error at src/b.txt:3 here"),
            ],
        }],
    );
    let body = f.window.layout().side.unwrap().body;
    let at = |column: u16, line: u16| (body.x + column, body.y + line);
    let mouse = |f: &mut Fixture, kind, (x, y): (u16, u16)| {
        f.input(Input::Mouse {
            kind,
            steps: 1,
            x: f32::from(x) + 0.5,
            y: f32::from(y) + 0.5,
            mods: Mods::default(),
        });
    };
    let labels = |f: &Fixture| f.window.menu.as_ref().map(|m| m.labels());

    mouse(&mut f, MouseKind::Right, at(10, 1));
    assert_eq!(
        labels(&f),
        Some(vec!["Open Link".to_string(), "Copy Link".to_string()])
    );
    f.draw();
    let area = f.window.menu.as_ref().unwrap().area();
    assert_eq!(area.y, at(10, 1).1 + 1, "under the pointer");
    assert!(f.row(area.y).contains("Open Link"), "{}", f.row(area.y));
    assert!(f.row(area.y + 1).contains("Copy Link"));
    mouse(&mut f, MouseKind::Move, (area.x + 2, area.y));
    assert_eq!(
        f.window.pointer(&f.replica),
        cellix_wire::Pointer::Default,
        "the arrow, as over a frame's menu"
    );

    // A press on Copy Link.
    mouse(&mut f, MouseKind::Left, (area.x + 2, area.y + 1));
    assert_eq!(
        f.copied.last().map(String::as_str),
        Some("https://example.com/term/a")
    );
    assert!(f.window.menu.is_none());
    assert_eq!(f.window.said.as_deref(), Some("Copied the link"));

    // Down and Enter on Open Link: the server opens it, as for a Ctrl+press.
    mouse(&mut f, MouseKind::Right, at(10, 1));
    let sent = f.acts().len();
    f.key(Key::Down, false);
    f.key(Key::Enter, false);
    let act = f.acts().last().copied().cloned().unwrap();
    assert_eq!(f.acts().len(), sent + 1);
    assert_eq!(
        (act.target, act.action),
        (
            PROGRAM,
            Action::OpenFrom {
                name: "https://example.com/term/a".into(),
                line: None
            }
        )
    );
    assert!(f.window.menu.is_none());

    // A file's name, and Esc.
    mouse(&mut f, MouseKind::Right, at(12, 2));
    assert_eq!(
        labels(&f),
        Some(vec!["Open File".to_string(), "Copy Path".to_string()])
    );
    let sent = f.acts().len();
    f.key(Key::Esc, false);
    assert!(f.window.menu.is_none());
    assert_eq!(f.acts().len(), sent, "Esc only closes it");

    // A plain word.
    mouse(&mut f, MouseKind::Right, at(1, 1));
    assert!(f.window.menu.is_none());
}

/// Give's menu (1.40): a recommendation's Give says who one press gives it to, as the server's
/// own window says it, and its ▾ opens the menu of everyone else the server offers, under the
/// pointer: its open tabs with whether they're free, and a new agent of each kind. A row picked
/// asks the server to give it there. A server before 1.40 doesn't say who, and the window says
/// so rather than offer nothing.
#[test]
fn gives_menu_in_compass_offers_who_the_server_does_and_gives_it_there() {
    use cellix_render::Icon;
    use cellix_wire::compass::brief::Brief;
    use cellix_wire::compass::{BriefPress, GiveTo, Giver, Givers, Press};
    use cellix_wire::state::COMPASS;

    let mut f = fixture("alpha\nbeta\n");
    let out = f.window.resize(&mut f.replica, (120, 70));
    f.take(out);
    let (mut shown, root) = crate::compass::tests::shown();
    shown.briefs = vec![(
        root.clone(),
        Brief {
            recommendations: vec![crate::compass::tests::recommendation("a")],
            ..Brief::default()
        },
    )];
    let giver = |label: &str, icon, note: Option<&str>, to| Giver {
        label: label.into(),
        icon: Some(icon),
        note: note.map(str::to_string),
        to,
    };
    shown.give = Some(Givers {
        default: Some(giver(
            "Give to Claude",
            Icon::AgentClaude,
            None,
            GiveTo::New("claude".into()),
        )),
        groups: vec![
            (
                "Open tabs".into(),
                vec![giver(
                    "Claude 2",
                    Icon::AgentClaude,
                    Some("working"),
                    GiveTo::Tab(7),
                )],
            ),
            (
                "New".into(),
                vec![giver(
                    "Codex",
                    Icon::AgentCodex,
                    None,
                    GiveTo::New("codex".into()),
                )],
            ),
        ],
    });
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let foot = 69;
    let open_brief = |f: &mut Fixture| {
        let button = at_words(f, foot, "Compass").expect("the button");
        f.press(button, foot);
        let y = (2..foot)
            .find(|y| f.row(*y).trim_start().starts_with("sync"))
            .unwrap_or_else(|| panic!("a row for sync: {}", f.grid.text()));
        let x = at_words(f, y, "sync").unwrap();
        f.press(x + 1, y);
        (2..foot)
            .find(|y| f.row(*y).contains("Give to"))
            .unwrap_or_else(|| panic!("the recommendation's Give: {}", f.grid.text()))
    };
    let given = |f: &Fixture| -> Vec<Press> {
        (f.acts().into_iter())
            .filter(|a| a.target == COMPASS)
            .filter_map(|a| match &a.action {
                Action::Compass(press @ Press::Brief { .. }) => Some(press.clone()),
                _ => None,
            })
            .collect()
    };
    let arrow = |f: &Fixture, y: u16| {
        let row = f.row(y);
        let at = row.find('▾').unwrap_or_else(|| panic!("Give's ▾: {row:?}"));
        row[..at].chars().count() as u16
    };

    // Before 1.40 the ▾ says it can't.
    f.replica.minor = 39;
    let y = open_brief(&mut f);
    let x = arrow(&f, y);
    f.press(x, y);
    assert!(f.window.menu.is_none());
    assert!(given(&f).is_empty());
    assert!(
        f.grid
            .text()
            .contains("Giving to someone else isn't in this window"),
        "{}",
        f.grid.text()
    );
    f.key(Key::Esc, false);

    f.sent.clear();
    f.replica.minor = cellix_wire::compass::GIVE_SINCE;
    let y = open_brief(&mut f);
    assert!(
        f.row(y).contains("Give to Claude"),
        "the server's words: {:?}",
        f.row(y)
    );
    let x = arrow(&f, y);
    f.press(x, y);
    let menu = f.window.menu.as_ref().expect("Give's menu");
    assert_eq!(
        menu.labels(),
        ["Open tabs", "Claude 2", "New", "Codex"],
        "{}",
        f.grid.text()
    );
    assert!(f.grid.text().contains("working"), "{}", f.grid.text());
    let row = (0..foot)
        .find(|r| f.row(*r).contains("Codex") && *r > y)
        .unwrap_or_else(|| panic!("Codex's row: {}", f.grid.text()));
    let x = at_words(&f, row, "Codex").unwrap();
    f.press(x, row);
    assert!(f.window.menu.is_none());
    assert_eq!(
        given(&f),
        [Press::Brief {
            root,
            preview: false,
            press: BriefPress::GiveTo("a".into(), GiveTo::New("codex".into())),
        }]
    );
}

/// A second press on a word in quick succession selects it, and a third the whole line with
/// its end, as on the frame route; a fourth is a press again, and a press on another row
/// starts counting afresh (#134).
#[test]
fn a_double_press_selects_the_word_and_a_third_the_line() {
    let mut f = fixture("alpha\nsecond line_two here\nthird\n");
    let (x, y) = (0..f.grid.height())
        .find_map(|y| f.row(y).find("line_two").map(|x| (x as u16, y)))
        .expect("the line drawn");
    let selected = |f: &Fixture| f.window.panes[f.window.focus].selection();
    f.press(x + 2, y);
    assert_eq!(selected(&f), None, "one press places the caret");
    f.press(x + 2, y);
    assert_eq!(selected(&f), Some(((1, 7), (1, 15))), "the word, _ and all");
    f.press(x + 2, y);
    assert_eq!(
        selected(&f),
        Some(((1, 0), (2, 0))),
        "the line with its end"
    );
    f.press(x + 2, y);
    assert_eq!(selected(&f), None);
    // Off the word's row, the count starts again.
    f.press(x + 2, y + 1);
    assert_eq!(selected(&f), None);
    f.press(x + 1, y + 1);
    assert_eq!(selected(&f), Some(((2, 0), (2, 5))));
    f.key(Key::Char('c'), true);
    assert_eq!(f.copied.last().map(String::as_str), Some("third"));
}

/// Enter keeps the line's indent, as a frame's editor's does; after an opening bracket it adds
/// a level, and between a pair it puts the closing one on a line of its own with the caret in
/// the line between (#134).
#[test]
fn enter_keeps_the_indent_and_opens_a_block_between_brackets() {
    let mut f = fixture("    alpha\nfn a() {}\n");
    f.key(Key::End, false);
    f.key(Key::Enter, false);
    f.key(Key::Char('b'), false);
    assert_eq!(f.shown(1), "    b");
    assert_eq!(edits(&f)[0], (A, 9, 0, "\n    ".to_string()));

    let (x, y) = (0..f.grid.height())
        .find_map(|y| f.row(y).find("{}").map(|x| (x as u16, y)))
        .expect("the braces drawn");
    f.press(x + 1, y);
    f.key(Key::Enter, false);
    f.key(Key::Char('x'), false);
    assert_eq!(
        (f.shown(2), f.shown(3), f.shown(4)),
        ("fn a() {".to_string(), "    x".to_string(), "}".to_string())
    );
}

/// A bracket or quote typed is closed, a selection typed over is wrapped and stays selected
/// inside, a closing one typed where it already stands is stepped over, Backspace takes an
/// empty pair together, and beside a word a bracket is only itself, as a frame's editor types
/// them (`Editor::type_char`, #134).
#[test]
fn brackets_and_quotes_close_wrap_and_step_over_as_typed() {
    let mut f = fixture("word\n\n");
    let (x, y) = (0..f.grid.height())
        .find_map(|y| f.row(y).find("word").map(|x| (x as u16, y)))
        .expect("the line drawn");
    let selected = |f: &Fixture| f.window.panes[f.window.focus].selection();
    f.press(x + 1, y);
    f.press(x + 1, y);
    f.key(Key::Char('"'), false);
    assert_eq!(f.shown(0), "\"word\"");
    assert_eq!(selected(&f), Some(((0, 1), (0, 5))), "still the word");
    assert_eq!(edits(&f)[0], (A, 0, 4, "\"word\"".to_string()));

    f.press(x, y + 1);
    f.key(Key::Char('('), false);
    assert_eq!(f.shown(1), "()");
    let sent = edits(&f).len();
    f.key(Key::Char(')'), false);
    assert_eq!(edits(&f).len(), sent, "stepped over, nothing typed");
    f.key(Key::Char('x'), false);
    assert_eq!(f.shown(1), "()x");
    f.key(Key::Left, false);
    f.key(Key::Left, false);
    f.key(Key::Backspace, false);
    assert_eq!(f.shown(1), "x", "the empty pair goes together");

    // Before a word, a bracket waits to be closed by hand.
    f.key(Key::Char('['), false);
    assert_eq!(f.shown(1), "[x");

    // In a file a frame opens as a page, prose or a paper, each is typed as itself.
    for path in ["notes.md", "paper.tex"] {
        let mut f = fixture_named("see \n", path);
        f.key(Key::End, false);
        f.key(Key::Char('('), false);
        f.key(Key::Char('"'), false);
        assert_eq!(f.shown(0), "see (\"", "{path}");
    }
}

/// Ctrl+Left and Ctrl+Right go a word at a time, across a line's end, as the frame editor's
/// do (`Motion::WordLeft`, `WordRight`); Ctrl+Home and Ctrl+End go to the document's ends and
/// bring them into view; with Shift each selects as it goes (#134's gaps, no wire).
#[test]
fn ctrl_arrows_go_by_word_and_ctrl_home_and_end_to_the_ends() {
    let text: String = std::iter::once("one two_three, four\n".to_string())
        .chain((1..20).map(|n| format!("line {n}\n")))
        .collect();
    let mut f = fixture(&text);
    let caret = |f: &Fixture| f.window.panes[f.window.focus].view().caret;
    let mut went = Vec::new();
    for _ in 0..4 {
        f.key(Key::Right, true);
        went.push(caret(&f));
    }
    assert_eq!(went, [(0, 3), (0, 13), (0, 19), (1, 4)]);
    f.key(Key::Left, true);
    assert_eq!(caret(&f), (1, 0));
    f.key(Key::Left, true);
    assert_eq!(caret(&f), (0, 15), "back over the line's end to four");

    // The window holds the lines in view: the end's come when asked for, as the view moves
    // to them, and the caret is at the end of the last line once it's here.
    let serve = |f: &mut Fixture| {
        let watch = (f.sent.iter().rev())
            .find_map(|m| match m {
                ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
                _ => None,
            })
            .expect("a watch");
        let answer = (watch.need.iter())
            .map(|r| chunk_of(A, watch.generation, &text, r.start, r.end))
            .collect();
        f.batch(0, answer);
        f.draw();
    };
    f.key(Key::End, true);
    serve(&mut f);
    assert_eq!(caret(&f), (20, 0), "after the last line's end");
    let rows: Vec<String> = (0..6).map(|n| f.shown(n)).collect();
    assert!(
        rows.iter().any(|r| r == "line 19"),
        "scrolled to it: {rows:?}"
    );
    f.key(Key::Home, true);
    serve(&mut f);
    assert_eq!(caret(&f), (0, 0));
    assert_eq!(f.shown(0), "one two_three, four");

    let ctrl_shift = Mods {
        ctrl: true,
        shift: true,
        ..Mods::default()
    };
    for _ in 0..2 {
        f.input(Input::Key {
            key: Key::Right,
            mods: ctrl_shift,
            repeat: false,
        });
    }
    let selected = f.window.panes[f.window.focus].selection();
    assert_eq!(selected, Some(((0, 0), (0, 13))));
}

/// A server before 1.59 cannot answer F8. Keep the explicit fallback for
/// unavailable keys on old connections (#192).
#[test]
fn keys_for_what_a_state_window_lacks_yet_say_so() {
    let mut f = fixture("word word\n");
    f.key(Key::F(8), false);
    assert_eq!(
        f.window.said.as_deref(),
        Some("Next Problem isn't in this window yet")
    );
    f.key(Key::Char('d'), true);
    assert_eq!(
        f.window.said.as_deref(),
        Some("Select the Next Match isn't in this window yet")
    );
    assert!(f.acts().is_empty(), "nothing sent");
}

/// Go to Line asks in the box a frame window asks in (`palette::prompt_bar`, `prompt_label`
/// and `prompt_field`), on its key (Ctrl+L): Enter puts the caret at the start of the line
/// typed, counting from one, and brings it into view; past the last it goes to the last; Esc
/// closes it and nothing moves (#134's gaps).
#[test]
fn go_to_line_asks_in_the_frames_box_and_moves_the_caret() {
    let text: String = (1..=30).map(|n| format!("line {n}\n")).collect();
    let mut f = fixture(&text);
    let caret = |f: &Fixture| f.window.panes[f.window.focus].view().caret;
    let asking = |f: &Fixture| (0..f.grid.height()).any(|y| f.row(y).contains("Go to line"));
    let serve = |f: &mut Fixture| {
        let watch = (f.sent.iter().rev()).find_map(|m| match m {
            ClientMsg::Watch(w) if w.id == A => Some(w.clone()),
            _ => None,
        });
        if let Some(watch) = watch {
            let answer = (watch.need.iter())
                .map(|r| chunk_of(A, watch.generation, &text, r.start, r.end))
                .collect();
            f.batch(0, answer);
            f.draw();
        }
    };
    let go = |f: &mut Fixture, typed: &str| {
        f.key(Key::Char('l'), true);
        assert!(asking(f), "asked");
        for c in typed.chars() {
            f.key(Key::Char(c), false);
        }
    };

    go(&mut f, "3");
    assert_eq!(caret(&f), (0, 0), "nothing moves while it's typed");
    f.key(Key::Enter, false);
    assert!(!asking(&f), "put away");
    assert_eq!(caret(&f), (2, 0));
    assert_eq!(f.shown(0), "line 1", "already in view");

    go(&mut f, "25");
    f.key(Key::Enter, false);
    serve(&mut f);
    assert_eq!(caret(&f), (24, 0));
    let rows: Vec<String> = (0..6).map(|n| f.shown(n)).collect();
    assert!(
        rows.iter().any(|r| r == "line 25"),
        "brought into view: {rows:?}"
    );

    go(&mut f, "99");
    f.key(Key::Enter, false);
    assert_eq!(caret(&f), (30, 0), "the last line");

    go(&mut f, "5");
    f.key(Key::Esc, false);
    assert!(!asking(&f));
    assert_eq!(caret(&f), (30, 0), "Esc moves nothing");
    assert!(f.acts().is_empty(), "nothing sent");
}

#[test]
fn an_empty_state_workspace_keeps_the_picture_without_pasting_into_a_later_tab() {
    use cellix_wire::{Paste, Picture};
    let mut f = fixture("do not change me");
    f.replica.minor = cellix_wire::STORE_PASTE_SINCE;
    let tabs = std::mem::take(&mut f.replica.shell.tabs);
    f.window.panes[f.window.focus].doc = None;
    let paste = Paste::Picture(Picture {
        mime: "image/png".into(),
        bytes: vec![1, 2, 3],
    });
    let sent = f
        .window
        .paste_data(&mut f.replica, paste.clone(), &CellMeasure);
    let [
        Out::Send(ClientMsg::StorePaste {
            number,
            paste: bytes,
        }),
    ] = sent.as_slice()
    else {
        panic!("one upload")
    };
    assert_eq!(bytes, &paste);
    f.replica.shell.tabs = tabs;
    f.window.panes[f.window.focus].doc = Some(A);
    let out = f
        .window
        .stored_paste(&mut f.replica, *number, vec!["/tmp/test.png".into()], None);
    assert!(out.is_empty());
    f.draw();
    assert!(f.grid.text().contains("do not change me"));
    assert!(
        f.grid.text().contains(".cellix/pasted"),
        "{}",
        f.grid.text()
    );
}

#[test]
fn the_state_workspace_bar_counts_its_own_requests_even_with_other_bell_items() {
    let mut f = with_foot();
    f.window.foot.waiting = 1;
    f.draw();
    let y = f.grid.height() - 1;
    let foot = f.grid.row_text(y);
    let at = foot.find("An agent needs you (1)").expect("local request");
    let x = foot[..at].chars().count() as u16;
    assert_eq!(f.grid.cell(x, y).style.fg, f.window.theme.attention);
    assert_eq!(f.grid.cell(x - 2, y).style.fg, f.window.theme.attention);
    f.window.foot.waiting = 0;
    f.draw();
    assert!(!f.grid.text().contains("needs you"));
    assert_eq!(f.window.foot.bell.digits.as_deref(), Some("2"));
}

/// A state window's foot as its client sets it: framed, with Quit, and a bell counting two
/// things that wait in another workspace (#153).
fn with_foot() -> Fixture {
    let mut f = fixture("alpha\nbeta\n");
    let out = f.window.resize(&mut f.replica, (120, 8));
    f.take(out);
    f.replica.shell.branch = Some("main".into());
    f.replica.shell.problems = (1, 2);
    let theme = f.window.theme;
    f.window.foot = Foot {
        waiting: 0,
        bell: crate::foot::Bell {
            digits: Some("2".into()),
            lit: Some(theme.attention),
            showing: false,
        },
        first: Some(("Claude asks to run a command".into(), "demo".into(), false)),
        quit: true,
        framed: true,
        desktop: false,
        above: None,
        bar_row: false,
    };
    f.draw();
    f
}

/// Where `item` stands on the foot, as the window drew it.
fn spot_of(f: &Fixture, item: FootItem) -> u16 {
    let spots = *f.window.foot_spots();
    let spot = match item {
        FootItem::Change => None,
        FootItem::Update => spots.update,
        FootItem::Branch => spots.branch,
        FootItem::Problems => spots.problems,
        FootItem::Machine => spots.sign,
        FootItem::Workspaces => spots.workspaces,
        FootItem::Compass => spots.compass,
        FootItem::Bell => spots.bell,
        FootItem::Settings => spots.settings,
        FootItem::Quit => spots.quit.map(|(_, spot)| spot),
    };
    let (at, end) = spot.unwrap_or_else(|| panic!("no {item:?} on the foot: {spots:?}"));
    assert!(at < end, "{item:?} takes no room: {spots:?}");
    (at + end) / 2
}

#[test]
fn a_state_windows_foot_has_the_frames_items_in_their_order() {
    let f = with_foot();
    let row = f.row(7);
    assert!(row.contains("main"), "the branch: {row:?}");
    assert!(
        row.contains("⊗ 3"),
        "the problems, errors' mark first: {row:?}"
    );
    assert!(row.contains('2'), "the bell's count: {row:?}");
    assert!(row.contains("Ln 1, Col 1"), "the caret's place: {row:?}");
    let order = [
        FootItem::Branch,
        FootItem::Problems,
        FootItem::Workspaces,
        FootItem::Bell,
        FootItem::Settings,
        FootItem::Quit,
    ];
    let at: Vec<u16> = order.iter().map(|item| spot_of(&f, *item)).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{order:?} at {at:?}");
    for (item, x) in order.iter().zip(&at) {
        assert_eq!(f.window.foot_at(*x, 7), Some(*item), "at {x}");
        assert_eq!(f.window.foot_at(*x, 6), None, "off the foot at {x}");
    }
    // The caret's words end before the items do, a column clear.
    let at = row.find("Ln 1, Col 1").unwrap();
    let caret = row[..at].chars().count() + "Ln 1, Col 1".len();
    let tail = f.window.foot_spots().tail().unwrap();
    assert!(
        caret < usize::from(tail),
        "{caret} runs into the items at {tail}: {row:?}"
    );
    // Without the client's word they aren't there, as in Desktop's.
    let mut bare = fixture("alpha\nbeta\n");
    let out = bare.window.resize(&mut bare.replica, (120, 8));
    bare.take(out);
    bare.draw();
    let spots = *bare.window.foot_spots();
    assert_eq!(
        (spots.bell, spots.workspaces, spots.quit),
        (None, None, None)
    );
}

/// A state window's foot says what the frame route's says of the file in front, before the
/// caret's place: its lines, language, encoding and indent, or that its changes are tracked,
/// and gives them up from the indent on where the row is short of room (#195).
#[test]
fn a_state_windows_foot_says_the_files_facts_as_the_frames_does() {
    let facts = cellix_wire::state::Facts {
        language: "Rust".into(),
        tabs: false,
        indent: 4,
        final_newline: true,
        tracking: false,
        writing: false,
        ..Default::default()
    };
    let mut f = with_foot();
    // From a server before 1.89 there are none: the caret's place alone, as before.
    let row = f.row(7);
    assert!(
        row.contains("Ln 1, Col 1") && !row.contains("UTF-8"),
        "{row:?}"
    );
    f.replica.shell.tabs[0].facts = Some(facts.clone());
    f.draw();
    let row = f.row(7);
    assert!(
        row.contains("Spaces: 4   UTF-8   Rust   2 lines   Ln 1, Col 1"),
        "the frame's details, in its order, the final newline's empty line uncounted: {row:?}"
    );
    // Tabs, and tracked changes in the indent's place.
    f.replica.shell.tabs[0].facts = Some(cellix_wire::state::Facts {
        tabs: true,
        ..facts.clone()
    });
    f.draw();
    assert!(f.row(7).contains("Tab Size: 4   UTF-8"), "{:?}", f.row(7));
    f.replica.shell.tabs[0].facts = Some(cellix_wire::state::Facts {
        tracking: true,
        ..facts.clone()
    });
    f.draw();
    let row = f.row(7);
    assert!(
        row.contains("Tracking changes   UTF-8") && !row.contains("Spaces"),
        "{row:?}"
    );
    // Short of room, the indent goes first, then the encoding, and the caret's place stays.
    let mut narrow = fixture("alpha\nbeta\n");
    narrow.replica.shell.tabs[0].facts = Some(facts);
    narrow.window.said = Some("Saved".into());
    narrow.draw();
    let row = narrow.row(7);
    assert!(
        row.contains("Saved") && row.contains("Ln 1, Col 1"),
        "{row:?}"
    );
    assert!(!row.contains("Spaces"), "the indent gone first: {row:?}");
    assert!(
        row.contains("Rust   2 lines   Ln 1, Col 1"),
        "what fits kept, from the caret's place: {row:?}"
    );
}

#[test]
fn the_foots_bell_says_where_what_waits_is_and_the_rest_say_what_they_lack() {
    let mut f = with_foot();
    let bell = spot_of(&f, FootItem::Bell);
    f.press(bell, 7);
    let said = f.window.said.clone().unwrap_or_default();
    assert!(
        said.starts_with("Claude asks to run a command: in demo, on the workspaces' bar"),
        "{said:?}"
    );
    // An older server sends no branches and no list of problems.
    f.replica.minor = cellix_wire::branches::SINCE - 1;
    let branch = spot_of(&f, FootItem::Branch);
    f.press(branch, 7);
    assert_eq!(
        f.window.said.take().as_deref(),
        Some("Update the server to switch branches from here")
    );
    let problems = spot_of(&f, FootItem::Problems);
    f.press(problems, 7);
    assert_eq!(
        f.window.said.take().as_deref(),
        Some("Update the server to list problems here")
    );
    assert!(f.acts().is_empty(), "an older server is asked nothing");
    f.replica.minor = cellix_wire::branches::SINCE;
    f.press(branch, 7);
    assert!(f.window.palette.is_open(), "the list of branches");
    f.window.palette.close();
    let problems = spot_of(&f, FootItem::Problems);
    f.press(problems, 7);
    assert!(f.window.side.shows(side::Panel::Problems));
    assert_eq!(f.window.said.as_deref(), None,);
    let acts = f.acts().len();
    // A server before the Settings page has none to send.
    f.replica.minor = cellix_wire::settings::SETTINGS_MINOR - 1;
    let settings = spot_of(&f, FootItem::Settings);
    f.press(settings, 7);
    assert_eq!(
        f.window.said.as_deref(),
        Some("Settings isn't in this window yet")
    );
    // Workspaces and Quit are the client's: the window sends nothing for them.
    let sent = f.sent.len();
    for item in [FootItem::Workspaces, FootItem::Quit] {
        let x = spot_of(&f, item);
        f.press(x, 7);
    }
    assert_eq!(f.sent.len(), sent, "{:?}", &f.sent[sent..]);
    assert_eq!(f.acts().len(), acts);
    // Nothing waiting, it says so.
    f.window.foot.first = None;
    f.press(bell, 7);
    assert_eq!(f.window.said.as_deref(), Some("Nothing waits for you"));
}

/// The previous program being listed, a focus notification, or another
/// request's reply cannot stand in for the new terminal's acknowledgement.
#[test]
fn a_new_terminal_only_receives_early_keys_and_paste_for_its_own_launch() {
    use cellix_wire::state::{LAUNCHED_SINCE, ProgramTab};
    const NEW: ObjectId = 41;
    for case in ["matching", "previous", "older", "missing", "overflow"] {
        let mut f = with_program();
        f.replica.minor = if case == "older" {
            LAUNCHED_SINCE - 1
        } else {
            LAUNCHED_SINCE
        };
        let out = f
            .window
            .act_on(&f.replica, SHELL, Action::Command("new_terminal".into()));
        f.take(out);
        let serial = f.window.serial;
        f.sent.clear();
        f.key(Key::Char('a'), false);
        f.input(Input::Text("β".into()));
        f.paste("line 1\nline 2");
        if case == "overflow" {
            f.input(Input::Text("x".repeat(4097)));
        }
        f.key(Key::Enter, false);
        assert!(f.acts().is_empty(), "early input leaked: {case}");
        let mut changes = vec![Change::Shell(Shell {
            revision: 3,
            tabs: vec![tab(A, "a.txt", false), tab(B, "b.txt", false)],
            programs: vec![
                ProgramTab {
                    id: PROGRAM,
                    label: "first".into(),
                    shell: true,
                    ..Default::default()
                },
                ProgramTab {
                    id: NEW,
                    label: "new".into(),
                    shell: true,
                    ..Default::default()
                },
            ],
            ..Default::default()
        })];
        match case {
            "previous" => changes.push(Change::Launched {
                id: NEW,
                serial: serial - 1,
            }),
            "older" => changes.push(Change::Opened {
                id: NEW,
                line: None,
            }),
            "missing" => {}
            _ => changes.push(Change::Launched { id: NEW, serial }),
        }
        f.batch(serial, changes);
        let acts: Vec<_> = f
            .acts()
            .into_iter()
            .filter(|a| !matches!(a.action, Action::Resize { .. }))
            .map(|a| (a.target, a.action.clone()))
            .collect();
        if case == "matching" {
            let press = |key| {
                (
                    NEW,
                    Action::Key {
                        key,
                        mods: Mods::default(),
                    },
                )
            };
            assert_eq!(
                acts,
                [
                    press(Key::Char('a')),
                    press(Key::Char('β')),
                    (NEW, Action::Paste("line 1\nline 2".into())),
                    press(Key::Enter)
                ]
            );
            // The first terminal picture can be another round trip away.
            assert!(f.replica.program(NEW).is_none());
            f.sent.clear();
            f.key(Key::Char('b'), false);
            f.paste("line 3\nline 4");
            assert_eq!(
                f.acts()
                    .into_iter()
                    .map(|a| (a.target, a.action.clone()))
                    .collect::<Vec<_>>(),
                [
                    press(Key::Char('b')),
                    (NEW, Action::Paste("line 3\nline 4".into()))
                ]
            );
        } else {
            assert!(acts.is_empty(), "{case}: {acts:?}");
            assert!(f.window.said.is_some(), "{case}");
        }
        assert!(f.window.launching.is_none());
    }
}

/// An open tree used to leave too little room for a terminal at 70–94 columns.
/// The pane kept the keyboard but disappeared, turning a command into a file edit.
#[test]
fn the_tree_never_pushes_a_focused_terminal_offscreen_or_its_typing_into_a_file() {
    for width in [84, 69, 70, 72, 80, 88, 94, 95, 100, 109, 112, 114, 150] {
        let mut f = with_program();
        f.window.tree_on = true;
        let out = f.window.resize(&mut f.replica, (width, 34));
        f.take(out);
        f.key(Key::Char('j'), true);
        assert!(f.window.side.focused);
        f.sent.clear();
        f.input(Input::Text("serve".into()));
        f.paste(" here");
        let acts = f.acts();
        assert!(
            !acts.is_empty() && acts.iter().all(|act| act.target == PROGRAM),
            "{width}: {acts:?}"
        );
        assert!(f.window.layout().side.is_some(), "{width}");
        f.key(Key::Char('j'), true);
        assert_eq!(
            f.window.layout().tree.is_some(),
            width >= crate::tree::COMPACT_WIDTH
        );
    }
}

#[test]
fn syntax_colours_leave_a_secondary_caret_legible_in_both_themes() {
    use cellix_wire::state::{Run, Token};
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("// hello\nnext\n");
        f.window.theme = theme;
        f.batch(
            0,
            vec![Change::Colours {
                id: A,
                revision: 1,
                lines: vec![(
                    0,
                    vec![Run {
                        start: 0,
                        end: 8,
                        token: Token::Comment,
                    }],
                )],
            }],
        );
        let pane = &mut f.window.panes[0];
        pane.place((1, 0), false);
        pane.additional.push(((0, 0), (0, 0)));
        f.draw();
        let y = (0..f.grid.height())
            .find(|y| f.grid.row_text(*y).contains("// hello"))
            .unwrap();
        let x = f.grid.row_text(y).find("// hello").unwrap() as u16;
        let cursor = f.grid.cell(x, y).style;
        assert_eq!((cursor.fg, cursor.bg), (theme.text.bg, theme.accent));
        assert_ne!(cursor.fg, f.grid.cell(x + 1, y).style.fg);
    }
}

#[test]
fn a_state_window_links_only_typed_letters_on_a_supporting_connection() {
    use cellix_wire::state::TYPING_SINCE;
    for minor in [TYPING_SINCE - 1, TYPING_SINCE] {
        let mut f = fixture("one\n");
        f.replica.minor = minor;
        f.key(Key::Char('a'), false);
        f.key(Key::Char('b'), false);
        f.paste("c");
        f.key(Key::Char('d'), false);
        assert_eq!(f.shown(0), "abcdone");
        let edits: Vec<_> = f
            .acts()
            .into_iter()
            .filter(|a| matches!(a.action, Action::Typed { .. } | Action::Edit { .. }))
            .collect();
        assert_eq!(edits.len(), 4);
        assert!(matches!(&edits[2].action,Action::Edit{insert,..} if insert=="c"));
        if minor < TYPING_SINCE {
            assert!(
                edits
                    .iter()
                    .all(|a| matches!(a.action, Action::Edit { .. }))
            );
        } else {
            assert!(matches!(
                &edits[0].action,
                Action::Typed { after: None, .. }
            ));
            assert!(
                matches!(&edits[1].action,Action::Typed{after:Some(previous),..} if *previous==edits[0].serial)
            );
            assert!(matches!(
                &edits[3].action,
                Action::Typed { after: None, .. }
            ));
        }
    }
}

#[test]
fn diagnostics_follow_characters_across_wide_glyphs_in_both_themes_and_tiers() {
    use cellix_wire::state::ProblemMark;
    for theme in [Theme::named(None), Theme::named(Some("light"))] {
        let mut f = fixture("界 café_2!\n");
        f.window.theme = theme;
        let change = |revision, column| Change::Diagnostics {
            id: A,
            revision,
            marks: vec![ProblemMark {
                line: 0,
                column,
                severity: 2,
            }],
        };
        f.batch(0, vec![change(1, 5)]);
        f.draw();
        let (x, y) = (0..f.grid.height())
            .find_map(|y| {
                (0..f.grid.width())
                    .find(|&x| f.grid.cell(x, y).symbol == "界")
                    .map(|x| (x, y))
            })
            .expect("wide glyph");
        assert_eq!(f.grid.cell(x - 4, y).style.fg, theme.warning());
        for col in 0..10 {
            assert_eq!(
                f.grid.cell(x + col, y).style.underline,
                (3..9).contains(&col),
                "column {col}"
            );
        }
        // An answer for an older revision cannot move the underline.
        f.batch(0, vec![change(0, 8)]);
        f.window.draw(&f.replica, &mut f.grid, &Pictures);
        let dots: Vec<_> = f
            .grid
            .paint
            .iter()
            .filter_map(|p| match p {
                cellix_render::Paint::Panel {
                    bounds,
                    fill: Some(colour),
                    ..
                } if *colour == theme.warning() => Some(*bounds),
                _ => None,
            })
            .collect();
        let start = cellix_render::Bounds::cells(f32::from(x + 3), f32::from(y) + 0.9, 0.18, 0.07);
        assert!(dots.contains(&start), "{dots:?}");
        assert_eq!(dots.len(), 15);
    }
}

#[test]
fn diagnostics_stay_under_the_visible_word_after_horizontal_scrolling() {
    use cellix_wire::state::ProblemMark;
    let text = format!("{}missing;", "a ".repeat(100));
    let mut f = fixture(&text);
    f.batch(
        0,
        vec![Change::Diagnostics {
            id: A,
            revision: 1,
            marks: vec![ProblemMark {
                line: 0,
                column: 203,
                severity: 1,
            }],
        }],
    );
    f.draw();
    assert!(!(0..f.grid.height()).any(|y| f.grid.row(y).iter().any(|cell| cell.style.underline)));
    f.key(Key::End, false);
    f.draw();
    let (x, y) = (0..f.grid.height())
        .find_map(|y| f.grid.row_text(y).find("missing;").map(|x| (x as u16, y)))
        .unwrap();
    for col in x..x + 7 {
        assert!(f.grid.cell(col, y).style.underline);
    }
    assert!(!f.grid.cell(x + 7, y).style.underline);
}

#[test]
fn machine_memory_sign_fills_both_reserved_cells() {
    use crate::foot::{draw_sign, sign_width};
    let theme = crate::theme::Theme::named(None);
    let mut grid = Grid::new(72, 1, theme.status);
    let end = 5 + sign_width(&CellMeasure) as u16;
    draw_sign(
        &mut grid,
        (5, end),
        0,
        (None, false),
        (&theme, &CellMeasure, true),
    );
    assert!(grid.text().contains("◔ Memory short"));
    for x in 5..end {
        assert_eq!(grid.cell(x, 0).style.bg, theme.found);
    }
    for x in [4, end] {
        assert_eq!(grid.cell(x, 0).style.bg, theme.status.bg);
    }
}

#[test]
fn machine_memory_sign_stays_amber_under_the_pointer_on_both_tiers() {
    use crate::foot::draw_sign;
    use cellix_render::{FontMeasure, Paint};
    for name in [None, Some("light")] {
        let theme = crate::theme::Theme::named(name);
        let mut grid = Grid::new(72, 1, theme.status);
        draw_sign(
            &mut grid,
            (5, 21),
            0,
            (None, true),
            (&theme, &CellMeasure, true),
        );
        let fill = grid.cell(5, 0).style.bg;
        assert_ne!(fill, theme.found);
        assert_ne!(fill, theme.row_hover);
        assert!(fill.0 > fill.2, "{fill:?}");
        let pixels = FontMeasure::new(17, 36);
        draw_sign(
            &mut grid,
            (5, 21),
            0,
            (Some((5.0, 21.0)), true),
            (&theme, &pixels, true),
        );
        assert!(
            grid.paint
                .iter()
                .any(|p| matches!(p,Paint::Panel {fill:Some(f),..} if *f == fill))
        );
    }
}

#[test]
fn machine_memory_tip_fits_the_measured_words_and_rounds_its_corners() {
    use cellix_render::{FontMeasure, Paint, UNIT, units};
    let mut f = fixture("body");
    let measure = FontMeasure::new(17, 36);
    let text = "Memory short: 4.5 GB free";
    f.replica.shell.memory_tip = Some(text.into());
    f.window.foot.framed = true;
    f.window.size = (160, 44);
    f.window.draw(&f.replica, &mut f.grid, &measure);
    f.window.hover = Some((f.window.foot_spots().sign.unwrap().0, 43));
    f.window.draw(&f.replica, &mut f.grid, &measure);
    let (x, width) = f
        .grid
        .paint
        .iter()
        .find_map(|p| match p {
            Paint::Text {
                x,
                text: words,
                font,
                ..
            } if words == text => Some((*x, units(measure.width(words, *font)))),
            _ => None,
        })
        .unwrap();
    let bounds = f
        .grid
        .paint
        .iter()
        .rev()
        .find_map(|p| match p {
            Paint::Panel {
                bounds, radius: 22, ..
            } if bounds.x < x
                && x < bounds.x + bounds.w
                && bounds.y <= 41 * UNIT
                && bounds.y + bounds.h > 41 * UNIT =>
            {
                Some(*bounds)
            }
            _ => None,
        })
        .unwrap();
    assert_eq!(x - bounds.x, UNIT);
    assert!((bounds.x + bounds.w - x - width - UNIT).abs() <= 1);
    assert_eq!(bounds.h, units(1.2));
    assert_ne!(
        f.grid.cell((bounds.x / UNIT) as u16, 41).style.bg,
        f.window.theme.popup
    );
}

#[test]
fn compass_previews_only_the_workspace_listed_for_the_press() {
    use cellix_wire::compass::Press;
    let mut f = fixture("open document");
    f.replica.minor = cellix_wire::compass::SIDEBAR_SINCE;
    let (shown, root) = crate::compass::tests::shown();
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let other = root.join("other");
    let out = f
        .window
        .open_project_compass(&mut f.replica, &other, true, &CellMeasure);
    assert!(out.is_empty() && !f.window.compass.is_open());
    assert_eq!(
        f.window.said.as_deref(),
        Some("This workspace is no longer listed")
    );

    // Even if tracking changed while the window opened, the listed
    // workspace's preview stays a preview.
    f.sent.clear();
    let out = f
        .window
        .open_project_compass(&mut f.replica, &root, true, &CellMeasure);
    f.take(out);
    assert!(f.window.compass.page.as_ref().unwrap().brief.preview);
    let presses: Vec<_> = f
        .acts()
        .into_iter()
        .filter_map(|a| match &a.action {
            Action::Compass(press) => Some(press),
            _ => None,
        })
        .collect();
    assert!(presses.iter().any(|p| matches!(p, Press::Preview { .. })));
    assert!(
        !presses
            .iter()
            .any(|p| matches!(p, Press::Track { .. } | Press::TrackFolder(_)))
    );
}

#[test]
fn compass_scrolls_by_the_displays_lines_for_each_notch_in_a_packet() {
    let mut f = fixture("open document");
    let (shown, _) = crate::compass::tests::shown();
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    f.window.show_compass(&f.replica, true);
    f.draw();
    let top = |f: &Fixture| f.window.compass.page.as_ref().unwrap().top;
    let first = f.grid.text();
    f.window.compass.wheel_lines = Some(1);
    f.input(Input::Mouse {
        kind: MouseKind::ScrollDown,
        steps: 2,
        x: 10.5,
        y: 3.5,
        mods: Mods::default(),
    });
    assert_eq!(top(&f), 2);
    assert_ne!(f.grid.text(), first);
    f.wheel(false);
    assert_eq!(top(&f), 1);
    f.window.compass.wheel_lines = Some(3);
    f.wheel(true);
    assert_eq!(top(&f), 4);
    f.wheel(false);
    assert_eq!(top(&f), 1);
}

#[test]
fn compass_sidebar_starts_a_wheel_gesture_one_row_at_a_time() {
    let mut f = fixture("open document");
    f.replica.minor = cellix_wire::compass::SIDEBAR_SINCE;
    f.window.foot.framed = true;
    let out = f.window.resize(&mut f.replica, (160, 10));
    f.take(out);
    let (shown, _) = crate::compass::tests::shown();
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    let out = f
        .window
        .command(
            &mut f.replica,
            cellix_input::Command::ShowCompass,
            &CellMeasure,
        )
        .unwrap();
    f.take(out);
    f.draw();
    let first = f.grid.text();
    f.wheel(true);
    assert_eq!(f.window.compass.side.top, 1);
    assert_ne!(f.grid.text(), first);
    f.wheel(false);
    assert_eq!(f.window.compass.side.top, 0);
    assert_eq!(f.grid.text(), first);
}

#[test]
fn compass_side_accepts_only_the_presented_reading_and_old_windows_keep_the_page() {
    use cellix_input::Command;
    use cellix_wire::compass::{Press, SIDEBAR_SINCE, Shown};
    for minor in [SIDEBAR_SINCE - 1, SIDEBAR_SINCE] {
        let mut f = fixture("open document");
        f.replica.minor = minor;
        f.window.foot.framed = true;
        let out = f.window.resize(&mut f.replica, (160, 42));
        f.take(out);
        let mut shown = Shown {
            folders: vec![("/work".into(), None)],
            ..Shown::default()
        };
        f.batch(0, vec![Change::Compass(Box::new(shown.clone()))]);
        let out = f
            .window
            .command(&mut f.replica, Command::ShowCompass, &CellMeasure)
            .unwrap();
        f.take(out);
        f.draw();
        if minor < SIDEBAR_SINCE {
            assert!(f.window.compass.is_open() && !f.window.compass.sidebar);
            assert!(
                f.window
                    .command(&mut f.replica, Command::CompassTrack, &CellMeasure)
                    .is_none()
            );
            continue;
        }
        let (x, y) = (0..42)
            .find_map(|y| at_words(&f, y, "Track this workspace").map(|x| (x, y)))
            .unwrap();
        shown.folders[0].0 = "/another".into();
        f.batch(0, vec![Change::Compass(Box::new(shown))]);
        let tracked = |f: &Fixture| {
            f.sent
                .iter()
                .filter_map(|m| match m {
                    ClientMsg::Act(a)
                        if matches!(a.action, Action::Compass(Press::Track { .. })) =>
                    {
                        Some(a.revision)
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        f.press(x, y);
        assert!(tracked(&f).is_empty());
        f.press(x, y);
        assert_eq!(tracked(&f), [f.seq]);
        f.batch(
            0,
            vec![Change::Compass(Box::new(Shown {
                too_large: true,
                ..Shown::default()
            }))],
        );
        f.draw();
        assert!(f.grid.text().contains("Too much Compass data"));
        f.press(x, y);
        assert_eq!(tracked(&f).len(), 1);
    }
}

#[test]
fn compass_side_accepts_only_one_bounded_reading_per_batch() {
    use cellix_wire::compass::{MOST_BYTES, SIDEBAR_SINCE, Shown};
    let mut f = fixture("open document");
    f.replica.minor = SIDEBAR_SINCE;
    let huge = Shown {
        folders: vec![("a".repeat(MOST_BYTES).into(), None)],
        ..Shown::default()
    };
    for rows in [vec![huge], vec![Shown::default(), Shown::default()]] {
        assert!(
            f.replica
                .snapshot(Snapshot {
                    epoch: 2,
                    seq: 5,
                    through: 0,
                    objects: rows
                        .iter()
                        .cloned()
                        .map(|s| Object::Compass(Box::new(s)))
                        .collect()
                })
                .is_err()
        );
        assert!(
            f.replica
                .delta(Delta {
                    epoch: 2,
                    base: f.seq,
                    seq: f.seq + 1,
                    through: 0,
                    changes: rows
                        .into_iter()
                        .map(|s| Change::Compass(Box::new(s)))
                        .collect()
                })
                .is_err()
        );
        assert!(f.replica.compass.is_none());
    }
}

/// The sidebar's button stands on the files' row too: before the tabs with the sidebar away,
/// and what it does is said in a tip clear of the lines round it.
#[test]
fn a_files_tabs_have_the_sidebars_button_before_them_while_its_away() {
    use cellix_render::{FontMeasure, Paint, RegionKind, UNIT};
    let pixels = FontMeasure::new(17, 50).with_type_row(36);
    for measure in [&pixels as &dyn Measure, &CellMeasure] {
        let mut f = fixture("open document");
        f.window.foot.framed = true;
        f.replica.kinds.push("Folder".into());
        f.window.tree_on = true;
        let out = f.window.resize(&mut f.replica, (120, 40));
        f.take(out);
        f.grid = Grid::new(120, 40, Style::default());
        let draw = |f: &mut Fixture| f.window.draw(&f.replica, &mut f.grid, measure);
        draw(&mut f);
        let first = |f: &Fixture| {
            let tab = f.window.hits.iter().find(|(_, h)| matches!(h, Hit::Tab(_)));
            tab.expect("a tab").0.x
        };
        assert!(f.window.layout().tree.is_some());
        assert_eq!(first(&f), f.window.layout().tabs.x, "beside the sidebar");
        let command = cellix_input::Command::ToggleSidebar;
        f.window.run_command(&mut f.replica, command);
        draw(&mut f);
        assert!(f.window.layout().tree.is_none());
        let row = f.window.layout().tabs;
        // On cells the views stay down the left, the button at their foot, as on frames.
        let (at, said) = if measure.in_cells() {
            assert_eq!(first(&f), row.x, "the rail has the button");
            ((1, 37), 37)
        } else {
            assert_eq!(first(&f), row.x + 3, "room for the button");
            ((row.x + 1, row.y), 1)
        };
        f.window.hover = Some(at);
        draw(&mut f);
        assert!(
            f.grid.row_text(said).contains("Show Sidebar"),
            "{}",
            f.grid.text()
        );
        if !measure.in_cells() {
            let tip = (f.grid.regions().iter())
                .find(|r| matches!(r.kind, RegionKind::Tooltip))
                .expect("the tip's box")
                .bounds;
            // 50 px a row and 17 a column: 8 px and the line's own from each.
            assert!((tip.y - UNIT) * 50 >= 9 * UNIT, "{tip:?}");
            assert!(tip.x * 17 >= 9 * UNIT, "{tip:?}");
            // Into the next row by no more than its air over its words, 7 px of its 50.
            assert!(
                (tip.y + tip.h - 2 * UNIT) * 50 <= 7 * UNIT,
                "over the next row's words: {tip:?}"
            );
            let words = f.grid.paint.iter().find_map(|p| match p {
                Paint::Text { x, text, .. } if text == "Show Sidebar" => Some(*x),
                _ => None,
            });
            assert!(words.is_some_and(|x| x > tip.x), "{tip:?}");
        }
        let out = f.window.input(
            &mut f.replica,
            &Input::Mouse {
                kind: MouseKind::Left,
                x: f32::from(at.0) + 0.5,
                y: f32::from(at.1) + 0.5,
                steps: 1,
                mods: Mods::default(),
            },
            measure,
        );
        f.take(out);
        assert!(f.window.layout().tree.is_some(), "one press brings it back");
    }
}

/// In a narrow window the sidebar is a drawer over the file: opening a file puts it away.
#[test]
fn a_file_opened_from_the_drawer_of_a_narrow_window_puts_it_away() {
    let mut f = fixture("open document");
    f.window.foot.framed = true;
    f.replica.kinds.push("Folder".into());
    f.window.tree_on = true;
    let out = f.window.resize(&mut f.replica, (60, 30));
    f.take(out);
    assert!(f.window.layout().tree.is_none(), "no room beside the file");
    f.window.sidebar_drawer = true;
    f.window.lay_out();
    assert!(f.window.layout().tree.is_some());
    let path = f.replica.shell.tabs[0].path.clone();
    f.window.open(&f.replica, path);
    assert!(f.window.layout().tree.is_none());
}

#[test]
fn the_compass_sidebar_button_shows_on_the_first_press_and_stays_after_the_rail() {
    use cellix_render::{FontMeasure, Icon, Paint};
    let pixels = FontMeasure::new(17, 37);
    for (width, measure) in [
        (72, &pixels as &dyn Measure),
        (92, &pixels),
        (160, &CellMeasure),
    ] {
        let mut f = fixture("open document");
        f.replica.minor = cellix_wire::compass::SIDEBAR_SINCE;
        f.window.foot.framed = true;
        f.replica.kinds.push("Folder".into());
        f.batch(0, vec![Change::Compass(Box::default())]);
        f.window.show_compass(&f.replica, true);
        f.window.compass.sidebar = true;
        f.window.resize(&mut f.replica, (width, 44));
        f.grid = Grid::new(width, 44, Style::default());
        let draw = |f: &mut Fixture| {
            f.window.draw(&f.replica, &mut f.grid, measure);
            f.window.presented();
        };
        let press = |f: &mut Fixture, x: u16, y: u16| {
            let out = f.window.input(
                &mut f.replica,
                &Input::Mouse {
                    kind: MouseKind::Left,
                    x: f32::from(x) + 0.5,
                    y: f32::from(y) + 0.5,
                    steps: 1,
                    mods: Mods::default(),
                },
                measure,
            );
            f.take(out);
            draw(f);
        };
        draw(&mut f);
        if width == 72 {
            assert!(!f.window.tree_hidden && f.window.layout().tree.is_none());
        } else {
            let area = f.window.layout().tree.unwrap();
            if measure.in_cells() {
                press(&mut f, 1, 41);
            } else {
                assert!(f.grid.paint.iter().any(|p| matches!(
                    p,
                    Paint::Icon {
                        icon: Icon::HideSidebar,
                        ..
                    }
                )));
                press(&mut f, area.right() - 2, 0);
            }
            assert!(f.window.layout().tree.is_none());
        }
        let (x, y) = if measure.in_cells() {
            (1, 41)
        } else {
            (f.window.layout().tabs.x + 1, 0)
        };
        if measure.in_cells() {
            assert!(f.window.layout().tabs.x > 1);
        } else {
            assert!(f.grid.paint.iter().any(|p| matches!(
                p,
                Paint::Icon {
                    icon: Icon::ShowSidebar,
                    ..
                }
            )));
        }
        f.window.hover = Some((x, y));
        draw(&mut f);
        if measure.in_cells() {
            assert!(f.grid.text().contains("Show Sidebar"), "{}", f.grid.text());
        } else {
            assert!(f.grid.paint.iter().any(|p|matches!(p,Paint::Text{text,max_width,font,..} if text=="Show Sidebar" && *max_width>=cellix_render::units(measure.width(text,*font)))));
        }
        press(&mut f, x, y);
        assert!(f.window.layout().tree.is_some() && f.window.compass.is_open());
        if width == 72 {
            press(&mut f, crate::tree::WIDTH + 1, 0);
            assert!(f.window.layout().tree.is_none());
        }
    }
}

#[test]
fn the_compass_sidebar_drawer_stays_closed_after_widening_and_narrowing() {
    let mut f = fixture("open document");
    f.replica.minor = cellix_wire::compass::SIDEBAR_SINCE;
    f.replica.kinds.push("Folder".into());
    f.window.foot.framed = true;
    f.batch(0, vec![Change::Compass(Box::default())]);
    f.window.show_compass(&f.replica, true);
    f.window.compass.sidebar = true;
    let resize = |f: &mut Fixture, width| {
        let out = f.window.resize(&mut f.replica, (width, 44));
        f.take(out);
        f.grid = Grid::new(width, 44, Style::default());
        f.draw();
    };
    resize(&mut f, 72);
    assert!(f.window.layout().tree.is_none());
    let row = f.window.layout().tabs;
    f.press(row.x + 1, row.y);
    assert!(f.window.layout().tree.is_some());
    resize(&mut f, 80);
    assert!(f.window.layout().tree.is_some());
    resize(&mut f, 120);
    assert!(f.window.layout().tree.is_some());
    resize(&mut f, 72);
    assert!(f.window.layout().tree.is_none() && f.window.compass.is_open());
}

/// Over a page such as Review a narrow window has no sidebar beside it: a view's command shows
/// it as a drawer on the first press, whether or not it was the view shown before.
#[test]
fn a_sidebar_views_command_opens_a_drawer_over_a_page_in_a_narrow_window() {
    use cellix_input::Command;
    for width in [60, 96] {
        for (command, before) in [
            (Command::ShowTodos, false),
            (Command::ShowTodos, true),
            (Command::ShowOutline, false),
            (Command::ShowOutline, true),
            (Command::ShowSourceControl, false),
            (Command::ShowSourceControl, true),
            (Command::ShowAgentContext, false),
        ] {
            let mut f = fixture("open document");
            f.replica.minor = cellix_wire::MINOR;
            f.replica.kinds.push("Folder".into());
            f.window.foot.framed = true;
            f.window.tree_on = true;
            f.batch(0, vec![Change::Compass(Box::default())]);
            f.window.show_compass(&f.replica, true);
            f.window.side.show(super::side::Panel::Comments, false);
            let out = f.window.resize(&mut f.replica, (width, 40));
            f.take(out);
            f.window.todos.shown = before && command == Command::ShowTodos;
            f.window.outline.shown = before && command == Command::ShowOutline;
            f.window.source.shown = before && command == Command::ShowSourceControl;
            f.window.lay_out();
            let at = format!("{command:?} at {width}, shown before: {before}");
            assert!(f.window.needs_drawer(), "{at}");
            assert!(f.window.layout().tree.is_none(), "{at}");
            f.window.command(&mut f.replica, command, &CellMeasure);
            assert!(f.window.layout().tree.is_some(), "{at}");
            assert!(f.window.compass.is_open(), "{at}");
        }
    }
}

#[test]
fn the_briefs_main_give_names_the_tab_painted_or_opens_its_menu() {
    use cellix_wire::compass::{
        BriefPress, GiveTo, Giver, Givers, Press, SIDEBAR_SINCE, brief::Brief,
    };
    let mut f = fixture("open document");
    f.replica.minor = SIDEBAR_SINCE;
    let out = f.window.resize(&mut f.replica, (170, 70));
    f.take(out);
    let (mut shown, root) = crate::compass::tests::shown();
    shown.briefs = vec![(
        root.clone(),
        Brief {
            recommendations: vec![crate::compass::tests::recommendation("a")],
            ..Default::default()
        },
    )];
    let row = Giver {
        label: "Give to Claude".into(),
        icon: None,
        note: None,
        to: GiveTo::Tab(7),
    };
    shown.give = Some(Givers {
        default: Some(row.clone()),
        groups: vec![("Open tabs".into(), vec![row])],
    });
    f.batch(0, vec![Change::Compass(Box::new(shown.clone()))]);
    let out = f
        .window
        .open_project_compass(&mut f.replica, &root, false, &CellMeasure);
    f.take(out);
    f.draw();
    let give = |f: &mut Fixture| {
        let (x, y) = (0..69)
            .find_map(|y| at_words(f, y, "Give to").map(|x| (x, y)))
            .unwrap_or_else(|| panic!("{}", f.grid.text()));
        f.sent.clear();
        f.press(x + 1, y);
    };
    give(&mut f);
    assert!(f.acts().iter().any(|a|matches!(&a.action,Action::Compass(Press::Brief{root:r,press:BriefPress::GiveTo(id,GiveTo::Tab(7)),preview:false}) if r==&root && id=="a")));
    shown.give.as_mut().unwrap().default = None;
    f.batch(0, vec![Change::Compass(Box::new(shown))]);
    f.draw();
    give(&mut f);
    assert!(f.window.menu.is_some(), "{}", f.grid.text());
    assert!(
        !f.acts()
            .iter()
            .any(|a| matches!(a.action, Action::Compass(Press::Brief { .. })))
    );
}
