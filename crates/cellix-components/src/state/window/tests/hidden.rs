//! A page that takes the panes' place hides the file, and nothing the person does there
//! reaches it (codex-review on #134's first slice, 1, 4 and 5): one rule, checked here over
//! every page and every way in.

use super::*;

/// The pages that take the panes' place.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Over {
    Settings,
    Compass,
    Review,
}

const EVERY: [Over; 3] = [Over::Settings, Over::Compass, Over::Review];

const TEXT: &str = "oned two\n(three)\nfour\n";

/// Opens `over` over the file, as the server sends it.
fn put_over(f: &mut Fixture, over: Over, through: u64) {
    use cellix_wire::review::{Basis, DiffHead};
    let change = match over {
        Over::Settings => Change::Settings(Box::default()),
        Over::Compass => Change::Compass(Box::new(crate::compass::tests::shown().0)),
        Over::Review => Change::DiffHead(Box::new(cellix_wire::page::Head {
            id: 77,
            revision: 1,
            rows: 0,
            of: DiffHead {
                path: "a.txt".into(),
                basis: Basis::Tree,
                title: String::new(),
                hunks: Vec::new(),
                new_lines: 3,
                drawn: 0,
            },
        })),
    };
    f.batch(through, vec![change]);
    if over == Over::Compass {
        f.window.show_compass(&f.replica, true);
    }
    f.draw();
    let shown = f.grid.text();
    assert!(!shown.contains("oned"), "{over:?} hides the file: {shown}");
}

/// A window of 100 × 24 on `TEXT`, with a server of this version.
fn wide() -> Fixture {
    let mut f = fixture(TEXT);
    f.replica.minor = cellix_wire::MINOR;
    let out = f.window.resize(&mut f.replica, (100, 24));
    f.take(out);
    f.draw();
    f.sent.clear();
    f
}

/// What the window sent that acts on the file: all but a search, which changes nothing.
fn on_the_file(f: &Fixture) -> Vec<Action> {
    (f.acts().into_iter())
        .filter(|a| a.target == A && !matches!(a.action, Action::Search { .. }))
        .map(|a| a.action.clone())
        .collect()
}

fn chord(f: &mut Fixture, key: Key, mods: Mods) {
    f.input(Input::Key {
        key,
        mods,
        repeat: false,
    });
}

/// Typing, a paste, the keys that edit or move, every chord and every command, from the
/// palette or by its key, leave the hidden file, its caret, its selection and its scroll as
/// they were, and copy nothing of it. The window's own go on: the palette opens over the page.
#[test]
fn nothing_typed_pressed_or_run_reaches_a_file_a_page_hides() {
    use cellix_input::Command;
    for over in EVERY {
        let mut f = wide();
        // A selection, which Copy, Cut and typing would take.
        let shift = Mods {
            shift: true,
            ..Mods::default()
        };
        chord(&mut f, Key::Right, shift);
        put_over(&mut f, over, 0);
        let stood = f.window.panes[0].view();
        assert!(stood.anchor.is_some(), "selected");
        f.sent.clear();
        let check = |f: &Fixture, what: &str| {
            assert_eq!(on_the_file(f), [], "{over:?}: {what}");
            assert_eq!(f.window.pending(), 0, "{over:?}: {what}");
            assert_eq!(f.window.panes[0].view(), stood, "{over:?}: {what}");
            assert_eq!(f.copied, Vec::<String>::new(), "{over:?}: {what}");
        };

        f.input(Input::Text("typed".into()));
        check(&f, "text");
        let out = f.window.paste(&mut f.replica, "pasted\n", &CellMeasure);
        f.take(out);
        check(&f, "a paste");
        for key in [
            Key::Char('x'),
            Key::Char(')'),
            Key::Char('"'),
            Key::Backspace,
            Key::Delete,
            Key::Enter,
            Key::Tab,
            Key::Left,
            Key::Down,
            Key::End,
            Key::PageDown,
        ] {
            f.key(key, false);
            check(&f, &format!("{key:?}"));
        }
        let letters = "zyxcvasdfrgl/ ku".chars().map(Key::Char);
        for key in letters.chain([Key::Backspace, Key::Home, Key::End, Key::Left, Key::Right]) {
            for bits in 0..8 {
                let mods = Mods {
                    ctrl: bits & 1 == 0,
                    cmd: bits & 1 == 1,
                    shift: bits & 2 != 0,
                    alt: bits & 4 != 0,
                };
                chord(&mut f, key, mods);
                f.window.palette.close();
                f.window.go_to = None;
                // Where Find or a list would have taken them.
                f.input(Input::Text("w".into()));
                f.key(Key::Enter, false);
                check(&f, &format!("{key:?} with {mods:?}"));
            }
        }
        for y in 1..23 {
            for x in [0, 4, 8, 50, 99] {
                f.press(x, y);
                let kept = f.window.panes[0].view();
                assert_eq!(kept, stood, "{over:?}: a press at {x},{y}");
            }
        }
        // A press may have closed the page or opened another over it: put it as it was.
        let mut f = wide();
        chord(&mut f, Key::Right, shift);
        put_over(&mut f, over, 0);
        f.sent.clear();
        let own = [
            Command::Copy,
            Command::Cut,
            Command::Newline,
            Command::DeleteBackward,
            Command::Complete,
            Command::GoToLine,
        ];
        for command in (crate::commands::COMMANDS.iter().map(|(_, c)| *c)).chain(own) {
            // The tabs' own, which `closing_the_tab_under_a_page` and the tabs' tests hold.
            if matches!(
                command,
                Command::CloseTab | Command::NextTab | Command::PreviousTab | Command::ShowTab(_)
            ) {
                continue;
            }
            let out = (f.window).command(&mut f.replica, command, &CellMeasure);
            f.take(out.unwrap_or_default());
            f.window.palette.close();
            f.window.go_to = None;
            check(&f, &format!("{command:?}"));
        }
        // The palette's own way, and it opens over the page.
        let both = Mods {
            ctrl: true,
            shift: true,
            ..Mods::default()
        };
        chord(&mut f, Key::Char('p'), both);
        assert!(f.window.palette.is_open(), "{over:?}: the palette");
        f.input(Input::Text("Duplicate Line".into()));
        f.key(Key::Enter, false);
        check(&f, "Duplicate Line picked in the palette");
        let said = f.window.said.clone().unwrap_or_default();
        assert!(said.contains("file"), "{over:?}: it says why: {said:?}");
    }
}

