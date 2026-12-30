//! Frame tests inspect the App page, hits and overlay. Drive the corresponding
//! state window through its rendered controls and check the window's own form.
use super::*;

pub(super) fn page(app: &App) -> crate::compass_view::Page {
    app.route
        .window(|w| w.compass.page.clone())
        .flatten()
        .expect("Compass page")
}

fn tracked(size: (u16, u16)) -> (TempDir, Workspaces) {
    let dir = project();
    agent_note(dir.path(), "Sync goes over HTTP");
    let mut spaces = window(dir.path(), size);
    spaces.app_mut().route.set(true);
    spaces.app_mut().run(Command::CompassTrack);
    window_until(&mut spaces, "read the project", |t| {
        t.contains("1 needs you")
    });
    (dir, spaces)
}

#[test]
fn state_compass_opens_the_notification_in_its_workspace() {
    let (_dir, mut spaces) = tracked((170, 50));
    let grid = window_screen(&spaces);
    let y = spaces.app().size().1 - 1;
    let (at, _) = place(&grid, "◬", true);
    assert_eq!(
        spaces.app().route.window(|w| w.foot_at(at, y)),
        Some(Some(cellix_components::state::window::FootItem::Bell)),
        "{}",
        grid.row_text(y)
    );
    press(&mut spaces, (at, y));
    assert_eq!(
        spaces.layer.as_ref().map(|l| l.tab),
        Some(Tab::Notifications)
    );
    let grid = window_until(&mut spaces, "showed the notification", |t| {
        t.contains("claude noted, for your yes")
    });
    press(
        &mut spaces,
        place(&grid, "claude noted, for your yes", false),
    );
    assert!(spaces.layer.is_none());
    window_until(&mut spaces, "opened its Brief", |t| {
        t.contains("Project brief")
    });
    assert!(page(spaces.app()).project.is_some());
}
