//! The layer's Machine tab (#381), driven as a person would, with made-up readings of a made-up
//! machine: read off the drawn grid of the whole window.

use std::path::PathBuf;
use std::time::Duration;

use cellix_input::{Command, Event, Key, KeyEvent, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;

use super::{Starter, Workspace, Workspaces};
use crate::above::Tab;
use crate::app::App;
use crate::machine::{
    Busy, Ends, Held, Job, Load, Machine, MemoryIs, ProcId, Stop, Why, Workspace as Of,
};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

fn gib(size: f64) -> u64 {
    (size * GIB) as u64
}

/// A load of `memory` GB and `cpu` percent of ten cores.
fn load(memory: f64, cpu: f64) -> Load {
    Load {
        cpu: Some(cpu / 10.0),
        memory: Some(gib(memory)),
        resident: None,
        unknown: 0,
        cpu_unknown: 0,
    }
}

fn job(pid: u32, words: &str, since: u64, memory: f64, cpu: f64) -> Job {
    Job {
        id: ProcId { pid, started: 1 },
        words: words.to_string(),
        since: Duration::from_secs(since),
        load: load(memory, cpu),
        stops: true,
        stop: Some(Stop::Ends(ends(&["zsh", "cargo"]))),
    }
}

fn ends(names: &[&str]) -> Ends {
    Ends {
        offer: 7,
        names: names.iter().map(|name| name.to_string()).collect(),
        compilers_of: Vec::new(),
        processes: names.len(),
    }
}

fn agent(name: &str, kind: &str, memory: f64, cpu: f64, jobs: Vec<Job>) -> Held {
    Held {
        socket: PathBuf::from(format!("/made-up/{name}.sock")),
        name: name.to_string(),
        kind: kind.to_string(),
        load: load(memory, cpu),
        jobs,
    }
}

fn place(name: &str, memory: f64, cpu: f64, sessions: Vec<Held>) -> Of {
    Of {
        folder: PathBuf::from("/made-up").join(name),
        load: load(memory, cpu),
        sessions,
        own: Load::default(),
        folder_other: Load::default(),
        ..Of::default()
    }
}

/// A machine of 32 GB and ten cores that's running short, `harbor`'s test holding the most.
pub(crate) fn short() -> Busy {
    let test = job(10, "cargo test", 240, 6.1, 31.0);
    let server = job(11, "language server", 7200, 1.1, 0.0);
    let harbor = place(
        "harbor",
        11.2,
        41.0,
        vec![
            agent("Claude 1", "claude", 7.6, 33.0, vec![test, server]),
            agent("Codex 1", "codex", 2.4, 8.0, Vec::new()),
        ],
    );
    Busy {
        machine: Machine {
            cores: 10,
            cpu: Some(6.4),
            load1: Some(7.1),
            memory_total: Some(gib(32.0)),
            memory_free: Some(gib(4.5)),
            swap_used: Some(gib(3.2)),
            disk_free: Some(gib(44.0)),
            mac_ram: None,
            short: true,
        },
        workspaces: vec![
            place("kite", 2.1, 3.0, Vec::new()),
            harbor,
            place("lantern", 6.4, 14.0, Vec::new()),
        ],
        elsewhere: load(6.9, 6.0),
        ..Busy::default()
    }
}

/// The same machine with nothing heavy on it.
fn calm() -> Busy {
    let mut busy = short();
    busy.machine.short = false;
    busy.machine.cpu = Some(0.9);
    busy.machine.memory_free = Some(gib(21.0));
    busy.workspaces = vec![
        place(
            "harbor",
            3.1,
            5.0,
            vec![agent("Claude 9", "claude", 1.6, 4.0, Vec::new())],
        ),
        place("lantern", 1.8, 2.0, Vec::new()),
    ];
    busy
}

fn window(width: u16) -> (tempfile::TempDir, Workspaces) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("harbor");
    std::fs::create_dir(&root).unwrap();
    let start: Starter = Box::new(|root, size| Workspace {
        space: App::new(root, size).into(),
        server: None,
    });
    let mut spaces = Workspaces::new((width, 44), "dev-box".to_string(), start);
    spaces.open(root);
    spaces.handle(Event::Resize(width, 44));
    spaces.app_mut().run(Command::ShowMachine);
    spaces.poll();
    (dir, spaces)
}

fn screen(spaces: &Workspaces) -> Grid {
    let (width, height) = spaces.size();
    let mut grid = Grid::new(width, height, spaces.space().background());
    spaces.draw(&mut grid);
    spaces.written();
    grid
}

/// The row of the list whose name is `name`, by its line on screen.
fn row(spaces: &Workspaces, name: &str) -> u16 {
    let grid = screen(spaces);
    let heading = (0..grid.height())
        .find(|y| grid.row_text(*y).trim_start().starts_with("Workspaces  "))
        .unwrap_or_else(|| panic!("no list in\n{}", grid.text()));
    (heading + 1..grid.height())
        .find(|y| grid.row_text(*y).contains(name))
        .unwrap_or_else(|| panic!("no row {name} in\n{}", grid.text()))
}

fn mouse(spaces: &mut Workspaces, kind: MouseKind, (x, y): (u16, u16)) {
    spaces.handle(Event::Mouse(MouseEvent {
        kind,
        x,
        y,
        fine_x: f32::from(x) + 0.5,
        fine_y: f32::from(y) + 0.5,
        mods: Mods::default(),
    }));
}

fn press(spaces: &mut Workspaces, at: (u16, u16)) {
    mouse(spaces, MouseKind::Left, at);
    mouse(spaces, MouseKind::Up, at);
}

fn key(spaces: &mut Workspaces, key: Key) {
    spaces.handle(Event::Key(KeyEvent {
        key,
        mods: Mods::default(),
    }));
}

/// How long what a test waits for may take on a busy machine.
const LONG: Duration = Duration::from_secs(20);

/// Has `spaces` read what the test sends, told of each time it's asked. One that isn't sent hangs,
/// for longer than any test waits, and not for ever.
fn fed(
    spaces: &mut Workspaces,
) -> (
    std::sync::mpsc::Receiver<bool>,
    std::sync::mpsc::Sender<Busy>,
) {
    let (note, noted) = std::sync::mpsc::channel();
    let (go, wait) = std::sync::mpsc::channel();
    spaces.watch = Some(crate::machine::Watch::by(move |first| {
        let _ = note.send(first);
        wait.recv_timeout(LONG * 3).unwrap_or_default()
    }));
    (noted, go)
}

/// Whether Machine has numbers to show.
fn has_numbers(spaces: &Workspaces) -> bool {
    let layer = spaces.layer.as_ref();
    layer.is_some_and(|layer| layer.machine_page.busy().is_some())
}

/// Machine is read as it comes up and not before, and a reading that hangs holds up nothing: the
/// window draws, the page can be shut, and the window can go.
#[test]
fn a_reading_that_hangs_holds_up_no_drawing_and_no_closing() {
    use std::time::Instant;

    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    assert!(spaces.layer.is_none());
    let (noted, go) = fed(&mut spaces);
    // As the window's loop does, and never for as long as the reading hangs.
    let polled = |spaces: &mut Workspaces| {
        let began = Instant::now();
        for _ in 0..50 {
            spaces.poll();
            screen(spaces);
        }
        assert!(began.elapsed() < LONG, "{:?}", began.elapsed());
    };
    polled(&mut spaces);
    let soon = Duration::from_millis(200);
    assert!(noted.recv_timeout(soon).is_err(), "read with no page up");

    // One turn of the loop opens it and asks.
    spaces.app_mut().run(Command::ShowMachine);
    spaces.poll();
    assert_eq!(spaces.layer.as_ref().map(|l| l.tab), Some(Tab::Machine));
    assert_eq!(noted.recv_timeout(LONG), Ok(true));
    polled(&mut spaces);
    assert!(!has_numbers(&spaces));
    go.send(short()).unwrap();
    let began = Instant::now();
    while !has_numbers(&spaces) {
        assert!(began.elapsed() < LONG, "{}", screen(&spaces).text());
        std::thread::sleep(Duration::from_millis(5));
        spaces.poll();
    }
    // The next hangs too, and the page is shut meanwhile.
    while noted.try_recv() != Ok(false) {
        assert!(began.elapsed() < LONG, "no second reading");
        std::thread::sleep(Duration::from_millis(5));
        spaces.poll();
    }
    key(&mut spaces, Key::Esc);
    polled(&mut spaces);
    assert!(spaces.layer.is_none());
    let left = Instant::now();
    drop(spaces);
    assert!(left.elapsed() < LONG, "{:?}", left.elapsed());
}

/// Numbers that nothing renews go after six seconds, with their rows and the question on one, and
/// the page says it can't be read. The next reading puts it right.
#[test]
fn numbers_nobody_renews_go_and_the_page_says_why() {
    use std::time::Instant;

    let (_dir, mut spaces) = window(170);
    let (noted, go) = fed(&mut spaces);
    let start = Instant::now();
    let shown = |spaces: &mut Workspaces, at: Instant| {
        let began = Instant::now();
        while !has_numbers(spaces) {
            assert!(began.elapsed() < LONG, "{}", screen(spaces).text());
            std::thread::sleep(Duration::from_millis(5));
            spaces.poll_watch(at);
        }
    };
    spaces.poll_watch(start);
    go.send(short()).unwrap();
    shown(&mut spaces, start);
    assert!(screen(&spaces).text().contains("lantern"));
    assert_eq!(noted.recv_timeout(LONG), Ok(true));

    let second = Duration::from_secs(1);
    spaces.poll_watch(start + second * 2);
    assert_eq!(noted.recv_timeout(LONG), Ok(false));
    spaces.poll_watch(start + second * 4);
    assert!(has_numbers(&spaces), "a slow one");
    assert!(spaces.poll_watch(start + second * 6), "drawn again");
    assert!(!has_numbers(&spaces));
    let text = screen(&spaces).text();
    assert!(
        text.contains("Nothing has been read for 6 seconds"),
        "{text}"
    );
    for old in ["lantern", "cargo test", "Looking at this machine"] {
        assert!(!text.contains(old), "{old} in\n{text}");
    }
    assert!(!spaces.poll_watch(start + second * 7));

    go.send(short()).unwrap();
    shown(&mut spaces, start + second * 8);
    let text = screen(&spaces).text();
    assert!(text.contains("lantern"), "{text}");
    assert!(!text.contains("Nothing has been read"), "{text}");
}

/// Right and Left between two turns of the loop leave Machine and open it again: what hung before
/// doesn't leave it looking for ever, what was asked for before isn't shown as new, and it stands at
/// its top.
#[test]
fn machine_left_and_opened_in_one_turn_starts_anew() {
    use std::time::Instant;

    let (_dir, mut spaces) = window(170);
    let away_and_back = |spaces: &mut Workspaces| {
        spaces.layer.as_mut().unwrap().tops[Tab::Machine.index()] = 9;
        key(spaces, Key::Right);
        assert_ne!(spaces.layer.as_ref().unwrap().tab, Tab::Machine);
        key(spaces, Key::Left);
        let layer = spaces.layer.as_ref().unwrap();
        assert_eq!((layer.tab, layer.top()), (Tab::Machine, 0));
    };
    let failed = |spaces: &Workspaces| {
        let layer = spaces.layer.as_ref().unwrap();
        layer.machine_page.failed().is_some()
    };
    let (_noted, _go) = fed(&mut spaces);
    let (start, second) = (Instant::now(), Duration::from_secs(1));
    spaces.poll_watch(start);
    spaces.poll_watch(start + second * 6);
    assert!(failed(&spaces));
    away_and_back(&mut spaces);
    spaces.poll_watch(start + second * 7);
    assert!(!failed(&spaces), "it's asked again");
    spaces.poll_watch(start + second * 13);
    assert!(failed(&spaces), "{}", screen(&spaces).text());

    // One done before the switch and not yet taken.
    let now = Instant::now();
    let held = crate::machine::Watch::holding(short(), now, spaces.openings);
    spaces.watch = Some(held);
    away_and_back(&mut spaces);
    spaces.poll_watch(now);
    assert!(!has_numbers(&spaces), "{}", screen(&spaces).text());
    // Shut and opened is an opening of its own too.
    let held = crate::machine::Watch::holding(short(), now, spaces.openings);
    spaces.watch = Some(held);
    key(&mut spaces, Key::Esc);
    spaces.show_tab(Tab::Machine);
    spaces.poll_watch(now);
    assert!(!has_numbers(&spaces), "{}", screen(&spaces).text());
}

/// The last workspace can go in the turn that brings a reading, or that none can be had: there's
/// nothing left to draw Machine over.
#[test]
fn a_reading_that_comes_as_the_last_workspace_goes_is_let_go() {
    use crate::machine::Watch;

    for reads in [true, false] {
        let (_dir, mut spaces) = window(170);
        spaces.watch = Some(if reads {
            Watch::holding(short(), std::time::Instant::now(), spaces.openings)
        } else {
            Watch::without_a_thread()
        });
        spaces.app_mut().quit = true;
        spaces.poll();
        assert!(spaces.list.is_empty() && spaces.quit, "reads {reads}");
    }
}

