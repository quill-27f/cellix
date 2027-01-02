//! The tree's folders and the workspace's question on the state route (#115 step 4, wire
//! 1.16), through the real codec: what a window that opens a folder is sent, what it costs,
//! what the server keeps once it closes it, and a question reaching every window and going
//! from all of them once one answers.

use std::time::Duration;

use super::*;
use cellix_components::state::Replica;
use cellix_wire::state::{Action, Lines, ObjectId, Question, TREE, Watch};
use cellix_wire::{ClientConn, Display, Pipe};

/// A state client without a window: what it holds, and the bytes each way, plain and as a
/// remote link's stream sends them.
struct Raw {
    conn: ClientConn,
    replica: Replica,
    serial: u64,
    generation: u32,
    up: [usize; 2],
    down: [usize; 2],
    streams: (cellix_wire::Encoder, cellix_wire::Encoder),
    problems: Vec<String>,
    replies: Vec<cellix_wire::state::Reply>,
}

fn bytes<T: cellix_wire::Message>(msg: &T, stream: &mut cellix_wire::Encoder) -> [usize; 2] {
    let (mut plain, mut remote) = (Vec::new(), Vec::new());
    cellix_wire::write(&mut plain, msg, false).unwrap();
    stream.write(&mut remote, msg, true).unwrap();
    [plain.len(), remote.len()]
}

impl Raw {
    fn attach(core: &mut Core) -> Self {
        Self::attach_at(core, cellix_wire::MINOR)
    }

    /// A client of an older minor, which offers state but reads fewer kinds.
    fn attach_at(core: &mut Core, minor: u16) -> Self {
        let (server, conn) = Pipe::pair();
        Self::attach_over(core, server, conn, minor)
    }

    /// The same over a connection of the test's own.
    fn attach_over(
        core: &mut Core,
        server: cellix_wire::ServerConn,
        mut conn: ClientConn,
        minor: u16,
    ) -> Self {
        conn.send(&ClientMsg::Hello(Hello {
            major: cellix_wire::MAJOR,
            minor,
            version: "test".into(),
            client: ClientKind::Test,
            runtime: None,
            display: Display {
                cols: 80,
                rows: 24,
                ..Display::default()
            },
            caps: Caps {
                regions: true,
                state: cellix_wire::state::VERSION,
                ..Caps::default()
            },
        }))
        .unwrap();
        core.connect(server).unwrap();
        let (mut up, mut down) = (
            cellix_wire::Encoder::default(),
            cellix_wire::Encoder::default(),
        );
        up.enable_grid_history();
        down.enable_grid_history();
        Self {
            conn,
            replica: Replica::default(),
            serial: 0,
            generation: 0,
            up: [0; 2],
            down: [0; 2],
            streams: (up, down),
            problems: Vec::new(),
            replies: Vec::new(),
        }
    }

    fn send(&mut self, msg: ClientMsg) {
        let [plain, remote] = bytes(&msg, &mut self.streams.0);
        self.up[0] += plain;
        self.up[1] += remote;
        self.conn.send(&msg).unwrap();
    }

    fn take(&mut self) {
        while let Some(msg) = self.conn.try_recv() {
            let [plain, remote] = bytes(&msg, &mut self.streams.1);
            self.down[0] += plain;
            self.down[1] += remote;
            match msg {
                ServerMsg::StateStart(start) => self.replica = Replica::new(&start),
                ServerMsg::Snapshot(snapshot) => {
                    let seq = snapshot.seq;
                    match self.replica.snapshot(snapshot) {
                        Ok(_) => self.send(ClientMsg::Applied { seq }),
                        Err(problem) => self.problems.push(format!("{problem:?}")),
                    }
                }
                ServerMsg::Delta(delta) => match self.replica.delta(delta) {
                    Ok(Some(applied)) => self.send(ClientMsg::Applied { seq: applied.seq }),
                    Ok(None) => {}
                    Err(problem) => self.problems.push(format!("{problem:?}")),
                },
                ServerMsg::Reply(reply) => self.replies.push(reply),
                _ => {}
            }
        }
    }

    fn open(&mut self, id: ObjectId) {
        let watch = self.replica.watch_folder(id);
        self.send(ClientMsg::Watch(watch));
    }

    fn close(&mut self, id: ObjectId) {
        let watch = self.replica.unwatch_folder(id);
        self.send(ClientMsg::Watch(watch));
    }

    fn act(&mut self, target: ObjectId, action: Action) {
        self.act_at(target, 0, action);
    }

    /// An action composed against `revision` of its target.
    fn act_at(&mut self, target: ObjectId, revision: u64, action: Action) {
        self.serial += 1;
        let act = cellix_wire::state::Act {
            epoch: self.replica.epoch,
            serial: self.serial,
            target,
            revision,
            action,
        };
        self.send(ClientMsg::Act(act));
    }

    fn names(&self, id: ObjectId) -> Vec<String> {
        (self.replica.folder(id).map(|f| f.entries.clone()))
            .unwrap_or_default()
            .into_iter()
            .map(|e| e.name)
            .collect()
    }

    fn id_of(&self, folder: ObjectId, name: &str) -> ObjectId {
        let folder = self.replica.folder(folder).expect("the folder is held");
        let entry = folder.entries.iter().find(|e| e.name == name);
        entry.unwrap_or_else(|| panic!("no {name}")).id
    }
}

/// The revision document `id` is at on the server.
fn revision(core: &Core, id: ObjectId) -> u64 {
    core.app().state_buffer(id).map_or(0, |b| b.revision())
}

fn core_in(dir: &std::path::Path) -> Core {
    let root = dunce::canonicalize(dir).unwrap();
    Core::new(App::new(root, (80, 24)), None)
}

/// Steps the server at `now` and lets every client take what came, a few times over.
fn settle_at(core: &mut Core, clients: &mut [&mut Raw], now: Instant) {
    for _ in 0..6 {
        core.step(now);
        for client in clients.iter_mut() {
            client.take();
        }
    }
}

fn settle(core: &mut Core, clients: &mut [&mut Raw]) {
    settle_at(core, clients, Instant::now());
}

