//! The Ports tab, driven through the app and read off the drawn grid: a real program's port
//! appears with its tab and command, Open in browser asks the window for the page, and Stop
//! forwarding asks it to cancel the forward it reported.

use std::time::{Duration, Instant};

use cellix_input::{Command, Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::App;
use crate::ports::Listener;

fn screen(app: &App) -> Grid {
    let mut grid = Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    grid
}

fn mouse(kind: MouseKind, x: u16, y: u16) -> Event {
    Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: x as f32,
        fine_y: y as f32 + 0.5,
        mods: Mods::default(),
    })
}

/// Where `words` start on the screen.
fn find(app: &App, words: &str) -> (u16, u16) {
    let grid = screen(app);
    for y in 0..grid.height() {
        if let Some(at) = grid.row_text(y).find(words) {
            let x = grid.row_text(y)[..at].chars().count() as u16;
            return (x, y);
        }
    }
    panic!("no {words:?} on\n{}", grid.text());
}

fn press(app: &mut App, words: &str) {
    let (x, y) = find(app, words);
    app.handle(mouse(MouseKind::Move, x + 1, y));
    app.handle(mouse(MouseKind::Left, x + 1, y));
}

/// Where the stop square that stops forwarding stands on the row of `port`, if it has one (the pane's
/// own tab has a ×, a different mark), or none if the row has none.
fn stop_of(app: &App, port: &str) -> Option<(u16, u16)> {
    let (_, y) = find(app, port);
    let row = screen(app).row_text(y);
    let at = row.rfind('\u{25a0}')?;
    Some((row[..at].chars().count() as u16, y))
}

fn project() -> (tempfile::TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (220, 40));
    app.view.native_browser = true;
    // Room for a row's forward, its program and its tab beside the buttons.
    app.dock.width = Some(150);
    (dir, app)
}

fn dev_server(port: u16) -> Listener {
    Listener {
        port,
        tab: "Terminal".into(),
        command: "node server.js".into(),
    }
}

/// The empty list says its state in the text's colour and explains the next step quietly, so
/// it has a first line to read (the tour's ui-expert found both lines alike).
#[test]
fn the_empty_ports_list_says_its_state_above_the_quiet_explanation() {
    let (_dir, mut app) = project();
    app.run(Command::ShowPorts);
    let grid = screen(&app);
    let (x, y) = find(&app, "No ports yet");
    let (ex, ey) = find(&app, "Start a dev server in a terminal");
    let state = grid.cell(x, y).style.fg;
    let explain = grid.cell(ex, ey).style.fg;
    assert_eq!(
        state,
        app.theme().text.fg,
        "the state is in the text's colour"
    );
    assert_ne!(state, explain, "the explanation is quieter than it");
}

/// A port a program listens on is a row with the program and its tab; Open in browser asks
/// the window to open it, which forwards it where the window is on another machine.
#[test]
fn a_listening_port_is_a_row_that_opens_in_the_window_s_browser() {
    let (_dir, mut app) = project();
    app.run(Command::ShowPorts);
    assert!(
        screen(&app).text().contains("No ports yet"),
        "{}",
        screen(&app).text()
    );
    assert!(
        screen(&app)
            .text()
            .contains("Start a dev server in a terminal"),
        "the empty list says the next step"
    );
    app.set_listeners(vec![dev_server(5173)]);
    let text = screen(&app).text();
    assert!(text.contains("PORTS · 1"), "the list has a heading: {text}");
    assert!(text.contains("5173"), "{text}");
    assert!(text.contains("node server.js"), "{text}");
    assert!(text.contains("Terminal"), "{text}");
    // Its address is the link, as VS Code's Ports view has it: no button says "Open in
    // browser", and what isn't forwarded has no stop square (#156).
    assert!(!text.contains("Open in browser"), "{text}");
    assert_eq!(stop_of(&app, "5173"), None, "not forwarded: {text}");
    press(&mut app, "localhost:5173");
    assert_eq!(
        app.take_outgoing(0).page_request,
        Some(("http://localhost:5173".to_string(), None))
    );
}