/// Machine only looks: what Workspaces' cards are of, which asks every project's folder and can put
/// sessions aside, is read as another tab comes up and while that's there. Till then the tab says no
/// number of them.
#[test]
fn the_machine_tab_never_reads_the_workspaces_cards() {
    let reads = || super::CARD_READS.with(std::cell::Cell::get);
    let before = reads();
    let (_dir, mut spaces) = window(170);
    // As when the last look is long ago.
    let polled = |spaces: &mut Workspaces| {
        spaces.layer.as_mut().unwrap().read_at = None;
        spaces.poll();
    };
    polled(&mut spaces);
    spaces.machine_read(short());
    polled(&mut spaces);
    assert_eq!(reads(), before, "on Machine");
    let tabs = |spaces: &Workspaces| screen(spaces).row_text(0);
    assert!(!tabs(&spaces).contains("Workspaces 1"), "{}", tabs(&spaces));
    spaces.layer.as_mut().unwrap().machine_page.by_cpu = true;
    spaces.show_tab(Tab::Workspaces);
    assert_eq!(reads(), before + 1, "as Workspaces comes up");
    assert!(tabs(&spaces).contains("Workspaces 1"), "{}", tabs(&spaces));
    polled(&mut spaces);
    assert_eq!(reads(), before + 2, "while it's there");
    spaces.show_tab(Tab::Machine);
    polled(&mut spaces);
    assert_eq!(reads(), before + 2, "back on Machine");
    // What it said before isn't how it is now. The order picked stays.
    assert!(!has_numbers(&spaces), "{}", screen(&spaces).text());
    assert!(spaces.layer.as_ref().unwrap().machine_page.by_cpu);
}

#[test]
fn the_machine_tab_says_what_is_short_and_who_holds_it() {
    let (_dir, mut spaces) = window(170);
    assert_eq!(spaces.layer.as_ref().map(|l| l.tab), Some(Tab::Machine));
    let text = screen(&spaces).text();
    assert!(text.contains("Looking at this machine"), "{text}");

    spaces.machine_read(short());
    let text = screen(&spaces).text();
    for words in [
        "dev-box · 32 GB · 10 cores",
        "Memory is running short: 4.5 GB free of 32 GB",
        "The most is held by cargo test in harbor: 6.1 GB",
        "Memory, by who holds it",
        "Everything else",
        "6.9 GB",
        "Free",
        "Swap 3.2 GB",
        "Disk 44 GB free",
        "Load 7.1 on 10 cores",
        "Claude 1",
        "cargo test",
        "· 4 min",
        "Codex 1",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // The largest first; the one holding the largest job is open, the others shut.
    let (harbor, lantern, kite) = (
        row(&spaces, "harbor"),
        row(&spaces, "lantern"),
        row(&spaces, "kite"),
    );
    assert!(
        harbor < lantern && lantern < kite,
        "{harbor} {lantern} {kite}"
    );
    let server = row(&spaces, "language server");
    assert!(harbor < server && server < lantern, "{harbor} {server}");
}

#[test]
fn a_calm_machine_says_nothing_heavy_runs_and_opens_nothing() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(calm());
    let text = screen(&spaces).text();
    assert!(
        text.contains("Nothing heavy is running. 21 GB free of 32 GB."),
        "{text}"
    );
    assert!(!text.contains("The most is held"), "{text}");
    assert!(text.contains("harbor"), "{text}");
    // Shut, its agent is named in the picture and has no row.
    assert_eq!(
        row(&spaces, "lantern"),
        row(&spaces, "harbor") + 1,
        "{text}"
    );
}

#[test]
fn rows_hold_their_order_under_the_pointer_and_while_one_is_picked() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    // Kite grows past lantern.
    let mut grown = short();
    grown.workspaces[0].load = load(9.0, 3.0);

    let at = row(&spaces, "lantern");
    mouse(&mut spaces, MouseKind::Move, (10, at));
    spaces.machine_read(grown.clone());
    assert_eq!(row(&spaces, "lantern"), at, "under the pointer");
    assert!(row(&spaces, "kite") > at);
    assert!(
        screen(&spaces).text().contains("9.0 GB"),
        "its number is new"
    );

    mouse(&mut spaces, MouseKind::Move, (10, 3));
    spaces.machine_read(grown.clone());
    assert!(
        row(&spaces, "kite") < row(&spaces, "lantern"),
        "off the list"
    );

    // A row picked by the keyboard holds it too, until Escape lets it go.
    key(&mut spaces, Key::Down);
    spaces.machine_read(short());
    assert!(row(&spaces, "kite") < row(&spaces, "lantern"), "picked");
    key(&mut spaces, Key::Esc);
    assert!(
        spaces.layer.is_some(),
        "the first Escape only lets the row go"
    );
    spaces.machine_read(short());
    assert!(row(&spaces, "lantern") < row(&spaces, "kite"));
    key(&mut spaces, Key::Esc);
    assert!(spaces.layer.is_none());
}

#[test]
fn the_keyboard_walks_the_list_and_opens_a_workspace_and_orders_by_cores() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    // Kite busiest by cores, smallest by memory.
    busy.workspaces[0].load = load(2.1, 80.0);
    spaces.machine_read(busy);
    assert!(row(&spaces, "harbor") < row(&spaces, "kite"));

    // Harbor is the first row, open: Enter shuts it and Enter opens it.
    key(&mut spaces, Key::Down);
    key(&mut spaces, Key::Enter);
    assert!(!screen(&spaces).text().contains("language server"));
    key(&mut spaces, Key::Enter);
    assert!(screen(&spaces).text().contains("language server"));

    key(&mut spaces, Key::Char('c'));
    let text = screen(&spaces).text();
    assert!(text.contains("CPU, by who is using it"), "{text}");
    assert!(text.contains("Idle"), "{text}");
    assert!(row(&spaces, "kite") < row(&spaces, "harbor"), "{text}");
    key(&mut spaces, Key::Char('m'));
    assert!(row(&spaces, "harbor") < row(&spaces, "kite"));
}

#[test]
fn a_press_on_an_area_picks_its_row() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let grid = screen(&spaces);
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            let at = line.find("lantern")?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap();
    assert!(y < row(&spaces, "lantern"), "its area, above the list");
    press(&mut spaces, (x + 1, y));
    let picked = spaces.layer.as_ref().unwrap().machine_page.picked.clone();
    assert_eq!(
        picked,
        Some(crate::above::machine_page::Key::Place(PathBuf::from(
            "/made-up/lantern"
        )))
    );
}

#[test]
fn what_the_system_does_not_say_is_never_nothing() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    busy.machine.swap_used = None;
    busy.workspaces[0].load = Load {
        cpu: None,
        memory: None,
        resident: None,
        unknown: 3,
        cpu_unknown: 3,
    };
    busy.workspaces[2].load.unknown = 1;
    spaces.machine_read(busy.clone());
    spaces.machine_read(busy);
    let grid = screen(&spaces);
    let kite = grid.row_text(row(&spaces, "kite"));
    assert_eq!(kite.matches("not known").count(), 2, "{kite}");
    let lantern = grid.row_text(row(&spaces, "lantern"));
    assert!(lantern.contains("at least 6.4 GB"), "{lantern}");
    assert!(grid.text().contains("Swap not known"), "{}", grid.text());
}

#[test]
fn past_six_workspaces_the_small_ones_are_one_area() {
    let (_dir, mut spaces) = window(170);
    let mut busy = calm();
    busy.workspaces = (0..14)
        .map(|n| {
            let size = 4.0 - f64::from(n) * 0.25;
            place(&format!("made-up-{n}"), size, 1.0, Vec::new())
        })
        .collect();
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    assert!(text.contains("9 more"), "{text}");
    // The list scrolls to the last of them by the keyboard.
    for _ in 0..15 {
        key(&mut spaces, Key::Down);
    }
    let text = screen(&spaces).text();
    assert!(text.contains("made-up-13"), "{text}");
}

/// Boxes too narrow to say their names stand as one in the picture, and each keeps its row.
#[test]
fn at_72_columns_small_boxes_fold_and_an_idle_cpu_takes_no_room() {
    use cellix_components::machine::{BoxKind, LinuxBox, ProcId};
    let (_dir, mut spaces) = window(72);
    let mut busy = short();
    busy.elsewhere = load(0.5, 0.0);
    // One large workspace, so that only the boxes are too narrow.
    // And it has no sessions, so that it has no pieces of its own to fold.
    busy.workspaces.retain(|w| w.folder.ends_with("harbor"));
    busy.workspaces[0].sessions.clear();
    busy.boxes = [BoxKind::Vitrine, BoxKind::OrbStack, BoxKind::Vitrine]
        .into_iter()
        .zip(20..)
        .map(|(kind, pid)| LinuxBox {
            id: ProcId { pid, started: 1 },
            kind,
            tie: None,
            load: load(1.2, 0.0),
        })
        .collect();
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    // The picture's one piece for the three, and each one's row in the list.
    for (words, times) in [("3 more", 1), ("Vitrine", 2), ("OrbStack", 1)] {
        assert_eq!(text.matches(words).count(), times, "{words:?}:\n{text}");
    }
    key(&mut spaces, Key::Char('c'));
    let text = screen(&spaces).text();
    assert!(text.contains("Idle"), "{text}");
    // Boxes that use none have their rows and no area.
    for (words, times) in [(" more", 0), ("Vitrine", 2), ("OrbStack", 1)] {
        assert_eq!(text.matches(words).count(), times, "{words:?}:\n{text}");
    }
}

#[test]
fn the_cell_chart_keeps_the_folded_jobs_and_the_last_workspace_named() {
    for width in [72, 160] {
        let (_dir, mut spaces) = window(width);
        let mut busy = short();
        busy.workspaces
            .push(place("paper-mill", 0.9, 0.0, Vec::new()));
        let harbor = &mut busy.workspaces[1];
        harbor.own = load(1.2, 0.0);
        if width == 160 {
            // On macOS, the resident sizes of the jobs can exceed the workspace.
            harbor.load.resident = Some(gib(3.4));
            let claude = &mut harbor.sessions[0];
            claude.load.resident = Some(gib(2.9));
            claude.jobs[0].load.resident = Some(gib(2.7));
            busy.elsewhere.memory = None;
            busy.memory_is = MemoryIs::Footprint;
            busy.machine.mac_ram = Some(crate::machine::MacRam {
                active_wired: gib(16.0),
                free: gib(1.0),
                compressed: gib(9.0),
            });
        }
        spaces.machine_read(busy);
        let grid = screen(&spaces);
        let y = 2
            + (0..grid.height())
                .find(|y| grid.row_text(*y).contains("[Memory]"))
                .unwrap();
        let jobs = grid.row_text(y + 2);
        assert!(jobs.contains("cargo test"), "{}", grid.text());
        if width == 72 {
            assert!(jobs.contains("3 more"), "{}", grid.text());
        } else {
            let names = grid.row_text(y);
            let name = names
                .find("paper-mill")
                .unwrap_or_else(|| panic!("{}", grid.text()));
            let x = names[..name].chars().count() as u16;
            // Keep the full label off the two edges of the ten-cell swatch.
            let ground = spaces.app().background().bg;
            assert_eq!(grid.cell(x, y).style.bg, ground);
            assert_ne!(grid.cell(x, y + 2).style.bg, ground);
            assert!(
                jobs.contains("2 more") && jobs.contains("Codex 1"),
                "{}",
                grid.text()
            );
            assert!(grid.row_text(y + 3).contains("1.4 GB"), "{}", grid.text());
        }
    }
}

#[test]
fn the_hot_job_has_a_cell_inside_each_edge_at_72_columns() {
    let (_dir, mut spaces) = window(72);
    spaces.machine_read(short());
    let grid = screen(&spaces);
    let list = row(&spaces, "cargo test");
    let y = (0..list)
        .find(|y| grid.row_text(*y).trim_start().starts_with("cargo test"))
        .unwrap_or_else(|| panic!("{}", grid.text()));
    let line = grid.row_text(y);
    let x = line[..line.find("cargo test").unwrap()].chars().count() as u16;
    for side in [x - 1, x + 10] {
        assert_eq!(grid.cell(side, y).style.bg, grid.cell(x, y).style.bg);
        assert_eq!(grid.cell(side, y).symbol.as_str(), " ");
    }
}

#[test]
fn at_72_columns_the_page_keeps_its_headline_and_list() {
    let (_dir, mut spaces) = window(72);
    spaces.machine_read(short());
    let text = screen(&spaces).text();
    for words in [
        "Memory is running short: 4.5 GB free",
        "The most is held by cargo test in harbor: 6.1 GB",
        "Everything else",
        "Disk 44 GB free",
        "cargo test",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Memory, by who holds it"), "{text}");
}

/// Where `text` is first drawn on a row of the list: its column and row.
fn in_list(spaces: &Workspaces, text: &str) -> (u16, u16) {
    let y = row(spaces, text);
    let line = screen(spaces).row_text(y);
    let at = line.find(text).unwrap();
    (line[..at].chars().count() as u16 + 1, y)
}

fn picked(spaces: &Workspaces) -> Option<crate::above::machine_page::Key> {
    spaces.layer.as_ref().unwrap().machine_page.picked.clone()
}

#[test]
fn nothing_opens_by_itself_under_the_pointer() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(calm());
    let at = in_list(&spaces, "lantern");
    mouse(&mut spaces, MouseKind::Move, at);
    spaces.machine_read(short());
    assert!(!screen(&spaces).text().contains("language server"));
    assert_eq!(row(&spaces, "lantern"), at.1);
    press(&mut spaces, at);
    let lantern = crate::above::machine_page::Key::Place(PathBuf::from("/made-up/lantern"));
    assert_eq!(picked(&spaces), Some(lantern));
}

#[test]
fn an_ended_job_keeps_its_row_while_the_pointer_is_on_the_list() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let at = in_list(&spaces, "Codex 1");
    mouse(&mut spaces, MouseKind::Move, at);
    let mut after = short();
    after.workspaces[1].sessions[0].jobs.remove(0);
    spaces.machine_read(after.clone());
    assert_eq!(row(&spaces, "Codex 1"), at.1);
    let ended = screen(&spaces).row_text(row(&spaces, "cargo test"));
    assert!(ended.contains("· ended"), "{ended}");
    assert!(!ended.contains("Stop"), "{ended}");
    // Off the list, it goes.
    mouse(&mut spaces, MouseKind::Move, (10, 3));
    spaces.machine_read(after);
    assert!(!screen(&spaces).text().contains("cargo test"));
}