/// Past the next look at the disk.
fn later(by: u64) -> Instant {
    Instant::now() + Duration::from_secs(by)
}

/// A window that opens the workspace folder is sent its names, folders first; one that
/// opens a folder in it is sent that folder's; a file made on disk comes as one name, not
/// the folder again; and once the window closes the folder the server keeps nothing of it.
#[test]
fn a_window_is_sent_the_folders_it_opens_and_the_server_keeps_none_it_closed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "\n").unwrap();
    std::fs::write(dir.path().join("README.md"), "# A\n").unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    assert!(
        a.replica.kinds.iter().any(|k| k == "Folder"),
        "{:?}",
        a.replica.kinds
    );
    a.open(TREE);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.names(TREE), ["src", "README.md"]);
    let src = a.id_of(TREE, "src");
    assert_ne!(src, 0);
    a.open(src);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.names(src), ["lib.rs"]);

    std::fs::write(dir.path().join("src/new.rs"), "\n").unwrap();
    let before = a.down;
    let mut clock = Clock(0);
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        a.names(src).len() == 2
    });
    assert_eq!(a.names(src), ["lib.rs", "new.rs"]);
    assert!(
        a.down[0] - before[0] < 200,
        "one name, not the folder: {} B",
        a.down[0] - before[0]
    );

    a.close(src);
    settle_at(&mut core, &mut [&mut a], clock.next());
    assert_eq!(
        core.shared.folders.held(),
        1,
        "only the open folder is listed"
    );
    let link = core.clients[0].state.as_ref().unwrap();
    assert_eq!(link.tree.watching().collect::<Vec<_>>(), [TREE]);
    a.close(TREE);
    settle_at(&mut core, &mut [&mut a], clock.next());
    assert_eq!(
        core.shared.folders.held(),
        0,
        "nothing kept for a closed folder"
    );
    let link = core.clients[0].state.as_ref().unwrap();
    assert_eq!(link.tree.watching().count(), 0);
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert_eq!(core.grid_draws(), 0);
}

/// A folder the window was never told of isn't one it can watch: the watch is taken as a
/// document's and nothing of the tree is sent.
#[test]
fn a_folder_never_told_of_is_not_listed() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("secret")).unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.generation += 1;
    let generation = a.generation;
    a.send(ClientMsg::Watch(Watch {
        id: 9_999_999,
        generation,
        ranges: vec![Lines::new(0, u32::MAX)],
        need: vec![Lines::new(0, u32::MAX)],
        resolution: 0,
        revision: 0,
    }));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(core.shared.folders.held(), 0);
}

/// A clock for the server that only moves on, three seconds a step, past each look at the
/// disk.
struct Clock(u64);

impl Clock {
    fn next(&mut self) -> Instant {
        self.0 += 3;
        Instant::now() + Duration::from_secs(self.0)
    }
}

/// Steps the server, the clock moving on each time, until `done` holds of the first client:
/// the workspace looks at the disk and git on a thread of its own. Fails after a minute.
fn settle_until(
    core: &mut Core,
    clients: &mut [&mut Raw],
    clock: &mut Clock,
    done: impl Fn(&Raw) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done(clients[0]) {
        assert!(Instant::now() < deadline, "the workspace never got there");
        settle_at(core, clients, clock.next());
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn git(root: &std::path::Path, args: &[&str]) {
    let done = std::process::Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "git {args:?}: {done:?}");
}

/// Bytes both ways, plain and remote, since `before`.
fn spent(client: &Raw, before: ([usize; 2], [usize; 2])) -> [usize; 2] {
    [0, 1].map(|link| client.up[link] - before.0[link] + client.down[link] - before.1[link])
}

/// Git's letters come with the count on the Git icon, not at the tree's next look: folders
/// stood plain for two seconds beside it.
#[test]
fn a_state_windows_tree_has_gits_letters_as_soon_as_the_workspace_does() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "files"]);
    let mut core = core_in(&root);
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.open(TREE);
    settle(&mut core, &mut [&mut a]);
    let letter = |a: &Raw| a.replica.folder(TREE).unwrap().entries[0].status;
    assert_eq!(letter(&a), None);
    std::fs::write(root.join("notes.txt"), "two\n").unwrap();
    core.app_mut().git_says_for_test("notes.txt", 'M');
    // Far enough on for the server's tick, and short of the two seconds to the next look.
    let now = later(1);
    let deadline = Instant::now() + Duration::from_secs(20);
    while letter(&a) != Some('M') {
        assert!(Instant::now() < deadline, "the letter never came");
        settle_at(&mut core, &mut [&mut a], now);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The cost of a large folder in a repository: 5,000 files sent whole when opened, then a
/// busy git status (every file changed at once, as a build or a formatter does), then one
/// new file, and how long a look at the folder takes on the server's loop. Printed for the
/// step's report; the bounds keep it from growing unseen.
#[test]
fn a_large_folder_costs_its_names_once_then_what_changed() {
    let dir = tempfile::tempdir().unwrap();
    let root = dunce::canonicalize(dir.path()).unwrap();
    for n in 0..5000 {
        std::fs::write(root.join(format!("file{n:05}.rs")), "").unwrap();
    }
    git(&root, &["init", "-q"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-qm", "files"]);
    let mut core = core_in(&root);
    let mut clock = Clock(0);
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    let before = (a.up, a.down);
    a.open(TREE);
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.names(TREE).len(), 5000);
    let opened = spent(&a, before);

    // A look that finds nothing changed: what it costs the loop, and the read on its thread.
    let watched = std::collections::HashSet::from([TREE]);
    let start = Instant::now();
    {
        let Core { app, shared, .. } = &mut core;
        shared.folders.look(app, &watched, clock.next());
    }
    let look_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(
        core.shared.folders.looking(),
        "the read is on its own thread"
    );
    let mut poll_ms = 0.0f64;
    while core.shared.folders.looking() {
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "the look never came"
        );
        std::thread::sleep(Duration::from_millis(2));
        let polled = Instant::now();
        let Core { app, shared, .. } = &mut core;
        assert!(!shared.folders.poll(app), "nothing changed");
        poll_ms = poll_ms.max(polled.elapsed().as_secs_f64() * 1000.0);
    }
    let read_ms = start.elapsed().as_secs_f64() * 1000.0;

    // Every file changes on disk at once.
    for n in 0..5000 {
        std::fs::write(root.join(format!("file{n:05}.rs")), "changed\n").unwrap();
    }
    let before = (a.up, a.down);
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        (a.replica.folder(TREE).unwrap().entries.iter()).all(|e| e.status == Some('M'))
    });
    let all_letters = spent(&a, before);

    // One file comes.
    std::fs::write(root.join("zz-new.rs"), "").unwrap();
    let before = (a.up, a.down);
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        (a.replica.folder(TREE).unwrap().entries.iter())
            .any(|e| e.name == "zz-new.rs" && e.status.is_some())
    });
    let one = spent(&a, before);
    eprintln!(
        "tree trace: open 5,000 files {} B plain, {} B remote; every file changed {} B plain, \
         {} B remote; one file came {} B plain, {} B remote; a look costs the loop \
         {look_ms:.2} ms to start and {poll_ms:.1} ms to take in, the read {read_ms:.0} ms on its \
         thread; grid draws {}",
        opened[0],
        opened[1],
        all_letters[0],
        all_letters[1],
        one[0],
        one[1],
        core.grid_draws()
    );
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    assert!(one[1] < 400, "one name costs a name or two");
    assert!(opened[1] < 40 * 1024, "5,000 names deflated");
    assert_eq!(core.grid_draws(), 0);
}

