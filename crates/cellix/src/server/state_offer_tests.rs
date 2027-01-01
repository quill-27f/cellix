//! The corner's offer to install a language's support, in a state window.
use super::state_harness::*;

#[test]
fn a_state_window_offers_a_languages_support_and_takes_the_answer() {
    let (_dir, mut core) = core_with(&[("Main.java", "class Main {}\n"), ("notes.txt", "one\n")]);
    let mut a = StateClient::attach(&mut core, (120, 30));
    let mut b = StateClient::attach(&mut core, (120, 30));
    settle(&mut core, &mut [&mut a, &mut b]);
    (core.app_mut()).offer_for_test("Java", "echo no room on the disk >&2; exit 1");
    a.press_tab("Main.java");
    b.press_tab("notes.txt");
    let title = "Install Java support?";
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains(title)
    });
    // Only over the file it's for.
    assert!(!b.grid.text().contains(title), "{}", b.grid.text());
    // An install that fails says why on the card, in every window that has the file in front.
    press_word(&mut a, "[Install]");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[0].grid.text().contains("Couldn't install Java support")
    });
    b.press_tab("Main.java");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c[1].grid.text().contains("Couldn't install Java support")
    });
    // Put off in one, it's gone from both.
    press_word(&mut b, "Not Now");
    settle_until(&mut core, &mut [&mut a, &mut b], |c| {
        c.iter().all(|c| !c.grid.text().contains("Java support"))
    });
}
