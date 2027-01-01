//! Drive the command palette and the visible headings, including changes
//! that were received before the next screen reached the person.
use super::state_harness::*;
use cellix_wire::state::{Action, OUTLINE_SINCE, Outcome};

fn show(a: &mut StateClient) {
    a.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("Show Outline");
    a.key(Key::Enter, false);
}

fn line(a: &StateClient) -> u32 {
    let w = &a.state.window;
    w.panes[w.focus].view().caret.0
}

#[test]
fn state_outline_follows_the_document_and_opens_headings_in_one_window() {
    let text = format!("# First\n{}## Further\nEnd\n", "a line\n".repeat(90));
    let (_dir, mut core) = core_with(&[("draft.md", &text), ("more.md", "# More\n")]);
    let mut a = StateClient::attach(&mut core, (145, 38));
    let mut b = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.outlines.is_empty());
    show(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.outlines.len(), 1);
    assert_eq!(a.outlines[0].rows[1].line, Some(91));
    press_word(&mut a, "Further");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(line(&a), 91);
    assert_eq!(line(&b), 0);
    assert!(b.outlines.is_empty());
    assert_eq!(a.outlines.len(), 1, "navigating needs no new list");
    press_word(&mut a, "more.md");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_ne!(a.state.window.active(), b.state.window.active());
    assert_eq!(a.outlines.last().unwrap().rows[0].title, "More");
    show(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.window.layout().tree.is_none());
    let lists = a.outlines.len();
    a.typed("# New ");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.outlines.len(), lists, "hidden list unsubscribed");
}

#[test]
fn state_outline_opens_an_included_chapter_at_its_own_line() {
    let (_dir, mut core) = core_with(&[
        ("paper.tex", "\\section{Start}\n\\input{chapter}\n"),
        ("chapter.tex", "\n\n\\section{Method}\n"),
    ]);
    let mut a = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a]);
    show(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.outlines[0].rows[1].line, None);
    let initial = a.state.window.active();
    press_word(&mut a, "Method");
    settle(&mut core, &mut [&mut a]);
    assert_ne!(a.state.window.active(), initial);
    assert_eq!(line(&a), 2);
    assert_eq!(a.outlines.last().unwrap().rows[0].title, "Method");
    assert_eq!(a.outlines.last().unwrap().rows[0].line, Some(2));
}

#[test]
fn state_outline_rejects_a_replaced_heading_at_both_ends() {
    let (_dir, mut core) = core_with(&[("draft.md", "# First\n\n## Later\n")]);
    let mut a = StateClient::attach(&mut core, (145, 38));
    let mut b = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a, &mut b]);
    show(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    let shown = a.outlines[0].clone();
    a.hold_picture = true;
    // Another heading comes to stand second, where the picture still shows "Later".
    b.key(Key::End, false);
    b.key(Key::Enter, false);
    b.typed("## Extra");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.outlines.last().unwrap().rows[1].title, "Extra");
    let before = line(&a);
    press_word(&mut a, "Later");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(line(&a), before);
    assert!(
        a.state
            .window
            .said
            .as_deref()
            .is_some_and(|s| s.contains("outline changed"))
    );
    let out = a.state.window.act_on(
        &a.state.replica,
        shown.id,
        Action::PickHeading {
            serial: shown.serial,
            index: 1,
        },
    );
    a.out(out);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert_eq!(line(&a), before);
}

#[test]
fn state_outline_marks_the_heading_at_the_caret_in_cells_without_another_list() {
    let (_dir, mut core) = core_with(&[("draft.md", "# First\n## Next\n")]);
    let mut a = StateClient::attach(&mut core, (145, 38));
    settle(&mut core, &mut [&mut a]);
    show(&mut a);
    settle(&mut core, &mut [&mut a]);
    let area = a.state.window.layout().tree.unwrap();
    let row = |a: &StateClient, word: &str| {
        (area.y..area.bottom())
            .find(|&y| {
                a.grid
                    .row_text(y)
                    .chars()
                    .take(area.right() as usize)
                    .collect::<String>()
                    .contains(word)
            })
            .unwrap()
    };
    let first = row(&a, "First");
    let next = row(&a, "Next");
    let selected = a.state.window.theme.selection;
    assert_eq!(a.grid.cell(area.x + 2, first).style.bg, selected);
    assert_ne!(a.grid.cell(area.x + 4, next).style.bg, selected);
    a.key(Key::Down, false);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(line(&a), 1);
    assert_eq!(a.grid.cell(area.x + 4, next).style.bg, selected);
    assert_ne!(a.grid.cell(area.x + 2, first).style.bg, selected);
    assert_eq!(a.outlines.len(), 1);
}

#[test]
fn state_outline_is_off_for_an_older_peer() {
    let (_dir, mut core) = two_files();
    // The Hello advertises an older client. An unsolicited watch
    // must not make a new server send headings to that peer.
    let mut a = StateClient::attach_at(&mut core, (145, 38), OUTLINE_SINCE - 1);
    settle(&mut core, &mut [&mut a]);
    let id = a.state.window.active().unwrap();
    let out = a
        .state
        .window
        .act_on(&a.state.replica, id, Action::WatchOutline);
    a.out(out);
    settle(&mut core, &mut [&mut a]);
    assert!(a.outlines.is_empty());
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    // Conversely an older server advertises its minor in Start.
    a.state.replica.minor = OUTLINE_SINCE - 1;
    show(&mut a);
    settle(&mut core, &mut [&mut a]);
    assert!(a.outlines.is_empty());
    assert!(!text_of(&a.grid).contains("OUTLINE"));
}