/// A question the workspace asks reaches every state window, and one joining while it is
/// asked is sent it at once; one window answers, and it goes from all of them.
#[test]
fn a_question_reaches_every_window_and_goes_from_all_once_answered() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "one\n").unwrap();
    let mut core = core_in(dir.path());
    let root = core.app().workspace.root().to_path_buf();
    core.app_mut().open(&root.join("notes.txt")).unwrap();
    let mut a = Raw::attach(&mut core);
    let mut b = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    let notes = core.app().state_shell().active.unwrap();
    core.app_mut().state_edit(notes, 0, 0, "x").unwrap();
    // Another window closes the file with its edit unsaved: the workspace asks.
    core.app_mut().run(cellix_input::Command::CloseTab);
    settle_at(&mut core, &mut [&mut a, &mut b], later(1));
    for client in [&a, &b] {
        let titles: Vec<_> = client.replica.questions.iter().map(|q| &q.title).collect();
        assert_eq!(titles, ["Save changes to notes.txt?"]);
    }
    let question = a.replica.questions[0].clone();
    let labels: Vec<_> = question.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Save", "Don't Save", "Cancel"]);

    let mut c = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(
        c.replica.questions,
        std::slice::from_ref(&question),
        "joining while it's asked"
    );

    // An answer to a question that isn't the one asked is refused.
    b.act(question.id + 1_000, Action::Answer(2));
    settle(&mut core, &mut [&mut a, &mut b, &mut c]);
    assert_eq!(b.replies.len(), 1);
    // Cancel, from the first window.
    a.act(question.id, Action::Answer(2));
    settle_at(&mut core, &mut [&mut a, &mut b, &mut c], later(2));
    for client in [&a, &b, &c] {
        assert!(
            client.replica.questions.is_empty(),
            "gone from every window"
        );
        assert!(client.problems.is_empty(), "{:?}", client.problems);
    }
    assert!(core.app().state_question().is_none());
    assert_eq!(
        core.app().state_shell().tabs.len(),
        1,
        "Cancel kept the file open"
    );
    assert_eq!(core.grid_draws(), 0);
}

/// A command goes by its id: an id this workspace knows runs, and one it doesn't is refused
/// with a reason. Discard closes a file without saving it, once the window was asked.
#[test]
fn a_command_goes_by_id_and_discard_closes_unsaved() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.txt"), "one\n").unwrap();
    let mut core = core_in(dir.path());
    let root = core.app().workspace.root().to_path_buf();
    core.app_mut().open(&root.join("notes.txt")).unwrap();
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.act(
        cellix_wire::state::SHELL,
        Action::Command("no_such_command".into()),
    );
    settle(&mut core, &mut [&mut a]);
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
    assert!(
        reply
            .correction
            .as_deref()
            .is_some_and(|c| c.contains("no_such_command")),
        "{reply:?}"
    );

    let notes = core.app().state_shell().active.unwrap();
    core.app_mut().state_edit(notes, 0, 0, "x").unwrap();
    ask_to_close(&mut core, &mut a, notes);
    a.act_at(notes, revision(&core, notes), Action::Discard);
    settle(&mut core, &mut [&mut a]);
    assert!(a.replies.is_empty(), "{:?}", a.replies);
    assert!(core.app().state_question().is_none(), "answered");
    assert!(core.app().state_shell().tabs.is_empty());
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
    assert!(a.replica.shell.tabs.is_empty());
}

/// Opens each of `names` (made with a line of text) in the workspace, and gives back their
/// ids in that order.
fn open_files(core: &mut Core, names: &[&str]) -> Vec<ObjectId> {
    let root = core.app().workspace.root().to_path_buf();
    for name in names {
        std::fs::write(root.join(name), "one\n").unwrap();
        core.app_mut().open(&root.join(name)).unwrap();
    }
    let tabs = core.app().state_shell().tabs;
    let id = |name: &&str| tabs.iter().find(|t| t.label == *name).unwrap().id;
    names.iter().map(id).collect()
}

fn text_of(core: &Core, id: ObjectId) -> String {
    core.app().state_buffer(id).unwrap().text().to_string()
}

/// A Discard composed at one revision doesn't throw away what another window typed since:
/// it's refused, and the file stays open with both edits, for a fresh decision.
#[test]
fn a_discard_from_before_another_window_s_edit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [notes] = open_files(&mut core, &["notes.txt"])[..] else {
        unreachable!()
    };
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    core.app_mut().state_edit(notes, 0, 0, "a").unwrap();
    let seen = revision(&core, notes);
    ask_to_close(&mut core, &mut a, notes);
    // Another window types before the Discard arrives.
    core.app_mut().state_edit(notes, 1, 0, "b").unwrap();
    a.act_at(notes, seen, Action::Discard);
    settle(&mut core, &mut [&mut a]);
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
    assert_eq!(core.app().state_shell().tabs.len(), 1, "still open");
    assert_eq!(text_of(&core, notes), "abone\n", "both edits kept");
}