#[test]
fn a_press_on_what_was_not_shown_there_does_nothing() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let at = in_list(&spaces, "lantern");
    // A reading comes and no frame shows it before the press: kite is there now.
    let mut grown = short();
    grown.workspaces[0].load = load(9.0, 3.0);
    spaces.machine_read(grown);
    press(&mut spaces, at);
    assert_eq!(picked(&spaces), None);
}

#[test]
fn the_scroll_follows_a_list_that_grows_short() {
    let (_dir, mut spaces) = window(170);
    let mut busy = calm();
    busy.workspaces = (0..40)
        .map(|n| place(&format!("made-up-{n}"), 0.1, 1.0, Vec::new()))
        .collect();
    spaces.machine_read(busy);
    for _ in 0..30 {
        mouse(&mut spaces, MouseKind::ScrollDown, (10, 3));
    }
    // Off the list, which a pointer resting on it holds as it is.
    mouse(&mut spaces, MouseKind::Move, (10, 0));
    spaces.machine_read(calm());
    assert!(screen(&spaces).text().contains("Nothing heavy"));
}

#[test]
fn space_no_number_accounts_for_belongs_to_nobody() {
    let (_dir, mut spaces) = window(170);
    let mut busy = calm();
    busy.machine.memory_total = Some(gib(16.0));
    busy.machine.memory_free = None;
    busy.elsewhere.memory = None;
    busy.workspaces = vec![place("harbor", 4.0, 5.0, Vec::new())];
    busy.workspaces[0].load.unknown = 2;
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    for words in [
        "How much memory is free is not known",
        "at least 4.0 GB",
        "Not known",
        "12 GB",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert!(!text.contains("Nothing heavy"), "{text}");
    assert!(!text.contains("about 6.9"), "{text}");
}

#[test]
fn idle_and_free_each_say_what_they_are() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let over = |spaces: &mut Workspaces, word: &str| {
        let grid = screen(spaces);
        let at = (0..grid.height())
            .find_map(|y| {
                let line = grid.row_text(y);
                let at = line.find(word)?;
                Some((line[..at].chars().count() as u16, y))
            })
            .unwrap_or_else(|| panic!("no {word} in\n{}", grid.text()));
        mouse(spaces, MouseKind::Move, at);
        screen(spaces).text()
    };
    let text = over(&mut spaces, "Free  ");
    assert!(
        text.contains("Free: memory available to a new job"),
        "{text}"
    );
    key(&mut spaces, Key::Char('c'));
    let text = over(&mut spaces, "Idle");
    assert!(text.contains("Idle: cores with nothing to do"), "{text}");
    assert!(!text.contains("memory available"), "{text}");
}

#[test]
fn a_pointer_resting_where_the_list_will_be_does_not_keep_it_empty() {
    let (_dir, mut spaces) = window(170);
    mouse(&mut spaces, MouseKind::Move, (10, 30));
    spaces.machine_read(short());
    assert!(row(&spaces, "lantern") > row(&spaces, "harbor"));
}

#[test]
fn the_list_stays_put_when_the_cores_become_known() {
    let (_dir, mut spaces) = window(170);
    let mut first = short();
    first.machine.cpu = None;
    spaces.machine_read(first);
    key(&mut spaces, Key::Char('c'));
    let at = in_list(&spaces, "lantern");
    mouse(&mut spaces, MouseKind::Move, at);
    spaces.machine_read(short());
    assert!(screen(&spaces).text().contains("Idle"));
    assert_eq!(row(&spaces, "lantern"), at.1);
}

/// Presses `text` where it's last drawn.
fn press_last(spaces: &mut Workspaces, text: &str) {
    let grid = screen(spaces);
    let at = (0..grid.height())
        .rev()
        .find_map(|y| {
            let line = grid.row_text(y);
            let at = line.find(text)?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no {text} in\n{}", grid.text()));
    press(spaces, (at.0 + 1, at.1));
}

/// Draws and has the window show it, as its client does.
fn seen(spaces: &mut Workspaces) {
    screen(spaces);
    spaces.presented();
}

/// The question about harbor's `cargo test`, asked by its keys.
fn ask_about_the_test(spaces: &mut Workspaces) {
    for _ in 0..3 {
        key(spaces, Key::Down);
    }
    key(spaces, Key::Enter);
    assert!(
        screen(spaces).text().contains("Stop cargo test in harbor?"),
        "{}",
        screen(spaces).text()
    );
}

/// Right to Stop, and Enter.
fn answer_stop(spaces: &mut Workspaces) {
    key(spaces, Key::Right);
    key(spaces, Key::Enter);
}

fn the_test() -> Option<(PathBuf, PathBuf, ProcId, u64)> {
    Some((
        PathBuf::from("/made-up/harbor"),
        PathBuf::from("/made-up/Claude 1.sock"),
        ProcId {
            pid: 10,
            started: 1,
        },
        7,
    ))
}

#[test]
fn a_job_is_stopped_only_after_the_question_is_answered_so() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    ask_about_the_test(&mut spaces);
    let text = screen(&spaces).text();
    for words in [
        "/made-up/harbor",
        "Claude 1 started it",
        "Asks zsh and cargo to end: 2 processes now.",
        "Keep Running",
        "Stop the Job",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    for gone in ["sees that", "Nothing else"] {
        assert!(!text.contains(gone), "{text}");
    }
    // Keep Running has the keyboard: Enter keeps it.
    seen(&mut spaces);
    key(&mut spaces, Key::Enter);
    assert!(!screen(&spaces).text().contains("Keep Running"));
    assert_eq!(spaces.take_job_stop(), None);

    key(&mut spaces, Key::Enter);
    seen(&mut spaces);
    answer_stop(&mut spaces);
    assert_eq!(spaces.take_job_stop(), the_test());
    assert_eq!(spaces.take_job_stop(), None, "once");
}

/// The words of the box, whatever line each wrapped to.
fn said_whole(spaces: &Workspaces) -> String {
    let grid = screen(spaces);
    let lines: Vec<String> = (0..grid.height()).map(|y| grid.row_text(y)).collect();
    let from = (lines.iter())
        .find_map(|line| line.find("Asks ").map(|at| line[..at].chars().count()))
        .unwrap_or_else(|| panic!("no question:\n{}", grid.text()));
    let cut = |line: &String| -> String { line.chars().skip(from).take(58).collect() };
    let words: Vec<String> = lines.iter().map(cut).collect();
    words
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_question_names_what_it_asks_to_end_and_gives_back_what_it_offered() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    let names = ["zsh", "cargo", "make", "git", "tail", "grep", "sort"];
    let many = Ends {
        compilers_of: vec!["cargo".into()],
        processes: 9,
        ..ends(&names)
    };
    busy.workspaces[1].sessions[0].jobs[0].stop = Some(Stop::Ends(many));
    spaces.machine_read(busy.clone());
    ask_about_the_test(&mut spaces);
    let text = said_whole(&spaces);
    let first = "Asks zsh, cargo, make, git, tail, 2 more, and cargo’s compilers to end: \
                 9 processes now.";
    assert!(text.contains(first), "{text}");
    assert!(!screen(&spaces).text().contains("grep"));
    press_last(&mut spaces, "and 2 more");
    let text = said_whole(&spaces);
    let all = "Asks zsh, cargo, make, git, tail, grep, sort, and cargo’s compilers to end";
    assert!(text.contains(all), "{text}");
    // A later reading offers something else: what goes back is what was asked about.
    let later = Ends {
        offer: 8,
        ..ends(&names)
    };
    busy.workspaces[1].sessions[0].jobs[0].stop = Some(Stop::Ends(later));
    spaces.machine_read(busy);
    seen(&mut spaces);
    answer_stop(&mut spaces);
    assert_eq!(spaces.take_job_stop(), the_test());
}

#[test]
fn a_job_with_no_stop_says_why_where_it_is_picked() {
    let why = "Can’t be stopped here: its tests run programs Cellix doesn’t know. Go to its tab.";
    let no_stop = || {
        let mut busy = short();
        let job = &mut busy.workspaces[1].sessions[0].jobs[0];
        job.stop = Some(Stop::Not(Why::Tests));
        busy
    };
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(no_stop());
    assert!(
        !screen(&spaces).text().contains(why),
        "not till it's picked"
    );
    let y = row(&spaces, "cargo test");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    let line = screen(&spaces).row_text(y);
    // On its own row, with no button beside it to be taken for its own.
    assert!(line.contains(why) && !line.contains("Stop…"), "{line}");

    // With no room on the row, the whole of it is a line of its own under the row, there with
    // nothing pointed at, and it covers no other row.
    let (_dir, mut spaces) = window(72);
    spaces.machine_read(no_stop());
    let y = row(&spaces, "cargo test");
    let still = screen(&spaces).text();
    mouse(&mut spaces, MouseKind::Move, (10, y));
    let grid = screen(&spaces);
    assert_eq!(row(&spaces, "cargo test"), y, "nothing moves");
    for words in ["language server", "Codex 1"] {
        assert!(
            still.contains(words) && grid.text().contains(words),
            "{words}"
        );
    }
    let under: Vec<String> = (y + 1..y + 3).map(|at| grid.row_text(at)).collect();
    let said = under.join(" ");
    let said = said.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(said.contains(why), "{}", grid.text());
    assert!(!said.contains("Stop…") && !said.contains("GB"), "{said}");
}

/// A short, narrow window over several jobs that each say why they have no Stop.
#[test]
fn down_and_up_keep_the_picked_row_on_the_screen_past_reasons_under_rows() {
    let (_dir, mut spaces) = window(72);
    spaces.handle(Event::Resize(72, 24));
    let mut busy = short();
    let jobs = &mut busy.workspaces[1].sessions[0].jobs;
    *jobs = (0..6)
        .map(|n| Job {
            stop: Some(Stop::Not(Why::Tests)),
            ..job(20 + n, &format!("job-{n}"), 60, 1.0, 1.0)
        })
        .collect();
    spaces.machine_read(busy);
    // Its row, which alone says its age, with its reason under it.
    let shown = |spaces: &Workspaces, n: u32| {
        let text = screen(spaces).text();
        let name = format!("job-{n}");
        let mut lines = text.lines();
        let row = lines.any(|line| line.contains(&name) && line.contains("1 min"));
        let said = lines.next().is_some_and(|line| line.contains("Can’t"));
        assert!(row && said, "{name}:\n{text}");
    };
    // harbor, then its agent, then the agent's jobs.
    key(&mut spaces, Key::Down);
    key(&mut spaces, Key::Down);
    for n in 0..6 {
        key(&mut spaces, Key::Down);
        shown(&spaces, n);
    }
    for n in (0..5).rev() {
        key(&mut spaces, Key::Up);
        shown(&spaces, n);
    }
}

/// Under the pointer, a reason that comes or goes between readings moves no row.
#[test]
fn a_held_row_stays_where_it_is_as_a_reason_above_it_comes_and_goes() {
    let busy = |why: Option<Why>| {
        let mut busy = short();
        let job = &mut busy.workspaces[1].sessions[0].jobs[0];
        if let Some(why) = why {
            job.stop = Some(Stop::Not(why));
        }
        busy
    };
    for (first, then) in [(Some(Why::Doubt), None), (None, Some(Why::Doubt))] {
        let (_dir, mut spaces) = window(72);
        spaces.machine_read(busy(first));
        let y = row(&spaces, "language server");
        mouse(&mut spaces, MouseKind::Move, (10, y));
        spaces.machine_read(busy(then));
        assert_eq!(row(&spaces, "language server"), y);
    }
}

/// The room a reason takes is settled by neither its job's age nor its button: the row after
/// stays where it is as they change under the pointer.
#[test]
fn a_held_rows_room_for_its_reason_is_not_settled_by_age_or_button() {
    let busy = |since: u64, stopped: bool| {
        let mut busy = short();
        let job = &mut busy.workspaces[1].sessions[0].jobs[0];
        job.words = "make".to_string();
        job.since = Duration::from_secs(since);
        if stopped {
            job.stop = Some(Stop::Not(Why::Unconfirmed));
            job.stops = false;
        }
        busy
    };
    let (_dir, mut spaces) = window(94);
    spaces.machine_read(busy(59, true));
    let y = row(&spaces, "language server");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    spaces.machine_read(busy(60, true));
    assert_eq!(row(&spaces, "language server"), y);

    // The reason goes and a Stop comes: onto its row, and off it again.
    let (_dir, mut spaces) = window(94);
    spaces.machine_read(busy(59, true));
    let y = row(&spaces, "language server");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    spaces.machine_read(busy(59, false));
    assert_eq!(row(&spaces, "language server"), y);
    for at in [row(&spaces, "59 s"), y] {
        mouse(&mut spaces, MouseKind::Move, (10, at));
        assert_eq!(row(&spaces, "language server"), y);
    }
}

/// A press on a reason before the page is drawn again picks no job come to its place.
#[test]
fn a_stale_press_on_a_reason_picks_no_other_job() {
    let (_dir, mut spaces) = window(72);
    // Short enough that a whole turn of the wheel scrolls it: a job's three rows.
    spaces.handle(Event::Resize(72, 30));
    let mut busy = short();
    let jobs = &mut busy.workspaces[1].sessions[0].jobs;
    *jobs = (0..6)
        .map(|n| Job {
            stop: Some(Stop::Not(Why::Tests)),
            ..job(20 + n, &format!("job-{n}"), 60, 1.0, 1.0)
        })
        .collect();
    spaces.machine_read(busy);
    // Where the first reason's words stand, as drawn.
    let grid = screen(&spaces);
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            let at = line.find("Can’t")?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("{}", grid.text()));
    assert!(grid.row_text(y - 1).contains("job-0"), "{}", grid.text());
    seen(&mut spaces);
    mouse(&mut spaces, MouseKind::ScrollDown, (x, y));
    press(&mut spaces, (x, y));
    assert_eq!(picked(&spaces), None, "{}", screen(&spaces).text());
    // Drawn again, another job's reason stands there, and a press on it picks that job.
    let grid = screen(&spaces);
    assert!(grid.row_text(y - 1).contains("job-1"), "{}", grid.text());
    assert!(grid.row_text(y).contains("Can’t"), "{}", grid.text());
    seen(&mut spaces);
    press(&mut spaces, (x, y));
    let second = crate::above::machine_page::Key::Job(ProcId {
        pid: 21,
        started: 1,
    });
    assert_eq!(picked(&spaces), Some(second), "{}", screen(&spaces).text());
}

/// Beside its job a reason stands whole or not at all.
#[test]
fn a_reason_is_never_cut_beside_a_long_name_or_as_it_comes_while_held() {
    let with = |words: &str, why: Option<Why>| {
        let mut busy = short();
        let job = &mut busy.workspaces[1].sessions[0].jobs[0];
        job.words = words.to_string();
        if let Some(why) = why {
            job.stop = Some(Stop::Not(why));
            job.stops = false;
        }
        busy
    };
    let (_dir, mut spaces) = window(130);
    let why = Why::Interpreter("python".to_string());
    spaces.machine_read(with("python build_dependencies.py", Some(why)));
    let y = row(&spaces, "python build_dependencies.py");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    let text = screen(&spaces).text();
    assert!(text.contains("from its agent’s tab"), "{text}");

    // And beside a note that says how little of its charge is in memory, which gives way.
    let (_dir, mut spaces) = window(130);
    let mut busy = with("cargo test", Some(Why::Interpreter("python".to_string())));
    let job = &mut busy.workspaces[1].sessions[0].jobs[0];
    job.load = load(23.9, 31.0);
    job.load.resident = Some(gib(2.7));
    spaces.machine_read(busy);
    let y = row(&spaces, "cargo test");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    let text = screen(&spaces).text();
    assert!(text.contains("from its agent’s tab"), "{text}");

    // A reason that comes while the row is held, with no room made for it.
    let (_dir, mut spaces) = window(72);
    spaces.machine_read(with("cargo test", None));
    let y = row(&spaces, "cargo test");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    spaces.machine_read(with("cargo test", Some(Why::Tests)));
    let text = screen(&spaces).text();
    assert!(!text.contains("· Can"), "{text}");
}

#[test]
fn stop_takes_no_key_or_press_before_its_question_has_been_seen() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let clock = spaces.app_mut().stop_clock();
    spaces.app_mut().arm_dialogs();
    seen(&mut spaces);
    ask_about_the_test(&mut spaces);
    // Never presented, however long it's been.
    clock.advance(crate::app::DIALOG_ARM * 3);
    answer_stop(&mut spaces);
    press_last(&mut spaces, "Stop the Job");
    assert_eq!(spaces.take_job_stop(), None, "not presented");

    seen(&mut spaces);
    clock.advance(Duration::from_millis(100));
    press_last(&mut spaces, "Stop the Job");
    assert_eq!(spaces.take_job_stop(), None, "just come");

    // The window changes size: its time starts again.
    clock.advance(crate::app::DIALOG_ARM);
    spaces.resized();
    press_last(&mut spaces, "Stop the Job");
    assert_eq!(spaces.take_job_stop(), None, "moved");

    seen(&mut spaces);
    clock.advance(crate::app::DIALOG_ARM);
    press_last(&mut spaces, "Stop the Job");
    assert_eq!(spaces.take_job_stop(), the_test(), "once it has stood");
}

