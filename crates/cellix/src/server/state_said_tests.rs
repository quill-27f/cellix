//! What the workspace says by itself, in a state window's status bar.
use super::state_harness::*;

#[test]
fn a_state_window_says_what_the_workspace_says_by_itself() {
    let (dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    std::fs::write(dir.path().join("notes.txt"), "written by an agent\n").unwrap();
    // Every window has the file's new words, and says why they changed.
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| {
            let text = c.grid.text();
            text.contains("written by an agent") && text.contains("Reloaded notes.txt")
        })
    });
}