/// Closes `id` in this window, unsaved, and waits for the question that puts.
fn ask_to_close(core: &mut Core, a: &mut Raw, id: ObjectId) {
    a.act_at(id, revision(core, id), Action::Command("close_tab".into()));
    settle(core, &mut [a]);
    assert!(a.replies.is_empty(), "{:?}", a.replies);
    let asked = a.replica.questions.first().expect("asked");
    assert!(asked.title.starts_with("Save changes to"), "{asked:?}");
}

/// Discard throws a changed file away only as the answer to the question put to that window,
/// about that file, at that revision (codex-review on 09adc8a0c, 12): one with no question,
/// one about another file, one at another revision and one from a window that wasn't asked are
/// refused, and nothing is lost. A file with nothing unsaved closes, as Close does.
#[test]
fn a_discard_with_no_question_put_to_that_window_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [a_txt, b_txt, clean] = open_files(&mut core, &["a.txt", "b.txt", "c.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(a_txt, 0, 0, "x").unwrap();
    core.app_mut().state_edit(b_txt, 0, 0, "y").unwrap();
    let mut a = Raw::attach(&mut core);
    let mut b = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    let mut wrong = Vec::new();
    for case in ["bare", "another file", "another revision", "another window"] {
        if case != "bare" {
            if core.app().state_question().is_none() {
                ask_to_close(&mut core, &mut a, a_txt);
            }
            settle(&mut core, &mut [&mut a, &mut b]);
            assert!(!b.replica.questions.is_empty(), "every window sees it");
        }
        let (who, target) = match case {
            "another file" => (&mut a, b_txt),
            "another window" => (&mut b, a_txt),
            _ => (&mut a, a_txt),
        };
        let at = revision(&core, target) - u64::from(case == "another revision");
        who.act_at(target, at, Action::Discard);
        settle(&mut core, &mut [&mut a, &mut b]);
        let replies = [
            std::mem::take(&mut a.replies),
            std::mem::take(&mut b.replies),
        ]
        .concat();
        let refused =
            matches!(&replies[..], [r] if r.outcome == cellix_wire::state::Outcome::Rejected);
        if !refused || labels(&core) != ["a.txt", "b.txt", "c.txt"] {
            wrong.push(format!("{case}: {:?}, {replies:?}", labels(&core)));
            break;
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(
        (text_of(&core, a_txt), text_of(&core, b_txt)),
        ("xone\n".into(), "yone\n".into())
    );
    a.act_at(clean, revision(&core, clean), Action::Discard);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "{:?}", a.replies);
}

/// The question is answered as the window that asked it would answer it: Don't Save from
/// a window whose pane shows another unsaved file closes the file the question was about,
/// and the other keeps its edit.
#[test]
fn an_answer_from_another_window_acts_on_the_file_the_question_is_about() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [a_txt, b_txt] = open_files(&mut core, &["a.txt", "b.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(a_txt, 0, 0, "x").unwrap();
    core.app_mut().state_edit(b_txt, 0, 0, "y").unwrap();
    let mut a = Raw::attach(&mut core);
    let mut b = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a, &mut b]);
    let (a_view, b_view) = (core.clients[0].view, core.clients[1].view);
    // The second window splits and shows a.txt in its second pane, b.txt staying in the
    // first, and closes a.txt there: the workspace asks about a.txt.
    let root = core.app().workspace.root().to_path_buf();
    core.app_mut().with_view(b_view, |app| {
        app.run(cellix_input::Command::SplitPane);
        app.open(&root.join("a.txt")).unwrap();
        app.run(cellix_input::Command::CloseTab);
    });
    let in_front = core
        .app_mut()
        .with_view(a_view, |app| app.state_shell().active);
    assert_eq!(in_front, Some(b_txt), "the answering window shows b.txt");
    settle_at(&mut core, &mut [&mut a, &mut b], later(1));
    let question = a.replica.questions.first().cloned().expect("asked");
    assert_eq!(question.title, "Save changes to a.txt?");
    let dont = question
        .buttons
        .iter()
        .position(|b| b.label == "Don't Save");
    a.act(question.id, Action::Answer(dont.unwrap() as u32));
    settle_at(&mut core, &mut [&mut a, &mut b], later(2));
    let labels: Vec<_> = (core.app().state_shell().tabs.into_iter())
        .map(|t| t.label)
        .collect();
    assert_eq!(labels, ["b.txt"], "a.txt closed, b.txt kept");
    assert_eq!(text_of(&core, b_txt), "yone\n", "b.txt's edit kept");
}

/// A question asked again in the same words is a new question: an answer to the first,
/// arriving after it was answered and asked again, is refused.
#[test]
fn an_answer_to_a_question_asked_again_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [notes] = open_files(&mut core, &["notes.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(notes, 0, 0, "x").unwrap();
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    core.app_mut().run(cellix_input::Command::CloseTab);
    settle_at(&mut core, &mut [&mut a], later(1));
    let first = a.replica.questions.first().cloned().expect("asked");
    // Cancelled in another window, and asked again, before the server looks.
    let esc = cellix_input::KeyEvent::plain(cellix_input::Key::Esc);
    core.app_mut().handle(Event::Key(esc));
    assert!(core.app().state_question().is_none(), "cancelled");
    core.app_mut().run(cellix_input::Command::CloseTab);
    let dont = first.buttons.iter().position(|b| b.label == "Don't Save");
    a.act(first.id, Action::Answer(dont.unwrap() as u32));
    settle_at(&mut core, &mut [&mut a], later(2));
    assert_eq!(core.app().state_shell().tabs.len(), 1, "still open");
    assert_eq!(text_of(&core, notes), "xone\n");
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
}

/// A command about a document runs on the document the window names, whatever the server's
/// own panes show; sent to the shell, a command about the file in front is refused rather
/// than run on whatever file that is.
#[test]
fn a_document_command_runs_on_the_document_named() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [a_txt, b_txt] = open_files(&mut core, &["a.txt", "b.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(a_txt, 0, 0, "x").unwrap();
    core.app_mut().state_edit(b_txt, 0, 0, "y").unwrap();
    assert_eq!(core.app().state_shell().active, Some(b_txt));
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    let root = core.app().workspace.root().to_path_buf();
    let on_disk = |name: &str| std::fs::read_to_string(root.join(name)).unwrap();

    a.act_at(
        a_txt,
        revision(&core, a_txt),
        Action::Command("save".into()),
    );
    settle(&mut core, &mut [&mut a]);
    // Not refused: all it hears is what the save came to, which answers no act of its own.
    let said = (a.replies.drain(..)).map(|reply| (reply.serial, reply.correction));
    assert_eq!(
        said.collect::<Vec<_>>(),
        [(0, Some("Saved a.txt".to_string()))]
    );
    assert_eq!(on_disk("a.txt"), "xone\n", "the file named was saved");
    assert_eq!(
        on_disk("b.txt"),
        "one\n",
        "the server's file in front wasn't"
    );
    assert_eq!(
        core.app().state_shell().active,
        Some(b_txt),
        "its panes as they were"
    );

    a.act(cellix_wire::state::SHELL, Action::Command("save".into()));
    settle(&mut core, &mut [&mut a]);
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
    assert_eq!(on_disk("b.txt"), "one\n");
}

/// A window of 1.13 offers state but knows nothing of 1.16's actions: they're refused, and
/// nothing changes.
#[test]
fn an_older_window_s_new_actions_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [notes] = open_files(&mut core, &["notes.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(notes, 0, 0, "x").unwrap();
    let mut old = Raw::attach_at(&mut core, 13);
    settle(&mut core, &mut [&mut old]);
    assert!(old.replica.started(), "it takes the state route");
    old.act_at(notes, revision(&core, notes), Action::Discard);
    old.act(notes, Action::Command("save".into()));
    settle(&mut core, &mut [&mut old]);
    assert_eq!(old.replies.len(), 2, "{:?}", old.replies);
    assert_eq!(core.app().state_shell().tabs.len(), 1);
    let root = core.app().workspace.root().to_path_buf();
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );
}

/// A branch switched to at the same commit, with no tab changing, reaches the window.
#[test]
fn a_new_branch_alone_reaches_the_shell() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    git(root, &["init", "-q", "-b", "main"]);
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    git(root, &["add", "."]);
    git(root, &["commit", "-q", "-m", "one"]);
    let mut core = core_in(root);
    let mut a = Raw::attach(&mut core);
    let mut clock = Clock(0);
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        a.replica.shell.branch.as_deref() == Some("main")
    });
    git(root, &["switch", "-q", "-c", "other"]);
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        a.replica.shell.branch.as_deref() == Some("other")
    });
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