#[test]
fn another_tab_takes_the_question_down() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    ask_about_the_test(&mut spaces);
    seen(&mut spaces);
    press_on_tab(&mut spaces, "Notifications");
    press_on_tab(&mut spaces, "Machine");
    assert!(!screen(&spaces).text().contains("Keep Running"));
    assert_eq!(spaces.take_job_stop(), None);
}

#[test]
fn a_job_that_ended_while_asked_about_is_not_stopped() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    ask_about_the_test(&mut spaces);
    // The number is another process's now.
    let mut after = short();
    after.workspaces[1].sessions[0].jobs[0].id.started = 2;
    spaces.machine_read(after);
    seen(&mut spaces);
    answer_stop(&mut spaces);
    assert_eq!(spaces.take_job_stop(), None);
    assert!(!screen(&spaces).text().contains("Keep Running"));
    assert_eq!(spaces.app().message_for_test(), crate::above::JOB_ENDED);
}

#[test]
fn a_job_that_changed_hands_or_stops_no_longer_is_not_stopped() {
    let moved = |busy: &mut Busy| {
        let job = busy.workspaces[1].sessions[0].jobs.remove(0);
        busy.workspaces[1].sessions[1].jobs.push(job);
    };
    let held = |busy: &mut Busy| busy.workspaces[1].sessions[0].jobs[0].stops = false;
    for change in [&moved as &dyn Fn(&mut Busy), &held] {
        let (_dir, mut spaces) = window(170);
        spaces.machine_read(short());
        ask_about_the_test(&mut spaces);
        let mut after = short();
        change(&mut after);
        spaces.machine_read(after);
        seen(&mut spaces);
        answer_stop(&mut spaces);
        assert_eq!(spaces.take_job_stop(), None);
        assert_eq!(spaces.app().message_for_test(), crate::above::JOB_CHANGED);
    }
}

#[test]
fn the_question_shows_a_long_command_whole_and_offers_no_stop_it_cannot_show() {
    let long = format!(
        "cargo test {}the-end-that-differs",
        "a-long-name-".repeat(8)
    );
    for (width, pixels) in [(170, false), (72, false), (170, true)] {
        let (_dir, mut spaces) = window(width);
        if pixels {
            let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
            spaces.space_mut().set_measure(std::rc::Rc::new(measure));
        }
        let mut busy = short();
        busy.workspaces[1].sessions[0].jobs[0].words = long.clone();
        spaces.machine_read(busy);
        for _ in 0..3 {
            key(&mut spaces, Key::Down);
        }
        key(&mut spaces, Key::Enter);
        let text = screen(&spaces).text();
        for words in ["differs", "/made-up/harbor", "Stop the Job"] {
            assert!(text.contains(words), "{width} {words:?} missing:\n{text}");
        }
    }
    // A window too short for all of it: no Stop, by no key.
    let (_dir, mut spaces) = window(170);
    spaces.handle(Event::Resize(170, 11));
    spaces.machine_read(short());
    for _ in 0..3 {
        key(&mut spaces, Key::Down);
    }
    key(&mut spaces, Key::Enter);
    seen(&mut spaces);
    let text = screen(&spaces).text();
    assert!(text.contains("Make the window larger"), "{text}");
    assert!(!text.contains("Stop the Job"), "{text}");
    answer_stop(&mut spaces);
    assert_eq!(spaces.take_job_stop(), None);
}

/// Presses a tab of the layer by its name, on the top row.
fn press_on_tab(spaces: &mut Workspaces, name: &str) {
    let line = screen(spaces).row_text(0);
    let at = line
        .find(name)
        .unwrap_or_else(|| panic!("no {name}: {line}"));
    press(spaces, (line[..at].chars().count() as u16 + 1, 0));
}

/// Another workspace with two terminals, the first kept as the made-up Claude 1's socket
/// names it and the second in front: the window, the machine whose harbor is that workspace,
/// and the first tab's place.
fn two_tabs(width: u16) -> (tempfile::TempDir, Workspaces, Busy, usize) {
    let (dir, mut spaces) = window(width);
    let other = dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let at = spaces.open(other.clone());
    let target = spaces.list[at].space.tab_for("Claude Code", "s1");
    let second = spaces.list[at].space.tab_for("Codex", "s2");
    spaces.list[at]
        .space
        .keep_tab_as_for_test(target, "Claude 1");
    assert_eq!(spaces.list[at].space.front_tab_for_test(), Some(second));
    spaces.switch(0);
    assert!(spaces.layer.is_some(), "the Machine tab is still up");
    let mut busy = short();
    busy.workspaces[1].folder = other;
    (dir, spaces, busy, target)
}

#[test]
fn go_to_tab_leaves_the_layer_for_the_workspace_of_the_session() {
    for button in ["Go to Tab", "Go to Claude 1"] {
        let (_dir, mut spaces, busy, target) = two_tabs(170);
        spaces.machine_read(busy);
        let grid = screen(&spaces);
        // The headline's button, or the one on Claude 1's row.
        let y = match button {
            "Go to Claude 1" => (0..grid.height())
                .find(|y| grid.row_text(*y).contains(button))
                .unwrap(),
            _ => row(&spaces, "Claude 1"),
        };
        let line = grid.row_text(y);
        let x = line
            .find(button)
            .unwrap_or_else(|| panic!("{}", grid.text()));
        press(&mut spaces, (line[..x].chars().count() as u16 + 1, y));
        assert!(spaces.layer.is_none(), "{button}");
        assert_eq!(spaces.active, 1, "{button}");
        assert_eq!(
            spaces.list[1].space.front_tab_for_test(),
            Some(target),
            "{button}"
        );
    }
}

#[test]
fn a_press_on_stop_in_a_jobs_row_asks_about_that_job() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let y = row(&spaces, "cargo test");
    let line = screen(&spaces).row_text(y);
    let x = line.find("Stop…").unwrap_or_else(|| panic!("{line}"));
    press(&mut spaces, (line[..x].chars().count() as u16 + 1, y));
    let text = screen(&spaces).text();
    assert!(text.contains("Stop cargo test in harbor?"), "{text}");
}

#[test]
fn keep_running_has_the_keyboard_again_once_stop_is_gone() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    ask_about_the_test(&mut spaces);
    // Stop chosen, then a window too short for it: Enter keeps the job.
    key(&mut spaces, Key::Right);
    spaces.handle(Event::Resize(170, 11));
    seen(&mut spaces);
    key(&mut spaces, Key::Right);
    key(&mut spaces, Key::Enter);
    assert!(!screen(&spaces).text().contains("Keep Running"));
    assert_eq!(spaces.take_job_stop(), None);

    // Chosen, gone and back: it isn't chosen any more.
    spaces.handle(Event::Resize(170, 44));
    key(&mut spaces, Key::Enter);
    key(&mut spaces, Key::Right);
    spaces.handle(Event::Resize(170, 11));
    spaces.handle(Event::Resize(170, 44));
    seen(&mut spaces);
    key(&mut spaces, Key::Enter);
    assert!(!screen(&spaces).text().contains("Keep Running"));
    assert_eq!(spaces.take_job_stop(), None);

    // No room for any box: drawn without one, and Esc still takes the question down.
    key(&mut spaces, Key::Enter);
    spaces.handle(Event::Resize(2, 44));
    screen(&spaces);
    key(&mut spaces, Key::Esc);
    spaces.handle(Event::Resize(170, 44));
    assert!(!screen(&spaces).text().contains("Keep Running"));
}

#[test]
fn a_job_that_may_not_be_stopped_is_offered_no_stop_by_row_key_or_question() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    for held in busy.workspaces.iter_mut().flat_map(|w| &mut w.sessions) {
        held.jobs.iter_mut().for_each(|job| job.stops = false);
    }
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    assert!(text.contains("cargo test"), "{text}");
    assert!(!text.contains("Stop"), "{text}");
    // Enter on the job's row asks nothing.
    for _ in 0..3 {
        key(&mut spaces, Key::Down);
    }
    key(&mut spaces, Key::Enter);
    let text = screen(&spaces).text();
    assert!(!text.contains("Stop"), "{text}");
    assert!(!text.contains("Keep Running"), "{text}");
    assert_eq!(spaces.take_job_stop(), None);
}

#[test]
fn everything_elses_cpu_says_it_holds_programs_that_ran_only_a_moment() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let words = "programs that ran only a moment";
    // The row says only whose it isn't, as the board has it: the rest is said where its area is
    // pointed at.
    let text = screen(&spaces).text();
    assert!(
        text.contains("not Cellix’s") && !text.contains(words),
        "{text}"
    );
    key(&mut spaces, Key::Char('c'));
    let grid = screen(&spaces);
    // By CPU its area is too narrow for its name, and the first "Everything else" on the screen
    // is the list's row. Its area ends where the free one, "Idle", begins.
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            let at = line.find("Idle")?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("{}", grid.text()));
    mouse(&mut spaces, MouseKind::Move, (x - 5, y));
    let text = screen(&spaces).text();
    let tip = format!("Everything else, and {words}");
    assert!(text.contains(&tip), "{text}");
}

#[test]
fn everything_elses_size_takes_two_rows_where_one_has_no_room() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    // Some of it unread, so that its size is "at least 2.1 GB".
    busy.elsewhere = load(2.1, 2.0);
    busy.elsewhere.unknown = 1;
    spaces.machine_read(busy);
    let grid = screen(&spaces);
    let (names, column) = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            line.find("Free")?;
            let at = line.find("Everything")?;
            Some((y, line[..at].chars().count()))
        })
        .unwrap_or_else(|| panic!("{}", grid.text()));
    for (words, down) in [
        ("Everything ", 0),
        ("else ", 1),
        ("at least ", 2),
        ("2.1 GB ", 3),
    ] {
        let line: String = grid.row_text(names + down).chars().skip(column).collect();
        assert!(line.starts_with(words), "{words:?}:\n{}", grid.text());
    }
}

/// The chart's areas as drawn, left to right.
fn areas_drawn(grid: &Grid) -> Vec<i32> {
    let mut drawn: Vec<(i32, i32)> = (grid.paint.iter())
        .filter_map(|paint| match paint {
            cellix_render::Paint::Panel {
                bounds, radius: 22, ..
            } if bounds.h > 3 * cellix_render::UNIT => Some((bounds.x, bounds.w)),
            _ => None,
        })
        // The areas are the tall ones: the buttons over them are panels of the same corner.
        .collect();
    drawn.sort_unstable();
    drawn.dedup();
    drawn.into_iter().map(|(_, w)| w).collect()
}