/// The quiet line under a row nothing listens behind starts where the row's address does, under
/// "localhost", not under the arrow before it, where it stood in line with nothing (the
/// ui-expert's review of 0.39, 175-ports-*).
#[test]
fn the_reason_under_a_port_starts_where_its_address_does() {
    let (_dir, mut app) = project();
    app.view.forwards = vec![(8080, 51002)];
    app.run(Command::ShowPorts);
    let (address, y) = find(&app, "localhost:51002");
    let grid = screen(&app);
    let reason = grid.row_text(y + 1);
    let at = reason.find("nothing listens").expect("its reason");
    let x = reason[..at].chars().count() as u16;
    assert_eq!(x, address, "{}", grid.text());
    // And with pictures, where the arrow and its spaces are not four cells wide: under the
    // letters of "localhost", where the review found it 27 px further right.
    app.set_measure(std::rc::Rc::new(
        cellix_render::FontMeasure::new(16, 50).with_type_row(36),
    ));
    let mut grid = cellix_render::Grid::new(app.size().0, app.size().1, app.background());
    app.draw(&mut grid);
    let unit = cellix_render::UNIT as f32;
    let text = |part: &str| {
        (grid.paint.iter())
            .find_map(|p| match p {
                cellix_render::Paint::Text { x, text, font, .. } if text.contains(part) => {
                    Some((*x as f32 / unit, *font, text.clone()))
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {part:?} painted"))
    };
    let (row_x, font, said) = text("localhost:51002");
    let before = said.split("localhost").next().unwrap_or_default();
    let address = row_x + cellix_render::Measure::width(&*app.view.measure, before, font);
    let (reason_x, _, _) = text("nothing listens");
    assert!(
        (reason_x - address).abs() < 0.07,
        "its reason starts at {reason_x} columns, its address at {address}"
    );
}

/// A forwarded port says where it's forwarded, and Stop forwarding asks the window that
/// forwards it to cancel; a forward of a port nothing listens on any more stays to be stopped.
#[test]
fn a_forwarded_port_shows_where_and_can_be_stopped() {
    let (_dir, mut app) = project();
    app.set_listeners(vec![dev_server(5173)]);
    app.view.forwards = vec![(5173, 51001), (8080, 51002)];
    app.run(Command::ShowPorts);
    let text = screen(&app).text();
    assert!(text.contains("localhost:51001"), "{text}");
    assert!(text.contains("nothing listens on 8080 yet"), "{text}");
    // Stop is a quiet stop square at the row's end, one on each forwarded row, and says no words.
    assert!(
        stop_of(&app, "5173").is_some() && stop_of(&app, "8080").is_some(),
        "{text}"
    );
    assert!(!text.contains("Stop forwarding"), "{text}");
    // The row of 8080 is the second. Its reason stands on a quiet line of its own under it, so
    // it is seen beside the dimmed Open at any width (the tour's finding P1); a port that
    // something listens on takes no second line.
    let (x, y) = find(&app, "8080");
    let grid = screen(&app);
    assert!(
        !grid.row_text(y).contains("nothing listens"),
        "{}",
        grid.row_text(y)
    );
    assert!(
        grid.row_text(y + 1).contains("nothing listens on 8080 yet"),
        "{}",
        grid.text()
    );
    let (_, up) = find(&app, "5173");
    assert!(
        !grid.row_text(up + 1).contains("nothing listens"),
        "a port with a listener has no second line"
    );
    let (_, buttons) = app.port_buttons_at(y).expect("buttons");
    let stop = buttons
        .0
        .iter()
        .find(|(action, _)| *action == cellix_components::ports::PortAction::Stop)
        .map(|(_, chip)| *chip)
        .expect("a stop button");
    assert!(x < stop.x);
    // Open on a port nothing listens on does nothing: it would open a page that isn't there.
    let open = buttons
        .0
        .iter()
        .find(|(action, _)| *action == cellix_components::ports::PortAction::Open)
        .map(|(_, chip)| *chip)
        .expect("an open button");
    app.handle(mouse(MouseKind::Left, open.x + 1, y));
    assert!(app.take_outgoing(0).page_request.is_none());
    // Nor does a window that draws the list itself get past it: Open on the dead port, or Stop
    // on a port this window doesn't forward, is nothing.
    app.port_act(8080, cellix_components::ports::PortAction::Open);
    assert!(app.take_outgoing(0).page_request.is_none());
    app.port_act(5173, cellix_components::ports::PortAction::Stop);
    assert_eq!(
        app.take_outgoing(0).stop_forward,
        Some(5173),
        "5173 is forwarded"
    );
    app.port_act(3000, cellix_components::ports::PortAction::Stop);
    assert!(app.take_outgoing(0).stop_forward.is_none(), "no such row");
    app.handle(mouse(MouseKind::Move, stop.x + 1, y));
    app.handle(mouse(MouseKind::Left, stop.x + 1, y));
    assert_eq!(app.take_outgoing(0).stop_forward, Some(8080));
    assert!(app.take_outgoing(0).stop_forward.is_none());
}

/// A narrow pane keeps the address and the stop square where the whole row doesn't fit, and a
/// narrower one cuts the program and then "localhost:", never the port.
#[test]
fn a_narrow_pane_keeps_the_address_and_the_stop_and_cuts_what_listens_first() {
    let (_dir, mut app) = project();
    app.dock.width = Some(46);
    app.set_listeners(vec![dev_server(5173)]);
    app.view.forwards = vec![(5173, 51001)];
    app.run(Command::ShowPorts);
    let text = screen(&app).text();
    assert!(text.contains("localhost:51001"), "{text}");
    assert!(!text.contains("Open in browser"), "{text}");
    let (x, y) = stop_of(&app, "5173").expect("the stop square");
    app.handle(mouse(MouseKind::Move, x, y));
    app.handle(mouse(MouseKind::Left, x, y));
    assert_eq!(app.take_outgoing(0).stop_forward, Some(5173));

    app.dock.width = Some(26);
    app.handle(mouse(MouseKind::Move, 0, 0));
    let text = screen(&app).text();
    assert!(text.contains("5173"), "{text}");
    // A port is never cut: the program goes first, then "localhost:", never a digit.
    assert!(text.contains("51001"), "{text}");
    assert!(!text.contains("5100…"), "{text}");
    assert!(
        stop_of(&app, "5173").is_some(),
        "the stop square keeps its place at any width: {text}"
    );
}

/// A real program in a tab: its port is found by the app's own look, with the command that
/// holds it.
#[test]
fn a_port_a_real_program_listens_on_is_found() {
    let (_dir, mut app) = project();
    let port = {
        let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        socket.local_addr().unwrap().port()
    };
    let serve = format!(
        "python3 -c 'import socket,time; s=socket.socket(); s.bind((\"127.0.0.1\",{port})); \
         s.listen(); time.sleep(120)' & wait"
    );
    app.start_stand_in("Terminal", &serve);
    app.run(Command::ShowPorts);
    let deadline = Instant::now() + Duration::from_secs(40);
    while !screen(&app).text().contains(&port.to_string()) {
        assert!(
            Instant::now() < deadline,
            "never found {port}\n{}",
            screen(&app).text()
        );
        app.poll();
        std::thread::sleep(Duration::from_millis(100));
    }
    let text = screen(&app).text();
    // "Python" where it's a framework's, as Homebrew's and GitHub's Macs' are.
    assert!(text.to_lowercase().contains("python"), "{text}");
}

/// The stop square says no words on the row, so the pointer over it says what it does: Stop
/// forwarding, in a tip, as the pane's other icons do. Anywhere else on the row, no such tip.
#[test]
fn the_stop_square_says_stop_forwarding_under_the_pointer() {
    let (_dir, mut app) = project();
    app.set_listeners(vec![dev_server(5173), dev_server(8080)]);
    app.view.forwards = vec![(5173, 51001), (8080, 51002)];
    app.run(Command::ShowPorts);
    let (x, y) = stop_of(&app, "5173").expect("a stop square on 5173's row");
    let (next_x, next_y) = stop_of(&app, "8080").expect("a stop square on 8080's row");
    assert!(next_y > y);
    let (number, _) = find(&app, "5173");
    app.handle(mouse(MouseKind::Move, number, y));
    let text = screen(&app).text();
    assert!(!text.contains("Stop forwarding"), "{text}");
    app.handle(mouse(MouseKind::Move, x, y));
    let grid = screen(&app);
    assert!(grid.text().contains("Stop forwarding"), "{}", grid.text());
    // Under its row, as the pane's tips stand, and ending before the squares' column, so it
    // hides no other row's square (the ui-expert's review of #156).
    assert!(
        !grid.row_text(y).contains("Stop forwarding"),
        "{}",
        grid.text()
    );
    let under = grid.row_text(y + 1);
    let tip = under
        .find("Stop forwarding")
        .unwrap_or_else(|| panic!("the tip under the square:\n{}", grid.text()));
    let end = under[..tip].chars().count() + "Stop forwarding".len();
    assert!(end < usize::from(x), "{under}");
    let next = grid.row_text(next_y);
    assert_eq!(
        next.chars().nth(usize::from(next_x)),
        Some('\u{25a0}'),
        "8080's square stays in view:\n{}",
        grid.text()
    );
}

/// A tip that clears the next stop square can still cover the last digits
/// of the next forward. A narrow tab has room for it by the heading.
#[test]
fn the_stop_hint_leaves_the_next_forwarded_address_readable() {
    let (_dir, mut app) = project();
    app.dock.width = Some(40);
    app.set_listeners(vec![dev_server(5173)]);
    app.view.forwards = vec![(5173, 51173), (8080, 51080)];
    app.run(Command::ShowPorts);
    let (x, y) = stop_of(&app, "5173").unwrap();
    let (_, below) = find(&app, "localhost:51080");
    app.handle(mouse(MouseKind::Move, x, y));
    let grid = screen(&app);
    assert!(grid.text().contains("Stop forwarding"));
    assert!(
        grid.row_text(below).contains("localhost:51080"),
        "{}",
        grid.text()
    );
    assert!(grid.row_text(y).contains("localhost:51173"));
}