/// A folder deleted after its parent was listed, before the window opened it, isn't left
/// open and empty: the window is told it's gone, and holds it neither open nor listed.
#[test]
fn a_folder_gone_before_it_was_opened_is_not_left_open() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "\n").unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.open(TREE);
    settle(&mut core, &mut [&mut a]);
    let src = a.id_of(TREE, "src");
    std::fs::remove_dir_all(dir.path().join("src")).unwrap();
    a.open(src);
    settle(&mut core, &mut [&mut a]);
    assert!(!a.replica.folder_open(src), "not left open");
    assert!(a.replica.folder(src).is_none());
    assert!(a.problems.is_empty(), "{:?}", a.problems);
}

/// Two unsaved files with b.txt in front on the server, and a state window that closes
/// a.txt by command: the workspace asks about a.txt. Gives back the two ids and the
/// question.
fn close_a_beside_b(core: &mut Core, a: &mut Raw) -> (ObjectId, ObjectId, Question) {
    let [a_txt, b_txt] = open_files(core, &["a.txt", "b.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(a_txt, 0, 0, "x").unwrap();
    core.app_mut().state_edit(b_txt, 0, 0, "y").unwrap();
    settle(core, &mut [a]);
    let question = asks_to_close(core, a, a_txt, b_txt);
    (a_txt, b_txt, question)
}

/// Closes unsaved a.txt in `a`'s window, b.txt in front, and gives the question that puts.
fn asks_to_close(core: &mut Core, a: &mut Raw, a_txt: ObjectId, b_txt: ObjectId) -> Question {
    a.act_at(
        a_txt,
        revision(core, a_txt),
        Action::Command("close_tab".into()),
    );
    settle_at(core, &mut [a], later(1));
    assert!(a.replies.is_empty(), "{:?}", a.replies);
    let question = a.replica.questions.first().cloned().expect("asked");
    assert_eq!(question.title, "Save changes to a.txt?");
    assert_eq!(
        core.app().state_shell().active,
        Some(b_txt),
        "b.txt in front"
    );
    question
}

/// A question reaches a state window with the answer Enter gives and Esc's: the frame
/// window's starting pick and its Cancel, so Enter there answers as it does here (Codex's
/// batch 8 review, 4).
#[test]
fn a_question_carries_its_default_and_cancel() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    let (_, _, question) = close_a_beside_b(&mut core, &mut a);
    let labels: Vec<&str> = question.buttons.iter().map(|b| b.label.as_str()).collect();
    assert_eq!(labels, ["Save", "Don't Save", "Cancel"]);
    assert_eq!(question.default, Some(0), "the frame's pick is Save");
    assert_eq!(question.cancel, Some(2), "Esc is Cancel");
}

/// The question's default is the pick it started at when it was asked, never a window's
/// moving one: another window's arrows on Don't Save don't make a window that gets the
/// question later start there, where Enter would lose the edits (claude-review on ad94bb84).
#[test]
fn a_question_s_default_is_where_it_started_not_another_window_s_pick() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut frame = super::state_harness::FrameClient::attach(&mut core, (80, 24));
    let mut a = Raw::attach(&mut core);
    close_a_beside_b(&mut core, &mut a);
    frame.settle(&mut core);
    assert!(text(&frame).contains("Save changes to a.txt?"));
    frame.send(
        &mut core,
        cellix_wire::Input::Key {
            key: cellix_wire::Key::Right,
            mods: cellix_wire::Mods::default(),
            repeat: false,
        },
    );
    let mut later = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut later]);
    let question = later.replica.questions.first().cloned().expect("asked");
    assert_eq!(question.default, Some(0), "starts at Save");
}