#[test]
fn an_area_is_as_wide_as_what_it_holds_and_no_wider() {
    for width in [170, 72] {
        let (_dir, mut spaces) = window(width);
        let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
        spaces.space_mut().set_measure(std::rc::Rc::new(measure));
        let mut busy = short();
        busy.elsewhere = load(1.1, 2.0);
        spaces.machine_read(busy);
        for by_cpu in [false, true] {
            if by_cpu {
                key(&mut spaces, Key::Char('c'));
            }
            let grid = screen(&spaces);
            let drawn = areas_drawn(&grid);
            // What each holds, left to right: the workspaces, everything else, what no
            // reading accounts for, and what's free or idle.
            let holds: &[f64] = match by_cpu {
                false => &[11.2, 6.4, 2.1, 1.1, 6.7, 4.5],
                true => &[41.0, 14.0, 3.0, 2.0, 4.0, 36.0],
            };
            assert_eq!(drawn.len(), holds.len(), "{drawn:?}\n{}", grid.text());
            // Each as wide as its share of them all, but for rounding.
            let each = f64::from(drawn.iter().sum::<i32>()) / holds.iter().sum::<f64>();
            for (holds, wide) in holds.iter().zip(&drawn) {
                let share = holds * each;
                assert!(
                    (f64::from(*wide) - share).abs() <= f64::from(cellix_render::UNIT) / 8.0,
                    "{wide} for {share}: {drawn:?}\n{}",
                    grid.text()
                );
            }
        }
    }
}

#[test]
fn on_cells_no_area_gets_more_of_them_than_one_that_holds_more() {
    for width in 72..=180 {
        let (_dir, mut spaces) = window(width);
        let mut busy = short();
        busy.workspaces[0].load = load(6.3, 3.0);
        busy.elsewhere = load(3.6, 2.0);
        spaces.machine_read(busy);
        let grid = screen(&spaces);
        let names = 2
            + (0..grid.height())
                .find(|y| grid.row_text(*y).contains("[Memory]"))
                .unwrap_or_else(|| panic!("{}", grid.text()));
        // The workspaces' areas are the filled runs of the picture's first row: harbor's 11.2,
        // lantern's 6.4 and kite's 6.3.
        let ground = spaces.app().background().bg;
        let mut runs: Vec<usize> = Vec::new();
        let mut before = ground;
        for cell in grid.row(names) {
            let fill = cell.style.bg;
            if fill != ground {
                match before == fill {
                    true => *runs.last_mut().unwrap() += 1,
                    false => runs.push(1),
                }
            }
            before = fill;
        }
        // The page's frame is a column of its own on each side.
        runs.retain(|run| *run > 1);
        assert!(
            runs.len() >= 3 && runs[0] >= runs[1] && runs[1] >= runs[2],
            "{width}: {runs:?}\n{}",
            grid.text()
        );
        // No word of an area is cut.
        for down in 0..4 {
            let line = grid.row_text(names + down);
            for (start, whole) in [("Everythin", "Everything"), ("6.3 G", "6.3 GB")] {
                assert!(
                    !line.contains(start) || line.contains(whole),
                    "{width}:\n{}",
                    grid.text()
                );
            }
        }
    }
}

#[test]
fn a_narrow_page_has_stop_on_the_jobs_row_pointed_at_or_picked() {
    let (_dir, mut spaces) = narrow();
    let stops = |spaces: &Workspaces| {
        let at = row(spaces, "cargo tes");
        screen(spaces).row_text(at).contains("Stop")
    };
    // The job the headline is about is named in the picture, not one of its "more". (A grid's
    // text cuts words drawn between its columns.)
    let text = screen(&spaces).text();
    assert!(text.contains("cargo tes  3 more"), "{text}");
    assert!(!stops(&spaces));
    let y = row(&spaces, "cargo tes");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    assert!(stops(&spaces), "{}", screen(&spaces).text());
    mouse(&mut spaces, MouseKind::Move, (10, 0));
    assert!(!stops(&spaces));
    for _ in 0..3 {
        key(&mut spaces, Key::Down);
    }
    assert!(stops(&spaces), "{}", screen(&spaces).text());
    key(&mut spaces, Key::Enter);
    let text = screen(&spaces).text();
    assert!(text.contains("Keep Running"), "{text}");
    assert_eq!(spaces.take_job_stop(), None);
}

#[test]
fn a_piece_with_no_room_for_its_name_says_its_figure() {
    let (_dir, mut spaces) = window(72);
    let mut busy = short();
    for at in 0..11 {
        busy.workspaces
            .push(place(&format!("small-{at}"), 0.1, 0.0, Vec::new()));
    }
    // Room for every charge: the small ones and kite come to 3.2 GB, six cells of the picture.
    busy.elsewhere = load(5.0, 6.0);
    // Not the size the totals say of swap.
    busy.machine.swap_used = Some(gib(2.0));
    spaces.machine_read(busy);
    let grid = screen(&spaces);
    let names = 2
        + (0..grid.height())
            .find(|y| grid.row_text(*y).contains("[Memory]"))
            .unwrap_or_else(|| panic!("{}", grid.text()));
    // Looked for in the picture's own rows: the totals under it have a 3.2 GB too.
    let (x, y) = (names..names + 4)
        .find_map(|y| {
            let line = grid.row_text(y);
            let at = line.find("3.2 GB")?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("{}", grid.text()));
    assert!(!grid.text().contains("12 more"), "{}", grid.text());
    mouse(&mut spaces, MouseKind::Move, (x, y));
    let text = screen(&spaces).text();
    assert!(text.contains("12 more · 3.2 GB"), "{text}");
}

#[test]
fn a_narrow_list_says_each_jobs_age_whole() {
    let (_dir, mut spaces) = window(72);
    let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
    spaces.space_mut().set_measure(std::rc::Rc::new(measure));
    spaces.machine_read(short());
    let text = screen(&spaces).text();
    for age in ["· 4 min", "· 2 h"] {
        assert!(text.contains(age), "{age:?} missing:\n{text}");
    }
}

/// A narrow window that draws pixels, as the tour's.
fn narrow() -> (tempfile::TempDir, Workspaces) {
    let (dir, mut spaces) = window(72);
    let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
    spaces.space_mut().set_measure(std::rc::Rc::new(measure));
    spaces.machine_read(short());
    (dir, spaces)
}

#[test]
fn a_narrow_list_has_go_to_tab_on_the_row_pointed_at_or_picked_alone() {
    let (_dir, mut spaces) = narrow();
    let buttons = |spaces: &Workspaces| screen(spaces).text().matches("Go to Tab").count();
    assert_eq!(buttons(&spaces), 0);
    let (y, other) = (row(&spaces, "Claude 1"), row(&spaces, "Codex 1"));
    // One on the whole screen, on Claude 1's row, and so none on Codex 1's.
    let on_claude_alone = |spaces: &Workspaces| {
        let grid = screen(spaces);
        assert_eq!(buttons(spaces), 1, "{}", grid.text());
        assert!(grid.row_text(y).contains("Go to Tab"), "{}", grid.text());
        assert!(
            !grid.row_text(other).contains("Go to Tab"),
            "{}",
            grid.text()
        );
    };
    mouse(&mut spaces, MouseKind::Move, (10, y));
    on_claude_alone(&spaces);
    mouse(&mut spaces, MouseKind::Move, (10, 0));
    assert_eq!(buttons(&spaces), 0);
    key(&mut spaces, Key::Down);
    key(&mut spaces, Key::Down);
    on_claude_alone(&spaces);
}

#[test]
fn a_narrow_page_switches_between_memory_and_cpu_by_the_mouse() {
    let (_dir, mut spaces) = narrow();
    // By memory the picture has what's free; by CPU, what's idle.
    let shows = |spaces: &Workspaces, there: &str, gone: &str| {
        let text = screen(spaces).text();
        assert!(text.contains(there) && !text.contains(gone), "{text}");
    };
    shows(&spaces, "Free", "Idle");
    press_the_switch(&mut spaces, "CPU");
    shows(&spaces, "Idle", "Free");
    press_the_switch(&mut spaces, "Memory");
    shows(&spaces, "Free", "Idle");
}

/// Presses `half` of the switch: the first row with "Memory" and then "CPU" on it.
fn press_the_switch(spaces: &mut Workspaces, half: &str) {
    let grid = screen(spaces);
    let (x, y) = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            let memory = line.find("Memory")?;
            line[memory..].find("CPU")?;
            let at = line.find(half)?;
            Some((line[..at].chars().count() as u16, y))
        })
        .unwrap_or_else(|| panic!("no switch in {}", grid.text()));
    press(spaces, (x, y));
}

#[test]
fn the_heaviest_job_says_its_size_in_the_picture() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let text = screen(&spaces).text();
    assert!(text.contains("Claude 1 · 6.1 GB"), "{text}");
}

/// The status bar's row of the window's workspace.
fn foot(spaces: &Workspaces) -> (u16, String) {
    let grid = screen(spaces);
    (0..grid.height())
        .rev()
        .map(|y| (y, grid.row_text(y)))
        .find(|(_, line)| line.contains("Memory short"))
        .unwrap_or((0, String::new()))
}

#[test]
fn the_bar_says_memory_is_short_with_the_page_shut_and_a_press_opens_it() {
    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    assert!(spaces.layer.is_none());
    assert_eq!(foot(&spaces).1, "");
    spaces.app_mut().machine_totals(&short().machine);
    let (y, line) = foot(&spaces);
    let x = line
        .find("Memory short")
        .unwrap_or_else(|| panic!("{}", screen(&spaces).text()));
    let x = line[..x].chars().count() as u16 + 1;
    mouse(&mut spaces, MouseKind::Move, (x, y));
    let text = screen(&spaces).text();
    assert!(text.contains("Memory short: 4.5 GB free"), "{text}");
    assert!(!text.contains("Memory short on "), "this machine: {text}");
    press(&mut spaces, (x, y));
    assert!((spaces.layer.as_ref()).is_some_and(|l| l.tab == Tab::Machine));

    spaces.app_mut().machine_totals(&calm().machine);
    assert_eq!(foot(&spaces).1, "");
}

#[test]
fn a_narrow_rows_button_takes_no_press_before_it_has_been_on_the_screen() {
    let (_dir, mut spaces, busy, target) = two_tabs(72);
    let measure = cellix_render::FontMeasure::new(17, 50).with_type_row(36);
    spaces.space_mut().set_measure(std::rc::Rc::new(measure));
    spaces.machine_read(busy);
    let y = row(&spaces, "Claude 1");
    mouse(&mut spaces, MouseKind::Move, (10, y));
    let line = screen(&spaces).row_text(y);
    let at = line.find("Go to Tab").unwrap_or_else(|| panic!("{line}"));
    let x = line[..at].chars().count() as u16 + 1;
    mouse(&mut spaces, MouseKind::Move, (10, 0));
    seen(&mut spaces);
    // No move first: the press itself would bring the button up.
    press(&mut spaces, (x, y));
    assert!(spaces.layer.is_some(), "it went nowhere");
    assert_eq!(
        picked(&spaces),
        Some(crate::above::machine_page::Key::Session(PathBuf::from(
            "/made-up/Claude 1.sock"
        ))),
        "it picked the row"
    );
    seen(&mut spaces);
    press(&mut spaces, (x, y));
    assert!(spaces.layer.is_none(), "shown, it goes");
    assert_eq!(spaces.active, 1);
    assert_eq!(spaces.list[1].space.front_tab_for_test(), Some(target));
}

#[test]
fn a_very_narrow_row_keeps_its_name_and_goes_by_enter() {
    for (width, button) in [(40, true), (36, false)] {
        let (_dir, mut spaces, busy, target) = two_tabs(width);
        spaces.machine_read(busy);
        let y = row(&spaces, "Claude 1");
        key(&mut spaces, Key::Down);
        key(&mut spaces, Key::Down);
        let line = screen(&spaces).row_text(y);
        assert!(line.contains("Claude 1"), "{width}: {line}");
        assert_eq!(line.contains("Go to Tab"), button, "{width}: {line}");
        seen(&mut spaces);
        key(&mut spaces, Key::Enter);
        assert!(spaces.layer.is_none());
        assert_eq!(spaces.list[1].space.front_tab_for_test(), Some(target));
    }
}

#[test]
fn the_bar_takes_new_totals_as_a_change_and_the_same_ones_as_none() {
    let (_dir, mut spaces) = window(170);
    let app = spaces.app_mut();
    assert!(app.machine_totals(&short().machine));
    assert!(!app.machine_totals(&short().machine), "nothing new");
    assert!(app.machine_totals(&calm().machine));
}

#[test]
fn the_headlines_go_to_takes_no_press_after_another_takes_the_lead() {
    let (_dir, mut spaces, busy, _) = two_tabs(170);
    spaces.machine_read(busy.clone());
    let grid = screen(&spaces);
    let at = (0..grid.height())
        .find_map(|y| {
            let line = grid.row_text(y);
            let x = line.find("Go to Claude 1")?;
            Some((line[..x].chars().count() as u16 + 1, y))
        })
        .unwrap();
    let mut after = busy;
    let jobs = std::mem::take(&mut after.workspaces[1].sessions[0].jobs);
    after.workspaces[1].sessions[1].jobs = jobs;
    // The reading comes and no frame shows it before the press.
    spaces.machine_read(after);
    press(&mut spaces, at);
    assert!(spaces.layer.is_some(), "it went nowhere");
    assert_eq!(spaces.active, 0);
}