/// Closing the tab under a page closes the page, never the file behind it: Settings and
/// Compass go, as on frames, and Review, which has no close here yet, stays.
#[test]
fn closing_the_tab_under_a_page_never_closes_the_hidden_file() {
    for over in EVERY {
        let mut f = wide();
        put_over(&mut f, over, 0);
        f.sent.clear();
        f.key(Key::Char('w'), true);
        assert_eq!(on_the_file(&f), [], "{over:?}");
        let shown = f.grid.text();
        assert_eq!(shown.contains("oned"), over != Over::Review, "{shown}");
        // The page gone, the file is in front and this one is its own.
        let close = cellix_input::Command::CloseTab;
        let out = f.window.command(&mut f.replica, close, &CellMeasure);
        f.take(out.unwrap_or_default());
        let closed = on_the_file(&f);
        match over {
            Over::Review => assert_eq!(closed, [], "{over:?}"),
            _ => assert_eq!(closed, [Action::Close], "{over:?}"),
        }
    }
}

/// Find's bar stands over the file, so a page that hides it hides the bar, and nothing lands
/// on it: a press where Replace All stood, Enter in its box, and matches that come late, do
/// nothing to the file. It's there again once the page goes.
#[test]
fn finds_bar_does_nothing_under_a_page() {
    use cellix_wire::state::Match;
    for over in EVERY {
        let mut f = wide();
        f.key(Key::Char('r'), true);
        f.input(Input::Text("two".into()));
        f.key(Key::Tab, false);
        f.input(Input::Text("2".into()));
        let through = f.acts().last().unwrap().serial;
        let found = || Change::Matches {
            id: A,
            revision: 1,
            matches: vec![Match {
                from: (0, 5),
                to: (0, 8),
            }],
            invalid: None,
        };
        f.batch(through, vec![found()]);
        f.draw();
        let bar = f.window.find_area().expect("the bar");
        put_over(&mut f, over, through);
        // Off the match, which one that comes late would select again.
        f.window.panes[0].place((1, 2), false);
        if let Some(finding) = &mut f.window.finding {
            finding.fresh();
        }
        let stood = f.window.panes[0].view();
        f.sent.clear();
        assert!(f.window.find_area().is_none(), "{over:?}: the bar shows");
        for y in bar.y..bar.bottom() {
            for x in bar.x..bar.right() {
                f.press(x, y);
                assert_eq!(on_the_file(&f), [], "{over:?}: a press at {x},{y}");
            }
        }
        f.key(Key::Enter, false);
        let alt = Mods {
            alt: true,
            ..Mods::default()
        };
        chord(&mut f, Key::Enter, alt);
        assert_eq!(on_the_file(&f), [], "{over:?}: Enter");
        f.batch(through, vec![found()]);
        assert_eq!(f.window.panes[0].view(), stood, "{over:?}: found late");
        let gone = match over {
            Over::Settings => {
                f.batch(through, vec![Change::Gone(cellix_wire::state::SETTINGS)]);
                true
            }
            Over::Compass => {
                f.window.show_compass(&f.replica, false);
                true
            }
            Over::Review => {
                f.batch(through, vec![Change::Gone(77)]);
                true
            }
        };
        assert!(
            gone && f.window.find_area().is_some(),
            "{over:?}: it's back"
        );
    }
}