fn labels(core: &Core) -> Vec<String> {
    (core.app().state_shell().tabs.into_iter())
        .map(|t| t.label)
        .collect()
}

/// A question raised by a command on a file behind another is answered about that file:
/// Don't Save from the state window closes a.txt, though b.txt was in front again.
#[test]
fn a_question_raised_by_a_command_is_answered_about_its_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    let (_, b_txt, question) = close_a_beside_b(&mut core, &mut a);
    let dont = question
        .buttons
        .iter()
        .position(|b| b.label == "Don't Save");
    a.act(question.id, Action::Answer(dont.unwrap() as u32));
    settle_at(&mut core, &mut [&mut a], later(2));
    assert!(a.replies.is_empty(), "{:?}", a.replies);
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed, b.txt kept");
    assert_eq!(text_of(&core, b_txt), "yone\n");
}

/// The same question answered by a key in a frame window whose front file is b.txt:
/// every answer goes through one check, so n closes a.txt, not the file in front.
#[test]
fn a_frame_key_answers_about_the_question_s_file() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    let (_, b_txt, _) = close_a_beside_b(&mut core, &mut a);
    // The window has the question as drawn, as its client's acknowledgement would say.
    core.app_mut().show_dialog();
    let n = cellix_input::KeyEvent::plain(cellix_input::Key::Char('n'));
    core.app_mut().handle(Event::Key(n));
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed, b.txt kept");
    assert_eq!(text_of(&core, b_txt), "yone\n");
}

/// Stop's Don't Save throws away only what the question was about: a file edited after
/// it was asked makes it ask again, and nothing is lost or quit.
#[test]
fn quit_asks_again_when_another_file_changes_after_the_question() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [a_txt, b_txt] = open_files(&mut core, &["a.txt", "b.txt"])[..] else {
        unreachable!()
    };
    core.app_mut().state_edit(a_txt, 0, 0, "x").unwrap();
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    // Stop: a plain Quit lets the workspace go on with its edits, asking nothing (#107).
    core.app_mut().quit_choosing(false, None);
    settle_at(&mut core, &mut [&mut a], later(1));
    let first = a.replica.questions.first().cloned().expect("asked");
    assert_eq!(first.title, "Save changes to a.txt?");
    // Another window types in b.txt before the answer comes.
    core.app_mut().state_edit(b_txt, 0, 0, "y").unwrap();
    let dont = first.buttons.iter().position(|b| b.label == "Don't Save");
    a.act(first.id, Action::Answer(dont.unwrap() as u32));
    settle_at(&mut core, &mut [&mut a], later(2));
    assert!(!core.app().quit, "nothing quit");
    assert_eq!(text_of(&core, b_txt), "yone\n", "b.txt's edit kept");
    let again = a.replica.questions.first().cloned().expect("asked again");
    assert_ne!(again.id, first.id);
    assert_eq!(again.title, "Save changes to 2 files?");
}

/// A frame window sends "nn" in one input after another writer changed a.txt: the first n
/// finds the question out of date and asks again, and the second waits until a frame has
/// shown that window the new question, so a.txt keeps the edit it was never asked about.
/// Then n answers it (Codex's batch 3 review, 1).
#[test]
fn a_frame_answer_waits_until_the_question_asked_again_is_shown() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut frame = super::state_harness::FrameClient::attach(&mut core, (80, 24));
    let mut a = Raw::attach(&mut core);
    let (a_txt, _, _) = close_a_beside_b(&mut core, &mut a);
    frame.settle(&mut core);
    // Another window types in a.txt while the question stands.
    core.app_mut().state_edit(a_txt, 0, 0, "z").unwrap();
    frame.send(&mut core, cellix_wire::Input::Text("nn".into()));
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "nothing closed unseen");
    assert_eq!(text_of(&core, a_txt), "zxone\n", "the later edit kept");
    assert!(
        text(&frame).contains("Save changes to a.txt?"),
        "asked again: {}",
        text(&frame)
    );
    // Shown now, the new question is answered.
    frame.send(&mut core, cellix_wire::Input::Text("n".into()));
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed once asked and seen");
}

/// A frame window's two n's come in two inputs with server steps between, and the frame that
/// shows the question asked again is never delivered or acknowledged: the second n answers
/// nothing, since its sender hasn't seen that question. Once the window has it, the question
/// asked again says what changed, so it doesn't read as the one already answered (Codex's
/// batch 6 review, 4).
#[test]
fn a_frame_answer_waits_until_the_window_has_acknowledged_the_question_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut frame = super::state_harness::FrameClient::attach(&mut core, (80, 24));
    let mut a = Raw::attach(&mut core);
    let (a_txt, _, _) = close_a_beside_b(&mut core, &mut a);
    frame.settle(&mut core);
    let first = text(&frame);
    assert!(first.contains("Save changes to a.txt?"), "asked: {first}");
    core.app_mut().state_edit(a_txt, 0, 0, "z").unwrap();
    let n = || ClientMsg::Input(cellix_wire::Input::Text("n".into()));
    for _ in 0..2 {
        // Nothing the server draws reaches the window, and it acknowledges nothing.
        frame.conn.send(&n()).unwrap();
        for _ in 0..6 {
            core.step(Instant::now());
        }
    }
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "nothing closed unseen");
    assert_eq!(text_of(&core, a_txt), "zxone\n", "the later edit kept");
    // The window takes what was drawn for it: the question asked again, in other words.
    frame.settle(&mut core);
    let again = text(&frame);
    assert!(
        again.contains("Save changes to a.txt?"),
        "asked again: {again}"
    );
    assert!(
        again.contains("changed since you were asked") && !first.contains("changed since"),
        "the question asked again says so: {again}"
    );
    frame.send(&mut core, cellix_wire::Input::Text("n".into()));
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed once asked and seen");
}