/// One process measured and one not: every number that leaves it out says so, and a session
/// whose work isn't known is named with no figure.
#[test]
fn a_machine_page_says_at_least_where_a_process_could_not_be_read() {
    for width in [170, 72] {
        let (_dir, mut spaces) = window(width);
        let mut busy = short();
        let harbor = &mut busy.workspaces[1];
        harbor.load.unknown = 1;
        harbor.load.cpu_unknown = 1;
        harbor.unknown = vec!["Claude 7".to_string()];
        busy.partial = true;
        busy.elsewhere = Load::default();
        spaces.machine_read(busy.clone());
        spaces.machine_read(busy);
        let grid = screen(&spaces);
        let line = |name: &str| grid.row_text(row(&spaces, name));
        let harbor = line("harbor");
        assert!(harbor.contains("at least 11.2 GB"), "{width}: {harbor}");
        assert!(harbor.contains("at least 41%"), "{width}: {harbor}");
        let claude = line("Claude 7");
        assert!(claude.contains("partial"), "{width}: {claude}");
        assert!(!claude.contains("GB"), "{width}: {claude}");
        let rest = line("Everything else");
        assert!(rest.contains("not known"), "{width}: {rest}");
    }
}

/// harbor as a reading gives it when its hosts couldn't be asked.
fn unread(mut busy: Busy, names: &[&str]) -> Busy {
    let harbor = &mut busy.workspaces[1];
    harbor.sessions.clear();
    harbor.unknown = names.iter().map(|name| name.to_string()).collect();
    harbor.partial = true;
    busy
}

#[test]
fn a_machine_row_held_while_it_cannot_be_read_is_not_said_to_have_ended() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    key(&mut spaces, Key::Down);
    key(&mut spaces, Key::Down);
    let y = row(&spaces, "Claude 1");
    spaces.machine_read(unread(short(), &["Claude 1", "Codex 1"]));
    let grid = screen(&spaces);
    let line = grid.row_text(y);
    assert!(line.contains("can’t be read now"), "{line}");
    assert!(!grid.text().contains("ended"), "{}", grid.text());
    assert!(
        !line.contains("7.6 GB") && !line.contains("Go to Tab"),
        "{line}"
    );
    spaces.machine_read(short());
    let line = screen(&spaces).row_text(y);
    assert!(
        line.contains("7.6 GB") && !line.contains("read now"),
        "{line}"
    );
}

#[test]
fn a_machine_list_says_it_may_be_incomplete_and_what_it_could_read() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    // A part that says so on its own row is not said over the whole list.
    busy.partial = true;
    spaces.machine_read(busy.clone());
    let text = screen(&spaces).text();
    assert!(!text.contains("may be incomplete"), "{text}");
    busy.gap = true;
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    assert!(text.contains("may be incomplete"), "{text}");
    assert!(text.contains("The most that could be read"), "{text}");
}

/// Opens harbor, where no job is left to open it, and picks its first row.
fn open_harbor(spaces: &mut Workspaces) {
    key(spaces, Key::Down);
    key(spaces, Key::Enter);
    key(spaces, Key::Down);
}

fn unknown_row(name: &str) -> Option<crate::above::machine_page::Key> {
    Some(crate::above::machine_page::Key::Unknown(
        PathBuf::from("/made-up/harbor"),
        name.to_string(),
    ))
}

#[test]
fn sessions_of_one_name_that_cannot_be_told_apart_are_one_row() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(unread(short(), &["Claude 7", "Claude 7"]));
    open_harbor(&mut spaces);
    let text = screen(&spaces).text();
    assert_eq!(text.matches("Claude 7, 2 of them").count(), 1, "{text}");
    assert_eq!(picked(&spaces), unknown_row("Claude 7"));
    key(&mut spaces, Key::Down);
    assert_eq!(
        picked(&spaces),
        Some(crate::above::machine_page::Key::Place(PathBuf::from(
            "/made-up/lantern"
        ))),
        "Down goes on to the next workspace"
    );
    spaces.machine_read(unread(short(), &["Claude 7"]));
    let text = screen(&spaces).text();
    assert!(
        text.contains("Claude 7") && !text.contains("of them"),
        "{text}"
    );
}

/// The job's row and the picture say the same of a CPU or a memory number that is a part, and
/// a workspace that is a part makes no part of a job measured whole.
#[test]
fn a_machine_picture_says_at_least_where_its_list_does() {
    for (cpu, unknown, partial) in [(1, 0, false), (0, 1, false), (0, 0, true)] {
        let (_dir, mut spaces) = window(170);
        let mut busy = short();
        let harbor = &mut busy.workspaces[1];
        harbor.partial = partial;
        let job = &mut harbor.sessions[0].jobs[0].load;
        job.cpu_unknown = cpu;
        job.unknown = unknown;
        spaces.machine_read(busy.clone());
        spaces.machine_read(busy);
        for (by, number, part) in [('m', "6.1 GB", unknown > 0), ('c', "31%", cpu > 0)] {
            key(&mut spaces, Key::Char(by));
            let grid = screen(&spaces);
            let said = format!("Claude 1 · at least {number}");
            assert_eq!(grid.text().contains(&said), part, "{by}: {}", grid.text());
            let line = grid.row_text(row(&spaces, "cargo test"));
            let said = format!("at least {number}");
            assert_eq!(line.contains(&said), part, "{by}: {line}");
        }
    }
}

#[test]
fn a_job_with_no_memory_reading_leaves_the_most_unproven() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    let load = &mut busy.workspaces[1].sessions[0].jobs[1].load;
    load.memory = None;
    load.cpu = None;
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    assert!(text.contains("The most that could be read"), "{text}");
}

#[test]
fn a_session_that_becomes_known_is_not_said_to_have_ended() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(unread(short(), &["Claude 1"]));
    open_harbor(&mut spaces);
    assert_eq!(picked(&spaces), unknown_row("Claude 1"));
    let y = row(&spaces, "Claude 1");
    spaces.machine_read(short());
    let grid = screen(&spaces);
    let line = grid.row_text(y);
    assert!(line.contains("has changed"), "{line}");
    assert!(!grid.text().contains("ended"), "{}", grid.text());
    assert!(!line.contains("Go to Tab"), "{line}");
}

#[test]
fn a_machine_list_stays_on_its_rows_when_it_may_be_incomplete() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    let y = row(&spaces, "Claude 1");
    let mut part = short();
    part.partial = true;
    spaces.machine_read(part.clone());
    assert_eq!(row(&spaces, "Claude 1"), y);
    spaces.machine_read(short());
    assert_eq!(row(&spaces, "Claude 1"), y);
    // Down to the end of a short window, the row picked is in view.
    spaces.handle(Event::Resize(170, 18));
    spaces.machine_read(part);
    for _ in 0..20 {
        key(&mut spaces, Key::Down);
    }
    let text = screen(&spaces).text();
    assert!(text.contains("Everything else"), "{text}");
}

#[test]
fn a_machine_page_drops_old_numbers_when_no_reading_comes() {
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(short());
    key(&mut spaces, Key::Down);
    let layer = spaces.layer.as_mut().unwrap();
    layer
        .machine_page
        .fail("Nothing has been read for 6 seconds.");
    let text = screen(&spaces).text();
    assert!(
        text.contains("This machine can’t be read. Nothing has been"),
        "{text}"
    );
    assert!(!text.contains("GB") && !text.contains("Looking"), "{text}");
    assert_eq!(picked(&spaces), None);
    spaces.machine_read(short());
    let text = screen(&spaces).text();
    assert!(
        text.contains("Claude 1") && !text.contains("can’t be read"),
        "{text}"
    );
}

#[test]
fn machine_shows_vitrines_resident_ram_and_the_two_mac_totals_separately() {
    use crate::machine::{BoxKind, LinuxBox, MacRam};
    use cellix_components::machine_page::{Page, areas, cells};
    let mut busy = calm();
    busy.workspaces.clear();
    busy.machine.memory_free = Some(gib(6.3));
    busy.machine.mac_ram = Some(MacRam {
        active_wired: gib(13.4),
        free: gib(2.6),
        compressed: gib(6.5),
    });
    busy.memory_is = MemoryIs::Footprint;
    busy.boxes = vec![LinuxBox {
        id: ProcId {
            pid: 40,
            started: 1,
        },
        kind: BoxKind::Vitrine,
        tie: None,
        load: Load {
            resident: Some(gib(6.7)),
            ..load(26.5, 2.0)
        },
    }];
    busy.elsewhere = Load {
        resident: Some(gib(9.8)),
        unknown: 208,
        ..load(20.0, 14.0)
    };
    let mut page = Page::default();
    page.take(busy.clone(), false, std::time::Instant::now());
    let (whole, chart) = areas(&page, &busy).unwrap();
    let vm = chart.iter().find(|a| a.name == "Vitrine").unwrap();
    assert_eq!(vm.value, gib(6.7) as f64);
    assert_eq!(whole, (gib(6.7) + gib(9.8)) as f64);
    assert_eq!(vm.said, "6.7 GB");
    let row_of = |name: &str| page.lines().iter().find(|line| line.name == name).unwrap();
    assert_eq!(cells(row_of("Vitrine"), 10, false).0, "6.7 GB");
    assert_eq!(
        cells(row_of("Everything else"), 10, false).0,
        "at least 9.8 GB"
    );
    let (_dir, mut spaces) = window(170);
    spaces.machine_read(busy);
    let text = screen(&spaces).text();
    for words in [
        "25.7 GB used",
        "6.3 GB free or cached",
        "13.4 GB used (active + wired)",
        "18.6 GB available",
        "2.6 GB free",
        "26.5 GB footprint",
        "host RAM",
    ] {
        assert!(text.contains(words), "missing {words} in {text}");
    }
    assert!(!text.contains("add up to more"), "{text}");
}

#[test]
fn machine_orders_workspaces_and_jobs_by_resident_ram_even_when_footprints_disagree() {
    use cellix_components::machine_page::{Page, most};
    let mut busy = short();
    busy.memory_is = MemoryIs::Footprint;
    let harbor = &mut busy.workspaces[1];
    harbor.load.resident = Some(gib(3.0));
    harbor.sessions[0].jobs[0].load.resident = Some(gib(0.5));
    assert_eq!(most(&busy).unwrap().2.words, "language server");
    let mut page = Page::default();
    page.take(busy, false, std::time::Instant::now());
    assert_eq!(page.lines()[0].name, "lantern");
    page.order_by(true);
    assert_eq!(page.lines()[0].name, "harbor");
}

#[test]
fn a_machine_charged_over_its_size_says_so_and_what_is_in_memory() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    let harbor = &mut busy.workspaces[1];
    harbor.load = load(29.0, 41.0);
    let job = &mut harbor.sessions[0].jobs[0].load;
    *job = load(23.9, 31.0);
    job.resident = Some(gib(2.7));
    busy.elsewhere.memory = None;
    // As Linux counts it, the reason is another.
    let linux = busy.clone();
    busy.memory_is = MemoryIs::Footprint;
    spaces.machine_read(busy);
    let grid = screen(&spaces);
    let text = grid.text();
    let said = "These sizes add up to more than the 27.5 GB in use: they can include compressed or swapped memory.";
    assert!(text.contains(said), "{text}");
    let rest = grid.row_text(row(&spaces, "Everything else"));
    assert!(rest.contains("not known"), "{rest}");
    let job = grid.row_text(row(&spaces, "cargo test"));
    assert!(
        job.contains("23.9 GB footprint") && job.contains("2.7 GB"),
        "{job}"
    );
    let most = "2.7 GB, 23.9 GB footprint";
    assert!(text.contains(most), "{text}");
    spaces.machine_read(linux);
    let text = screen(&spaces).text();
    let said = "These sizes add up to more than the 27.5 GB in use: memory that programs share can be counted more than once.";
    assert!(text.contains(said), "{text}");
    assert!(!text.contains("swapped"), "{text}");
}

#[test]
fn a_machine_row_that_is_a_part_says_no_exact_amount_in_memory() {
    let (_dir, mut spaces) = window(170);
    let mut busy = short();
    let harbor = &mut busy.workspaces[1];
    harbor.partial = true;
    harbor.load = load(29.0, 41.0);
    harbor.load.resident = Some(gib(3.4));
    harbor.sessions[0].jobs[0].load = load(23.9, 31.0);
    harbor.sessions[0].jobs[0].load.resident = Some(gib(2.7));
    spaces.machine_read(busy);
    let grid = screen(&spaces);
    let place = grid.row_text(row(&spaces, "harbor"));
    assert!(place.contains("at least 3.4 GB"), "{place}");
    assert!(!place.contains("footprint"), "{place}");
    let job = grid.row_text(row(&spaces, "cargo test"));
    assert!(
        job.contains("23.9 GB footprint") && job.contains("2.7 GB"),
        "{job}"
    );
}