/// The list of words at the caret goes with the file, shown already or answered late: a press
/// where a word of it was, Tab and Enter put nothing in.
#[test]
fn suggestions_do_nothing_under_a_page() {
    use cellix_wire::state::{Suggestion, SuggestionKind};
    let list = |f: &mut Fixture, through| {
        let items = vec![Suggestion {
            label: "oneder".into(),
            kind: SuggestionKind::Word,
        }];
        f.batch(
            through,
            vec![Change::Suggestions {
                id: A,
                typed: 0,
                items,
                more: false,
            }],
        );
        f.draw();
    };
    for over in EVERY {
        for late in [false, true] {
            let mut f = wide();
            f.key(Key::Char(' '), true);
            let through = f.acts().last().expect("asked").serial;
            if !late {
                list(&mut f, through);
                assert!(f.window.suggest_area().is_some(), "{over:?}: listed");
            }
            put_over(&mut f, over, through);
            if late {
                list(&mut f, through);
            }
            f.sent.clear();
            assert!(f.window.suggest_area().is_none(), "{over:?}: the list");
            for y in 1..5 {
                for x in 4..12 {
                    f.press(x, y);
                }
            }
            f.key(Key::Tab, false);
            f.key(Key::Enter, false);
            assert_eq!(on_the_file(&f), [], "{over:?}, late {late}");
            assert_eq!(f.window.pending(), 0, "{over:?}, late {late}");
        }
    }
}

/// A key pressed before its lines came waits for them; a page that takes the file's place
/// first drops it, and the window says so, as for a file that left its pane.
#[test]
fn typing_that_waited_for_lines_is_dropped_once_a_page_hides_the_file() {
    for over in EVERY {
        let mut f = wide();
        f.revision += 1;
        let revision = f.revision;
        let head = head(TEXT, revision);
        f.batch(0, vec![Change::Invalidate { id: A, head }]);
        f.key(Key::Char('x'), false);
        assert!(!f.window.waiting.is_empty(), "{over:?}: it waits");
        put_over(&mut f, over, 0);
        f.sent.clear();
        let generation = f.replica.doc(A).unwrap().generation;
        let chunk = Chunk {
            first: 0,
            start: 0,
            text: TEXT.into(),
        };
        f.batch(
            0,
            vec![Change::Chunk {
                id: A,
                generation,
                revision,
                chunk,
            }],
        );
        assert_eq!(on_the_file(&f), [], "{over:?}");
        assert_eq!(f.window.pending(), 0, "{over:?}");
        assert!(f.window.waiting.is_empty(), "{over:?}: let go of");
        let said = f.window.said.clone().unwrap_or_default();
        assert!(said.contains("dropped"), "{over:?}: {said:?}");
    }
}

/// Ctrl+J with no terminal yet asks for one and gives the side pane the keyboard before it
/// shows. Under Settings the keys till then are the page's, never the hidden file's.
#[test]
fn keys_before_the_side_pane_shows_stay_with_the_page() {
    let mut f = wide();
    put_over(&mut f, Over::Settings, 0);
    f.sent.clear();
    f.key(Key::Char('j'), true);
    assert!(f.window.side.focused && f.window.layout().side.is_none());
    let asked = |f: &Fixture| {
        (f.acts().iter())
            .filter(|a| a.action == Action::Command("toggle_terminal".into()))
            .count()
    };
    assert_eq!(asked(&f), 1, "the terminal is still asked for");
    f.input(Input::Text("mini".into()));
    let page = &f.window.settings.as_ref().expect("open").page;
    assert_eq!(page.filter.text(), "mini");
    assert_eq!(f.window.pending(), 0);
}