/// A question asked again looks just as the one before it did, where the same words are
/// asked about a file behind another: no pixel differs, yet it's a new question, and the
/// window has seen it only once it acknowledges a frame sent after it was asked. The
/// acknowledgement of the frame that showed the last one doesn't count (Codex's batch 8
/// review, 1).
#[test]
fn a_question_asked_again_in_the_same_pixels_waits_for_its_own_frame() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let mut frame = super::state_harness::FrameClient::attach(&mut core, (80, 24));
    let mut a = Raw::attach(&mut core);
    let (a_txt, _, _) = close_a_beside_b(&mut core, &mut a);
    frame.settle(&mut core);
    core.app_mut().state_edit(a_txt, 0, 0, "z").unwrap();
    frame.send(&mut core, cellix_wire::Input::Text("n".into()));
    let again = text(&frame);
    assert!(again.contains("changed since you were asked"), "{again}");
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "asked again, seen");
    core.app_mut().state_edit(a_txt, 0, 0, "w").unwrap();
    let n = || ClientMsg::Input(cellix_wire::Input::Text("n".into()));
    for _ in 0..2 {
        // Nothing the server draws reaches the window, and it acknowledges nothing.
        frame.conn.send(&n()).unwrap();
        for _ in 0..6 {
            core.step(Instant::now());
        }
    }
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "nothing closed unseen");
    assert_eq!(text_of(&core, a_txt), "wzxone\n", "the later edit kept");
    frame.settle(&mut core);
    let now = text(&frame);
    let dialog = |line: &&str| {
        ["Save changes", "changed since you were asked", "[Cancel]"]
            .iter()
            .any(|w| line.contains(w))
    };
    for line in again.lines().filter(dialog) {
        assert!(
            now.contains(line),
            "asked again in the very same words: {line:?} in {now}"
        );
    }
    frame.send(&mut core, cellix_wire::Input::Text("n".into()));
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed once asked and seen");
}

fn text(frame: &super::state_harness::FrameClient) -> String {
    super::state_harness::text_of(frame.mirror.grid())
}

/// A command sent at one revision of its file is refused once another writer has changed
/// it: an undo doesn't undo someone else's edit.
#[test]
fn a_command_from_before_another_edit_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let [notes] = open_files(&mut core, &["notes.txt"])[..] else {
        unreachable!()
    };
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    core.app_mut().state_edit(notes, 0, 0, "a").unwrap();
    let seen = revision(&core, notes);
    core.app_mut().state_edit(notes, 4, 0, "b").unwrap();
    a.act_at(notes, seen, Action::Command("undo".into()));
    settle(&mut core, &mut [&mut a]);
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
    assert_eq!(text_of(&core, notes), "aoneb\n", "both edits kept");
}

/// A folder deleted while a window has it open, then made again and opened again before
/// the window heard it went: the late Gone is about the folder that went, never the one
/// opened again, and the window and the server agree on what it watches.
#[test]
fn a_late_gone_never_closes_a_folder_opened_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "\n").unwrap();
    let mut core = core_in(dir.path());
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.open(TREE);
    settle(&mut core, &mut [&mut a]);
    let src = a.id_of(TREE, "src");
    a.open(src);
    settle(&mut core, &mut [&mut a]);
    std::fs::remove_dir_all(dir.path().join("src")).unwrap();
    // The server sees it go and tells the window, which hasn't read that yet.
    let mut clock = Clock(0);
    let deadline = Instant::now() + Duration::from_secs(60);
    while core.clients[0]
        .state
        .as_ref()
        .unwrap()
        .tree
        .watching()
        .any(|id| id == src)
    {
        assert!(Instant::now() < deadline, "the server never saw it go");
        core.step(clock.next());
        std::thread::sleep(Duration::from_millis(10));
    }
    a.close(src);
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "\n").unwrap();
    a.open(src);
    settle_at(&mut core, &mut [&mut a], clock.next());
    let link = core.clients[0].state.as_ref().unwrap();
    let mut server: Vec<ObjectId> = link.tree.watching().collect();
    server.sort_unstable();
    let mut window: Vec<ObjectId> = [TREE, src]
        .into_iter()
        .filter(|id| a.replica.folder_open(*id))
        .collect();
    window.sort_unstable();
    assert_eq!(server, window, "both hold the same folders open");
    assert!(a.problems.is_empty(), "{:?}", a.problems);
    // The folder made again is opened by what the tree now calls it.
    settle_until(&mut core, &mut [&mut a], &mut clock, |a| {
        a.replica
            .folder(TREE)
            .is_some_and(|f| f.entries.iter().any(|e| e.name == "src"))
    });
    let again = a.id_of(TREE, "src");
    a.open(again);
    settle_at(&mut core, &mut [&mut a], clock.next());
    assert_eq!(a.names(again), ["lib.rs"]);
}

/// Once a window has quit, nothing it sends after changes the workspace, by the state route
/// as by keys: an edit queued behind its quit isn't made, so what was kept as it let go is
/// all there is (Codex's third look at #107, 9).
#[test]
fn an_edit_sent_after_a_quit_is_never_made() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    core.app_mut().restore_state();
    let [a_txt] = open_files(&mut core, &["a.txt"])[..] else {
        unreachable!()
    };
    let mut a = Raw::attach(&mut core);
    settle(&mut core, &mut [&mut a]);
    a.send(ClientMsg::Command(cellix_wire::WireCommand::RequestQuit));
    let at = revision(&core, a_txt);
    a.act_at(
        a_txt,
        at,
        Action::Edit {
            at: 0,
            remove: 0,
            insert: "late ".into(),
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert_eq!(text_of(&core, a_txt), "one\n", "nothing after the quit");
}

/// A state window's answer that loses work is taken only once the window says it had shown
/// the question 300 ms when it read the key or press, by its own clock (1.35), as a frame
/// window's `Seen` says: a key typed for what was there before never answers it (#149).
#[test]
fn a_state_answer_that_loses_work_waits_until_the_window_has_shown_it_300_ms() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    core.app_mut().stop_clock();
    core.app_mut().arm_dialogs();
    let mut a = Raw::attach(&mut core);
    let (_, _, question) = close_a_beside_b(&mut core, &mut a);
    assert_eq!(question.buttons[1].label, "Don't Save");
    let waits: Vec<bool> = question.buttons.iter().map(|b| b.waits).collect();
    assert_eq!(waits, [false, true, false], "only Don't Save waits");
    let dont = |ms| Action::AnswerSeen { index: 1, ms };

    a.act(question.id, dont(299));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "too soon: still asked");
    let reply = a.replies.pop().expect("refused");
    assert_eq!(reply.outcome, cellix_wire::state::Outcome::Rejected);
    assert_eq!(a.replica.questions.len(), 1);

    a.act(question.id, dont(300));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed unsaved");
    assert!(a.replica.questions.is_empty());
}

