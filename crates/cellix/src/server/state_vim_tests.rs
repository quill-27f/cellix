//! A file in a state window with the built-in Vim keymap, through the real connection.

use super::state_harness::*;
use super::*;
use cellix_wire::state::VIM_SINCE;

fn vim(client: &mut StateClient, on: bool) {
    client.send(&ClientMsg::Command(WireCommand::Keyboard(
        cellix_wire::Keyboard {
            keybindings: Default::default(),
            keymap: on.then(|| "vim".into()),
            vscode_imported: None,
            vscode_found: false,
            mac: false,
        },
    )));
}

#[test]
fn the_vim_setting_follows_its_view_while_the_file_is_open() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (100, 30));
    let mut b = StateClient::attach(&mut core, (100, 30));
    let mut old = StateClient::attach_at(&mut core, (100, 30), VIM_SINCE - 1);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(!a.state.replica.shell.vim);
    vim(&mut a, true);
    vim(&mut old, true);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(a.state.replica.shell.vim);
    assert!(!b.state.replica.shell.vim && !old.state.replica.shell.vim);
    vim(&mut a, false);
    vim(&mut b, true);
    settle(&mut core, &mut [&mut a, &mut b, &mut old]);
    assert!(!a.state.replica.shell.vim && b.state.replica.shell.vim);
    assert!(!old.state.replica.shell.vim);
}
