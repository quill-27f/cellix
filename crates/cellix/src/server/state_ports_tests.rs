//! Ports in a state window: the workspace supplies the listeners, each
//! window supplies its own forwards and owns its own choice of side tab.
use super::state_harness::*;
use super::*;
use cellix_components::ports::Listener;
use cellix_wire::Forward;

pub(super) fn toggle(client: &mut StateClient) {
    client.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    client.typed("Show Ports");
    assert!(
        client.grid.text().contains("View: Show Ports"),
        "{}",
        client.grid.text()
    );
    client.key(Key::Enter, false);
}

fn forward(client: &mut StateClient, remote: u16, local: u16) {
    client.send(&ClientMsg::Forwards(vec![Forward { remote, local }]));
}

fn listener(port: u16) -> Listener {
    Listener {
        port,
        tab: "dev".into(),
        command: "serve".into(),
    }
}

#[test]
fn ports_shows_only_this_windows_forwards_and_stops_only_the_row_it_saw() {
    let (_dir, mut core) = two_files();
    core.app_mut().set_listeners(vec![listener(5173)]);
    let mut a = StateClient::attach(&mut core, (160, 42));
    let mut b = StateClient::attach(&mut core, (160, 42));
    forward(&mut a, 5173, 51173);
    forward(&mut b, 5173, 51174);
    settle(&mut core, &mut [&mut a, &mut b]);
    toggle(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(
        a.grid.text().contains("localhost:51173"),
        "{}",
        a.grid.text()
    );
    assert!(!b.grid.text().contains("PORTS"));
    toggle(&mut b);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(b.grid.text().contains("localhost:51174"));
    // The address changed after A drew its stop square and before its click.
    forward(&mut a, 5173, 51175);
    press_word(&mut a, "■");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("localhost:51175"));
    assert!(
        !a.said
            .iter()
            .any(|m| matches!(m, ServerMsg::StopForward(_)))
    );
    press_word(&mut a, "■");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(
        a.said
            .iter()
            .filter(|m| matches!(m, ServerMsg::StopForward(5173)))
            .count(),
        1
    );
    assert!(
        !b.said
            .iter()
            .any(|m| matches!(m, ServerMsg::StopForward(_)))
    );
    toggle(&mut a);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(!a.grid.text().contains("PORTS"));
    assert!(b.grid.text().contains("localhost:51174"));
}

#[test]
fn ports_opens_a_live_workspace_address_only_in_the_requesting_desktop() {
    use cellix_wire::state::{Action, PORTS_SINCE, SHELL};
    let (_dir, mut core) = two_files();
    core.app_mut().set_listeners(vec![listener(5173)]);
    let size = (160, 38);
    let mut old = StateClient::attach_at(&mut core, size, PORTS_SINCE - 1);
    let (server, mut desktop) = cellix_wire::Pipe::pair();
    let mut msg = hello(cellix_wire::MINOR, cellix_wire::state::VERSION, size);
    let ClientMsg::Hello(greeting) = &mut msg else {
        unreachable!()
    };
    greeting.client = ClientKind::Desktop;
    greeting.caps.browser = true;
    desktop.send(&msg).unwrap();
    core.connect(server).unwrap();
    let mut client = StateClient::over(desktop, size);
    settle(&mut core, &mut [&mut old, &mut client]);
    // The hello above tells the server the client is old. Also model an
    // older server in the client before checking its command list.
    old.state.replica.minor = PORTS_SINCE - 1;
    assert!(
        old.state
            .window
            .command(
                &mut old.state.replica,
                cellix_input::Command::ShowPorts,
                &cellix_render::CellMeasure
            )
            .is_none()
    );
    let out = old
        .state
        .window
        .act_on(&old.state.replica, SHELL, Action::WatchPorts(true));
    old.out(out);
    client.send(&ClientMsg::Forwards(vec![
        Forward {
            remote: 5173,
            local: 51173,
        },
        Forward {
            remote: 8080,
            local: 51080,
        },
    ]));
    toggle(&mut client);
    settle(&mut core, &mut [&mut old, &mut client]);
    assert!(old.state.replica.shell.ports.is_none());
    assert!(
        old.replies
            .iter()
            .any(|r| r.outcome == cellix_wire::state::Outcome::Rejected)
    );
    assert!(client.grid.text().contains("nothing listens on 8080 yet"));
    press_word(&mut client, "localhost:51080");
    settle(&mut core, &mut [&mut old, &mut client]);
    assert!(
        !client
            .said
            .iter()
            .any(|m| matches!(m, ServerMsg::Browser { .. }))
    );
    press_word(&mut client, "localhost:51173");
    settle(&mut core, &mut [&mut old, &mut client]);
    // The local address is the client's. The browser request names the workspace port.
    assert!(
        client
            .said
            .iter()
            .any(|m| matches!(m,ServerMsg::Browser{url,..} if url=="http://localhost:5173"))
    );
    assert!(
        !old.said
            .iter()
            .any(|m| matches!(m, ServerMsg::Browser { .. }))
    );
}

#[test]
fn compact_ports_scrolls_without_typing_in_the_file_and_escape_returns_to_it() {
    let (_dir, mut core) = two_files();
    core.app_mut()
        .set_listeners((2800..2820).map(listener).collect());
    let mut client = StateClient::attach(&mut core, (60, 12));
    settle(&mut core, &mut [&mut client]);
    toggle(&mut client);
    settle(&mut core, &mut [&mut client]);
    assert!(
        client.grid.text().contains("localhost:2800"),
        "{}",
        client.grid.text()
    );
    assert!(!client.grid.text().contains("2819"));
    client.typed("hidden");
    let out = client
        .state
        .paste("sent nowhere", &cellix_render::CellMeasure);
    client.out(out);
    for _ in 0..3 {
        client.key(Key::PageDown, false);
    }
    settle(&mut core, &mut [&mut client]);
    assert!(client.grid.text().contains("localhost:2819"));
    client.key(Key::Esc, false);
    settle(&mut core, &mut [&mut client]);
    assert!(!client.grid.text().contains("PORTS"));
    assert!(client.grid.text().contains("one"));
    assert_eq!(buffer_text(&core, "notes.txt"), "one\ntwo\nthree\n");
    assert!(client.state.replica.shell.ports.is_none());
}