/// A window before 1.35 says nothing of how long it showed the question: its answer that
/// loses work is timed by the server's clock from when it was told of the question, as an
/// older frame window's is.
#[test]
fn an_older_state_window_s_answer_that_loses_work_waits_300_ms_from_when_it_was_told() {
    let dir = tempfile::tempdir().unwrap();
    let mut core = core_in(dir.path());
    let clock = core.app_mut().stop_clock();
    core.app_mut().arm_dialogs();
    // 1.33: before `AnswerSeen`.
    let mut old = Raw::attach_at(&mut core, 33);
    let (_, _, question) = close_a_beside_b(&mut core, &mut old);
    assert_eq!(question.buttons[1].label, "Don't Save");

    old.act(question.id, Action::Answer(1));
    settle(&mut core, &mut [&mut old]);
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "at once: still asked");
    clock.advance(Duration::from_millis(299));
    old.act(question.id, Action::Answer(1));
    settle(&mut core, &mut [&mut old]);
    assert_eq!(labels(&core), ["a.txt", "b.txt"], "at 299 ms: still asked");
    assert_eq!(old.replies.len(), 2, "both refused: {:?}", old.replies);

    clock.advance(Duration::from_millis(1));
    old.act(question.id, Action::Answer(1));
    settle(&mut core, &mut [&mut old]);
    assert_eq!(labels(&core), ["b.txt"], "a.txt closed unsaved");
}

/// That time starts once the question has reached the older window, not as it was made: what it
/// waited in the server's writer counts for nothing, whether a batch named it first or the
/// greeting of a window that came while it stood. So the first press never loses edits
/// (codex-review on #411, 7).
#[test]
fn an_older_state_window_s_300_ms_start_once_the_question_was_written() {
    for greeted in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let mut core = core_in(dir.path());
        let clock = core.app_mut().stop_clock();
        core.app_mut().arm_dialogs();
        let mut new = Raw::attach(&mut core);
        let come = |core: &mut Core| {
            let (server, conn, holder) = super::tests::slow_pipe(greeted);
            (Raw::attach_over(core, Box::new(server), conn, 33), holder)
        };
        let files = open_files(&mut core, &["a.txt", "b.txt"]);
        for file in &files {
            core.app_mut().state_edit(*file, 0, 0, "x").unwrap();
        }
        settle(&mut core, &mut [&mut new]);
        let mut early = (!greeted).then(|| come(&mut core));
        if let Some((old, holder)) = &mut early {
            settle(&mut core, &mut [&mut new, &mut *old]);
            holder.hold();
            // One ahead of the question, which waits too.
            core.app_mut().say("a word for every window");
        }
        let question = asks_to_close(&mut core, &mut new, files[0], files[1]);
        let (mut old, holder) = early.unwrap_or_else(|| come(&mut core));
        settle(&mut core, &mut [&mut new, &mut old]);
        assert!(holder.waits() > 0, "SET-UP: it waits");
        assert!(old.replica.questions.is_empty(), "SET-UP: not there yet");

        clock.advance(Duration::from_millis(300));
        holder.release();
        old.take();
        assert_eq!(old.replica.questions[0].id, question.id);
        old.act(question.id, Action::Answer(1));
        settle(&mut core, &mut [&mut new, &mut old]);
        assert_eq!(labels(&core), ["a.txt", "b.txt"], "{greeted}: at once");
        clock.advance(Duration::from_millis(299));
        old.act(question.id, Action::Answer(1));
        settle(&mut core, &mut [&mut new, &mut old]);
        assert_eq!(labels(&core), ["a.txt", "b.txt"], "{greeted}: at 299 ms");
        clock.advance(Duration::from_millis(1));
        old.act(question.id, Action::Answer(1));
        settle(&mut core, &mut [&mut new, &mut old]);
        assert_eq!(labels(&core), ["b.txt"], "{greeted}: closed unsaved");
    }
}

/// What a window asks for is done only while there's room for its answers: with too many
/// refusals waiting, an edit it sent behind them in the same breath isn't made, and it's let go
/// of. With few it is (codex-review on #411, 4).
#[test]
fn nothing_is_done_for_a_window_past_the_room_for_its_answers() {
    for (refused, made) in [(2, true), (200, false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut core = core_in(dir.path());
        let [a_txt] = open_files(&mut core, &["a.txt"])[..] else {
            unreachable!()
        };
        let (server, conn, holder) = super::tests::slow_pipe(false);
        let mut a = Raw::attach_over(&mut core, Box::new(server), conn, cellix_wire::MINOR);
        settle(&mut core, &mut [&mut a]);
        holder.room(2000);
        let at = revision(&core, a_txt);
        for _ in 0..refused {
            a.act(ObjectId::MAX, Action::Save);
        }
        let edit = Action::Edit {
            at: 0,
            remove: 0,
            insert: "more ".into(),
        };
        a.act_at(a_txt, at, edit);
        assert!(!core.step(Instant::now()).ended);
        let text = if made { "more one\n" } else { "one\n" };
        assert_eq!(text_of(&core, a_txt), text, "{refused} refused");
        assert_eq!(core.clients.len(), usize::from(made));
    }
}