/// Machine opened, with its rows read.
fn machine_opens(spaces: &mut Workspaces) {
    spaces.app_mut().run(Command::ShowMachine);
    let began = std::time::Instant::now();
    loop {
        spaces.poll();
        if has_numbers(spaces) {
            return;
        }
        assert!(began.elapsed() < LONG, "{}", screen(spaces).text());
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Machine shut by its keys: the first Escape lets go of the row that's picked.
fn machine_shuts(spaces: &mut Workspaces) {
    key(spaces, Key::Esc);
    if spaces.layer.is_some() {
        key(spaces, Key::Esc);
    }
    assert!(spaces.layer.is_none());
}

/// Asks about harbor's `cargo test` and says Stop, as a person does who has seen the question.
fn stops_the_test(spaces: &mut Workspaces) {
    ask_about_the_test(spaces);
    seen(spaces);
    answer_stop(spaces);
    assert_eq!(spaces.job_stop, None, "the window took it");
}

type Told = std::sync::mpsc::Receiver<(crate::machine::Wanted, &'static str)>;

/// Has the window's stops send nothing, on the machine `read` gives: each waits for the sender to
/// let it on, and says what became of its order. The job numbered 10 runs on, and any other ends.
fn stops_stand_in(
    spaces: &mut Workspaces,
    read: fn() -> Busy,
    at_once: bool,
) -> (Told, std::sync::mpsc::Sender<()>) {
    stops_that(spaces, read, at_once, |id| match id.pid {
        10 => how_they_are(&[], &[10]),
        pid => how_they_are(&[pid], &[]),
    })
}

/// These have ended, and those run.
fn how_they_are(ended: &[u32], runs: &[u32]) -> crate::machine::After {
    let id = |pid: &u32| ProcId {
        pid: *pid,
        started: 1,
    };
    crate::machine::After {
        ended: ended.iter().map(id).collect(),
        runs: runs.iter().map(id).collect(),
        unknown: Vec::new(),
    }
}

/// `stops_stand_in`, where `how` says how what was asked is.
fn stops_that(
    spaces: &mut Workspaces,
    read: fn() -> Busy,
    at_once: bool,
    how: impl Fn(ProcId) -> crate::machine::After + Send + Sync + 'static,
) -> (Told, std::sync::mpsc::Sender<()>) {
    use std::sync::{Mutex, mpsc::channel};
    let ((tell, told), (go, wait)) = (channel(), channel::<()>());
    let (tell, wait) = (Mutex::new(tell), Mutex::new(wait));
    let watch = crate::machine::Watch::by(move |_| read());
    spaces.watch = Some(watch.that_stops(
        at_once,
        move || {
            let _ = wait.lock().unwrap().recv();
        },
        move |wanted, came| {
            let _ = tell.lock().unwrap().send((wanted, came));
        },
        how,
    ));
    (told, go)
}

/// The window's own way from the answer to what's said of it. What's wanted is by the question's
/// number, though a later reading has another. While one is under way a second isn't begun, also
/// where Machine was shut and opened again between them.
#[test]
fn a_stop_goes_by_the_question_shown_and_one_at_a_time() {
    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    let (told, go) = stops_stand_in(&mut spaces, short, true);
    machine_opens(&mut spaces);

    ask_about_the_test(&mut spaces);
    seen(&mut spaces);
    let mut later = short();
    let job = &mut later.workspaces[1].sessions[0].jobs[0];
    job.stop = Some(Stop::Ends(Ends {
        offer: 8,
        ..ends(&["zsh", "cargo", "git"])
    }));
    spaces.machine_read(later);
    seen(&mut spaces);
    answer_stop(&mut spaces);
    assert!(spaces.soon(), "the window keeps its time");

    for shut in [false, true] {
        if shut {
            machine_shuts(&mut spaces);
        } else {
            // As opened anew, so its rows are walked from the top.
            spaces.layer = None;
            spaces.poll();
        }
        machine_opens(&mut spaces);
        stops_the_test(&mut spaces);
        let said = spaces.app().message_for_test();
        assert_eq!(
            said, "Not sent: cargo test, harbor. Another stop is under way.",
            "{shut}"
        );
        assert_eq!(spaces.stoppings.len(), 1);
    }

    go.send(()).unwrap();
    let (wanted, came) = told.recv_timeout(LONG).unwrap();
    assert_eq!(came, "sent");
    let (_, socket, id, offer) = the_test().unwrap();
    assert_eq!((wanted.socket, wanted.id), (socket, id));
    assert_eq!((wanted.offer, offer), (7, 7), "the question's, not 8");
    // Told whatever is up by then.
    machine_shuts(&mut spaces);
    let began = std::time::Instant::now();
    while !spaces.stoppings.is_empty() {
        assert!(began.elapsed() < LONG);
        std::thread::sleep(Duration::from_millis(5));
        spaces.poll();
    }
    let said = spaces.app().message_for_test();
    assert_eq!(
        said,
        "Still runs: cargo test, harbor. 1 asked to end: 1 still runs."
    );
    assert_eq!(
        notes(&spaces),
        ["Still runs: cargo test, harbor"],
        "one of the job"
    );
    assert!(told.try_recv().is_err(), "the other two were never begun");

    // And the next one is begun.
    machine_opens(&mut spaces);
    stops_the_test(&mut spaces);
    go.send(()).unwrap();
    assert_eq!(told.recv_timeout(LONG).unwrap().1, "sent");
}

/// The last workspace goes, and the window with it: a stop that wasn't sent is taken back before
/// that workspace keeps what it must, which can take long, and with the window still there
/// (codex-review on 3f73e3d31, 1).
#[test]
fn a_window_that_goes_takes_its_stop_back_before_it_keeps_anything() {
    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    let (told, go) = stops_stand_in(&mut spaces, short, false);
    machine_opens(&mut spaces);
    stops_the_test(&mut spaces);
    assert_eq!(spaces.stoppings.len(), 1);
    machine_shuts(&mut spaces);
    spaces.poll();
    assert_eq!(spaces.stoppings.len(), 1, "a page that's shut takes none");

    let came = std::rc::Rc::new(std::cell::Cell::new(None));
    let says = came.clone();
    spaces.at_finish = Some(Box::new(move || {
        go.send(()).unwrap();
        says.set(Some(told.recv_timeout(LONG).unwrap().1));
    }));
    spaces.space_mut().run(Command::Quit);
    spaces.settle();
    assert!(spaces.quit && spaces.list.is_empty());
    assert_eq!(came.get(), Some("taken back"));
}

/// As the window's loop ends with its workspaces still there, on a hang-up or an error.
#[test]
fn a_loop_that_ends_takes_its_stops_back() {
    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    let (told, go) = stops_stand_in(&mut spaces, short, false);
    machine_opens(&mut spaces);
    stops_the_test(&mut spaces);
    spaces.take_stops_back();
    go.send(()).unwrap();
    assert_eq!(told.recv_timeout(LONG).unwrap().1, "taken back");
    assert_eq!(spaces.list.len(), 1);
}

/// `short`, with a `cargo test` in lantern too.
fn two_tests() -> Busy {
    let mut busy = short();
    let other = job(77, "cargo test", 60, 1.0, 5.0);
    let mut held = agent("Claude 2", "claude", 2.0, 6.0, vec![other]);
    held.socket = "/made-up/Claude 2.sock".into();
    busy.workspaces[2].sessions.push(held);
    busy
}

/// Two stops are told of in the same turn, one a job that runs on: that one stays in
/// Notifications, with its workspace, till the person dismisses it, whatever has the status row
/// since (codex-review on 3f73e3d31 and 8bbbf0d5d, 2).
#[test]
fn a_job_that_runs_on_stays_in_notifications_beside_one_that_ended() {
    let (_dir, mut spaces) = window(170);
    key(&mut spaces, Key::Esc);
    let (told, go) = stops_stand_in(&mut spaces, two_tests, true);
    machine_opens(&mut spaces);
    for pid in [10, 77] {
        spaces.use_layer_hit(super::LayerHit::AskStop(ProcId { pid, started: 1 }));
        seen(&mut spaces);
        answer_stop(&mut spaces);
        go.send(()).unwrap();
        assert_eq!(told.recv_timeout(LONG).unwrap().1, "sent");
        let began = std::time::Instant::now();
        // Nothing is polled till both are over.
        while !spaces.stoppings.last().unwrap().0.over() {
            assert!(began.elapsed() < LONG);
            std::thread::sleep(Duration::from_millis(1));
        }
    }
    assert_eq!(spaces.stoppings.len(), 2);
    assert!(spaces.poll_stops(crate::machine::Moment::now()));
    assert!(spaces.stoppings.is_empty(), "both in one turn");
    let runs = "Still runs: cargo test, harbor";
    let text = screen(&spaces).text();
    assert!(text.contains(&format!("{runs}. 1 asked to end")), "{text}");

    // The status row says something else since, and Notifications has it still.
    spaces
        .space()
        .say("Ended: cargo test, lantern. The process asked has ended.");
    press_on_tab(&mut spaces, "Notifications");
    seen(&mut spaces);
    let text = screen(&spaces).text();
    assert!(text.contains(runs), "{text}");
    assert!(text.contains("1 asked to end: 1 still runs."), "{text}");
    // It's nothing that waits on the person, and Clear finished leaves it.
    let rows = spaces.waiting();
    let [row] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert!(!row.item.kind.needs_you() && !row.item.clears());
    spaces.use_layer_hit(super::LayerHit::ClearFinished);
    assert_eq!(spaces.waiting().len(), 1);

    let named = crate::above::Row::of(row);
    spaces.use_layer_hit(super::LayerHit::Attend(named.clone()));
    assert_eq!(spaces.layer.as_ref().map(|l| l.tab), Some(Tab::Machine));
    assert_eq!(spaces.waiting().len(), 1, "a press leaves it");
    spaces.use_layer_hit(super::LayerHit::Dismiss(named));
    assert!(spaces.waiting().is_empty());
}

/// What Notifications says of stops, newest first.
fn notes(spaces: &Workspaces) -> Vec<String> {
    (spaces.waiting().into_iter())
        .map(|row| row.item.title)
        .collect()
}

/// The `nth` stop the window was asked for, of harbor's `cargo test`.
fn stopped(nth: u64, containers: bool) -> super::Stopped {
    let (folder, socket, id, _) = the_test().unwrap();
    super::Stopped {
        words: "cargo test".to_string(),
        folder,
        job: (id, socket),
        nth,
        containers,
    }
}

fn came(ended: &[u32], runs: &[u32]) -> crate::machine::Came {
    crate::machine::Came::Asked {
        after: how_they_are(ended, runs),
        skipped: Vec::new(),
        gone: Vec::new(),
    }
}

/// The first stop has sent and still looks when a second one ends the same job. What the first
/// says after that, that it runs, is old: it brings no note back and isn't on the status row,
/// told in a later turn or in the same (codex-review on bc2b2cf35, 1).
#[test]
fn a_stop_that_is_told_of_late_brings_nothing_back() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, mpsc::channel};
    for one_turn in [false, true] {
        let (_dir, mut spaces) = window(170);
        key(&mut spaces, Key::Esc);
        let ((tell, looks), (let_go, held)) = (channel(), channel::<()>());
        let (tell, held) = (Mutex::new(tell), Mutex::new(held));
        let first = AtomicBool::new(true);
        let (told, go) = stops_that(&mut spaces, short, true, move |_| {
            if !first.swap(false, Ordering::SeqCst) {
                return how_they_are(&[10], &[]);
            }
            tell.lock().unwrap().send(()).unwrap();
            let _ = held.lock().unwrap().recv();
            how_they_are(&[], &[10])
        });
        let over = |spaces: &Workspaces, at: usize| {
            let began = std::time::Instant::now();
            while !spaces.stoppings[at].0.over() {
                assert!(began.elapsed() < LONG);
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        machine_opens(&mut spaces);
        for nth in [0, 1] {
            let id = the_test().unwrap().2;
            spaces.use_layer_hit(super::LayerHit::AskStop(id));
            seen(&mut spaces);
            answer_stop(&mut spaces);
            go.send(()).unwrap();
            assert_eq!(told.recv_timeout(LONG).unwrap().1, "sent");
            if nth == 0 {
                // It has sent, so the next may begin.
                looks.recv_timeout(LONG).unwrap();
            }
        }
        assert_eq!(spaces.stoppings.len(), 2, "the second was begun");
        over(&spaces, 1);
        let ended = "Ended: cargo test, harbor. The process asked has ended.";
        if !one_turn {
            assert!(spaces.poll_stops(crate::machine::Moment::now()));
            assert_eq!(spaces.stoppings.len(), 1);
            assert_eq!(spaces.app().message_for_test(), ended);
            assert!(notes(&spaces).is_empty());
            spaces.space().say("something since");
        }
        let_go.send(()).unwrap();
        over(&spaces, 0);
        assert!(spaces.poll_stops(crate::machine::Moment::now()));
        assert!(spaces.stoppings.is_empty());
        assert!(notes(&spaces).is_empty(), "one turn: {one_turn}");
        let said = if one_turn { ended } else { "something since" };
        assert_eq!(spaces.app().message_for_test(), said);
    }
}

/// What a stop left open stays said till a later one says how that very process is. One that ended
/// the job's top alone knows nothing of a child, nor of a container.
#[test]
fn a_later_stop_settles_only_what_it_knows_of() {
    use crate::machine::{Came, Nothing};
    let (_dir, mut spaces) = window(170);
    let runs = "Still runs: cargo test, harbor";
    // The top and its child run on, and the next stop finds the top alone.
    spaces.tell_came(vec![(stopped(1, false), came(&[], &[10, 11]))]);
    spaces.tell_came(vec![(stopped(2, false), came(&[10], &[]))]);
    let rows = spaces.waiting();
    let [row] = &rows[..] else {
        panic!("{rows:?}");
    };
    assert_eq!(row.item.title, runs);
    // Its words go by what's known since.
    assert_eq!(row.item.detail, "2 asked to end: 1 ended, 1 still runs.");
    // The child is a job of its own by now, and ends.
    let mut child = stopped(3, false);
    child.job.0.pid = 11;
    spaces.tell_came(vec![(child, came(&[11], &[]))]);
    assert!(notes(&spaces).is_empty());

    // The next stop saw both, and the child had ended before it could be asked: that's known, and
    // it isn't among those asked.
    let (_dir, mut spaces) = window(170);
    spaces.tell_came(vec![(stopped(1, false), came(&[], &[10, 11]))]);
    let saw_both = Came::Asked {
        after: how_they_are(&[10], &[]),
        skipped: Vec::new(),
        gone: how_they_are(&[11], &[]).ended,
    };
    spaces.tell_came(vec![(stopped(2, false), saw_both)]);
    assert!(notes(&spaces).is_empty());
    let ended = "Ended: cargo test, harbor. The process asked has ended.";
    assert_eq!(spaces.app().message_for_test(), ended);

    // A container it started isn't a process of the job: only the person can settle that.
    let (_dir, mut spaces) = window(170);
    spaces.tell_came(vec![(stopped(1, true), came(&[10, 12], &[]))]);
    spaces.tell_came(vec![(stopped(2, false), came(&[10], &[]))]);
    assert_eq!(notes(&spaces), ["Ended: cargo test, harbor"]);
    let detail = &spaces.waiting()[0].item.detail;
    assert!(detail.ends_with("A container it started can still run."));

    // Nor is it known what one may have asked that never said so.
    let (_dir, mut spaces) = window(170);
    spaces.tell_came(vec![(stopped(1, false), Came::Unsure)]);
    spaces.tell_came(vec![(stopped(2, false), came(&[10], &[]))]);
    assert_eq!(notes(&spaces), ["Not known: cargo test, harbor"]);

    // The same said again is said once, and gone with the person's ×.
    let (_dir, mut spaces) = window(170);
    spaces.tell_came(vec![(stopped(1, false), came(&[], &[10]))]);
    spaces.tell_came(vec![(stopped(3, false), came(&[], &[10]))]);
    assert_eq!(notes(&spaces), [runs]);
    let named = crate::above::Row::of(&spaces.waiting()[0]);
    spaces.use_layer_hit(super::LayerHit::Dismiss(named));
    assert!(notes(&spaces).is_empty(), "the one before it stays settled");
    spaces.tell_came(vec![(stopped(2, false), came(&[], &[10]))]);
    assert!(notes(&spaces).is_empty(), "and one told of late");
    spaces.tell_came(vec![(stopped(4, false), Came::Nothing(Nothing::Late))]);
    assert_eq!(notes(&spaces), ["Not sent: cargo test, harbor"]);
}

/// A stop that sent nothing says so, and silences none that did.
#[test]
fn a_stop_that_sent_nothing_silences_none_that_did() {
    use crate::machine::{Came, Nothing};
    let ended = "Ended: cargo test, harbor. The process asked has ended.";
    for why in [Nothing::Busy, Nothing::Refused, Nothing::Late] {
        let (_dir, mut spaces) = window(170);
        spaces.tell_came(vec![
            (stopped(1, false), came(&[10], &[])),
            (stopped(2, false), Came::Nothing(why)),
        ]);
        assert_eq!(spaces.app().message_for_test(), ended, "{why:?}");
        assert!(notes(&spaces).is_empty(), "{why:?}");

        // The second was refused while the first still looked, which is told of after it.
        let (_dir, mut spaces) = window(170);
        spaces.tell_came(vec![(stopped(2, false), Came::Nothing(why))]);
        assert_eq!(notes(&spaces), ["Not sent: cargo test, harbor"]);
        spaces.tell_came(vec![(stopped(1, false), came(&[10], &[]))]);
        assert_eq!(spaces.app().message_for_test(), ended, "{why:?}");
        assert!(notes(&spaces).is_empty(), "{why:?}");

        let (_dir, mut spaces) = window(170);
        spaces.tell_came(vec![(stopped(1, false), came(&[], &[10]))]);
        spaces.tell_came(vec![(stopped(2, false), Came::Nothing(why))]);
        assert_eq!(notes(&spaces), ["Still runs: cargo test, harbor"]);
        // Dismissed, it doesn't bring up the one it hid; a new one is news.
        let named = crate::above::Row::of(&spaces.waiting()[0]);
        spaces.use_layer_hit(super::LayerHit::Dismiss(named));
        assert!(notes(&spaces).is_empty(), "{why:?}");
        spaces.tell_came(vec![(stopped(3, false), Came::Nothing(why))]);
        assert_eq!(notes(&spaces), ["Not sent: cargo test, harbor"]);
    }
    // One that found the job ended does settle that it ran.
    let (_dir, mut spaces) = window(170);
    spaces.tell_came(vec![(stopped(1, false), came(&[], &[10]))]);
    spaces.tell_came(vec![(stopped(2, false), Came::Nothing(Nothing::Ended))]);
    assert!(notes(&spaces).is_empty());
}

/// A narrow window cuts the end of what came of a stop, never the verdict.
#[test]
fn a_narrow_row_begins_with_the_verdict() {
    let (_dir, mut spaces) = window(60);
    let mut of = stopped(1, true);
    of.words = "cargo test --workspace --no-fail-fast -- a_long_name_of_a_test".to_string();
    spaces.tell_came(vec![(of, came(&[12], &[10, 11]))]);
    let text = screen(&spaces).text();
    assert!(text.contains("Still runs: cargo test"), "{text}");
}

/// A real state terminal, through the in-process pipe. Only the server
/// has a reader. Its order sink cannot signal any process.
struct Terminal {
    dir: tempfile::TempDir,
    spaces: Workspaces,
    core: std::rc::Rc<std::cell::RefCell<crate::server::Core>>,
    orders: std::sync::mpsc::Receiver<crate::machine::Wanted>,
}

impl Terminal {
    fn new(width: u16) -> Self {
        use crate::client::{OFFER_STATE, Remote, Space};
        use std::{cell::RefCell, rc::Rc};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("harbor");
        let target = dir.path().join("other");
        std::fs::create_dir(&root).unwrap();
        std::fs::create_dir(&target).unwrap();
        let mut busy = short();
        busy.workspaces[1].folder = target;
        let mut app = App::new(root.clone(), (width, 44));
        let file = root.join("underneath.rs");
        std::fs::write(&file, "fn underneath() {}").unwrap();
        app.open(&file).unwrap();
        app.machine_totals(&busy.machine);
        let mut core = crate::server::Core::new(app, None);
        let (sent, orders) = std::sync::mpsc::channel();
        let watch = crate::machine::Watch::by(move |_| busy.clone()).that_stops(
            false,
            || {},
            move |wanted, how| {
                assert_eq!(how, "sent");
                sent.send(wanted).unwrap();
            },
            |id| crate::machine::After {
                runs: vec![id],
                ..Default::default()
            },
        );
        core.feed_machine(watch, |_| Some(1));
        let core = Rc::new(RefCell::new(core));
        let held = core.clone();
        let start: Starter = Box::new(move |root, size| {
            if root.ends_with("other") {
                return Workspace {
                    space: App::new(root, size).into(),
                    server: None,
                };
            }
            let display = cellix_wire::Display {
                cols: size.0,
                rows: size.1,
                ..Default::default()
            };
            OFFER_STATE.with(|offer| offer.set(true));
            let remote = Remote::in_process(held.clone(), &display);
            OFFER_STATE.with(|offer| offer.set(false));
            Workspace {
                space: Space::Remote(Box::new(remote.unwrap())),
                server: None,
            }
        });
        let mut spaces = Workspaces::new((width, 44), "dev-box".into(), start);
        spaces.open(root);
        let mut terminal = Self {
            dir,
            spaces,
            core,
            orders,
        };
        terminal.until(|spaces| spaces.space().state_sign().is_some());
        assert_eq!(terminal.core.borrow().state_clients(), 1);
        terminal
    }

    fn until(&mut self, done: impl Fn(&Workspaces) -> bool) {
        let start = std::time::Instant::now();
        loop {
            self.spaces.poll();
            let grid = screen(&self.spaces);
            self.spaces.presented();
            if done(&self.spaces) {
                break;
            }
            assert!(start.elapsed() < LONG, "{}", grid.text());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn open(&mut self) {
        self.spaces.space_mut().run(Command::ShowMachine);
        self.until(has_numbers);
    }
}

#[test]
fn state_machine_covers_the_editor_cursor_and_restores_it_on_close() {
    let mut terminal = Terminal::new(170);
    let editor = screen(&terminal.spaces);
    assert!(editor.cursor.is_some() || editor.caret.is_some());
    terminal.open();
    let page = screen(&terminal.spaces);
    assert!(page.cursor.is_none() && page.caret.is_none() && !page.blinks());
    key(&mut terminal.spaces, Key::Esc);
    terminal.until(|s| s.layer.is_none());
    let editor = screen(&terminal.spaces);
    assert!(editor.cursor.is_some() || editor.caret.is_some());
}

#[test]
fn state_machine_terminal_draws_the_frame_list_at_40_and_88_columns() {
    for width in [40, 88] {
        let mut terminal = Terminal::new(width);
        terminal.open();
        let (_dir, mut frames) = window(width);
        let mut busy = short();
        busy.workspaces[1].folder = terminal.dir.path().join("other");
        frames.machine_read(busy);
        let expected = screen(&frames);
        let actual = screen(&terminal.spaces);
        for y in 2..frames.layer_area().h {
            assert_eq!(
                actual.row_text(y),
                expected.row_text(y),
                "width {width}, row {y}"
            );
        }
        assert_eq!(terminal.core.borrow().grid_draws(), 0);
    }
}

#[test]
fn state_machine_terminal_sign_opens_the_layer_and_go_to_tab_uses_the_shown_session() {
    let mut terminal = Terminal::new(170);
    let at = terminal.spaces.open(terminal.dir.path().join("other"));
    let other = &mut terminal.spaces.list[at].space;
    let target = other.tab_for("Claude Code", "s1");
    other.tab_for("Codex", "s2");
    other.keep_tab_as_for_test(target, "Claude 1");
    terminal.spaces.switch(0);
    terminal.until(|s| s.space().state_sign().is_some());
    let sign = terminal.spaces.space().state_sign().unwrap();
    let y = terminal.spaces.app_size().1 - 1;
    press(&mut terminal.spaces, (sign.0 + 1, y));
    terminal.until(has_numbers);
    let button = in_list(&terminal.spaces, "Go to Tab");
    press(&mut terminal.spaces, button);
    terminal.until(|s| s.layer.is_none());
    assert_eq!(terminal.spaces.active, at);
    assert_eq!(terminal.spaces.space().front_tab_for_test(), Some(target));
}

#[test]
fn state_machine_terminal_cancels_a_gesture_across_a_reflow_and_a_press_before_repaint() {
    let mut terminal = Terminal::new(170);
    terminal.open();
    let spaces = &mut terminal.spaces;
    let at = in_list(spaces, "Stop");
    mouse(spaces, MouseKind::Left, at);
    spaces.handle(Event::Resize(145, 44));
    spaces.handle(Event::Resize(170, 44));
    mouse(spaces, MouseKind::Up, at);
    for _ in 0..10 {
        spaces.poll();
    }
    assert!(!spaces.asked_on_machine());
    let at = in_list(spaces, "Stop");
    // A replacement with the same pid is already applied but has not been
    // drawn. A press here cannot ask about either process.
    let mut next = short();
    next.workspaces[1].sessions[0].jobs[0].id.started = 2;
    let client = spaces.space_mut().machine_client().unwrap();
    client.machine.revision += 1;
    client.machine.sample = Some(Box::new(cellix_wire::machine::Sample {
        generation: client.machine.generation,
        revision: client.machine.revision,
        reading: Ok(next),
    }));
    spaces.poll();
    press(spaces, at);
    for _ in 0..10 {
        spaces.poll();
    }
    assert!(!spaces.asked_on_machine());
    assert!(terminal.orders.try_recv().is_err());
}

#[test]
fn state_machine_terminal_waits_for_the_presented_question_and_relayed_stop_result() {
    let mut terminal = Terminal::new(170);
    terminal.open();
    let at = in_list(&terminal.spaces, "Stop");
    press(&mut terminal.spaces, at);
    terminal.until(|s| s.asked_on_machine());
    assert!(screen(&terminal.spaces).text().contains("Keep Running"));
    assert!(terminal.orders.try_recv().is_err());
    std::thread::sleep(crate::app::DIALOG_ARM + Duration::from_millis(30));
    answer_stop(&mut terminal.spaces);
    terminal.until(|s| !s.stops_told.is_empty());
    let wanted = terminal.orders.recv_timeout(LONG).unwrap();
    assert_eq!(
        (wanted.id, wanted.offer),
        (
            ProcId {
                pid: 10,
                started: 1
            },
            7
        )
    );
    assert_eq!(notes(&terminal.spaces), ["Still runs: cargo test, other"]);
    assert!(screen(&terminal.spaces).text().contains("Still runs"));
}

/// A reading that comes while the button is held, and one before the server answers, leave the
/// press alone: its row is still the one that was pressed.
#[test]
fn state_machine_terminal_keeps_a_press_that_a_new_reading_crossed() {
    let mut terminal = Terminal::new(170);
    terminal.open();
    let at = in_list(&terminal.spaces, "Stop");
    let reading = |spaces: &mut Workspaces| {
        let client = spaces.space_mut().machine_client().unwrap();
        client.machine.revision
    };
    let was = reading(&mut terminal.spaces);
    mouse(&mut terminal.spaces, MouseKind::Left, at);
    let start = std::time::Instant::now();
    while reading(&mut terminal.spaces) == was {
        assert!(start.elapsed() < LONG, "no other reading came");
        terminal.until(|_| true);
        std::thread::sleep(Duration::from_millis(5));
    }
    terminal.until(|_| true);
    mouse(&mut terminal.spaces, MouseKind::Up, at);
    terminal.until(|s| s.asked_on_machine());
    assert!(screen(&terminal.spaces).text().contains("Keep Running"));
    assert!(terminal.orders.try_recv().is_err(), "nothing ends unasked");
}

#[test]
fn state_machine_scroll_follows_a_surviving_row_and_tracks_only_a_followed_tail() {
    let mut terminal = Terminal::new(88);
    terminal.open();
    let spaces = &mut terminal.spaces;
    let mut busy = calm();
    busy.workspaces = (0..100)
        .map(|i| place(&format!("place-{i:03}"), 0.1, 1.0, vec![]))
        .collect();
    spaces.machine_read(busy.clone());
    spaces.scroll_layer(53);
    let first = |spaces: &Workspaces| {
        let grid = screen(spaces);
        (2..grid.height())
            .find_map(|y| {
                let text = grid.row_text(y);
                text.contains("place-").then_some(text)
            })
            .unwrap()
    };
    let row = first(spaces);
    busy.workspaces.insert(0, place("before", 1.0, 1.0, vec![]));
    spaces.machine_read(busy.clone());
    assert_eq!(first(spaces), row);
    spaces.scroll_layer(1000);
    let bottom = spaces.layer.as_ref().unwrap().top();
    busy.workspaces.push(place("after", 0.1, 1.0, vec![]));
    spaces.machine_read(busy);
    assert_eq!(spaces.layer.as_ref().unwrap().top(), bottom + 1);
}
