//! Stopping a job, with processes that are made up and signals that are only written down.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use super::ProcId;
use super::stop::*;

const ME: u32 = 501;

fn id(pid: u32) -> ProcId {
    ProcId { pid, started: 7 }
}

fn seen(pid: u32, file: &str) -> Seen {
    Seen {
        id: id(pid),
        user: ME,
        file: file.into(),
        inode: (1, u64::from(pid)),
        args: 1,
    }
}

/// Processes that are what a test says they are.
struct Stand {
    are: RefCell<HashMap<ProcId, Looked>>,
    /// Those no handle is given on.
    shut: HashSet<ProcId>,
    /// Those that refuse the signal.
    refuse: HashSet<ProcId>,
    /// Those that end once they're asked.
    end: HashSet<ProcId>,
    asked: RefCell<Vec<u32>>,
    now: Cell<Moment>,
}

impl Stand {
    fn of(all: &[Seen]) -> Self {
        let are = all.iter().map(|s| (s.id, Looked::Is(s.clone())));
        Self {
            are: RefCell::new(are.collect()),
            shut: HashSet::new(),
            refuse: HashSet::new(),
            end: HashSet::new(),
            asked: RefCell::default(),
            now: Cell::new(Moment::now()),
        }
    }

    fn set(&self, pid: u32, to: Looked) {
        self.are.borrow_mut().insert(id(pid), to);
    }

    fn pass(&self, time: Duration) {
        let now = self.now.get();
        self.now.set(Moment {
            steady: now.steady + time,
            wall: now.wall + time,
        });
    }
}

impl Processes for Stand {
    type Handle = ();

    fn look(&self, id: ProcId) -> Looked {
        self.are.borrow().get(&id).cloned().unwrap_or(Looked::Gone)
    }

    fn open(&self, id: ProcId) -> Option<()> {
        (!self.shut.contains(&id)).then_some(())
    }

    fn ask(&self, (): &(), id: ProcId) -> bool {
        if self.refuse.contains(&id) {
            return false;
        }
        self.asked.borrow_mut().push(id.pid);
        if self.end.contains(&id) {
            self.set(id.pid, Looked::Gone);
        }
        true
    }

    fn me(&self) -> u32 {
        ME
    }

    fn now(&self) -> Moment {
        self.now.get()
    }

    fn pause(&self, wait: Duration) {
        self.pass(wait);
    }
}

/// A host, its agent, and a shell that runs cargo with a compiler under it.
fn job() -> (Vec<Seen>, Plan) {
    let all = vec![
        seen(10, "/opt/cellix"),
        seen(11, "/opt/claude"),
        seen(20, "/bin/zsh"),
        seen(21, "/usr/bin/cargo"),
        seen(22, "/usr/bin/rustc"),
    ];
    let plan = Plan {
        agreed: all[..4].to_vec(),
        builds: vec![all[3].clone()],
        ends: all[2..].to_vec(),
    };
    (all, plan)
}

/// Sends `plan` as it is at both looks, with `then` done right after the second.
fn sent(stand: &Stand, plan: &Plan, then: impl Fn(&Stand)) -> Result<Sent, Nothing> {
    let order = Order::given(stand.now());
    let mut looks = 0;
    send(stand, &order, plan, &mut || {
        looks += 1;
        if looks == 2 {
            then(stand);
        }
        Ok(plan.clone())
    })
}

#[test]
fn a_job_is_asked_from_the_top_down() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let sent = sent(&stand, &plan, |_| {}).unwrap();
    assert_eq!(*stand.asked.borrow(), [20, 21, 22]);
    assert_eq!((sent.asked.len(), sent.skipped.len()), (3, 0));
}

#[test]
fn nothing_goes_to_the_rest_where_the_top_cant_be_asked() {
    let (all, plan) = job();
    let other = Looked::Is(seen(20, "/usr/bin/git"));
    for (to, why) in [
        (Looked::Gone, Nothing::Ended),
        (other, Nothing::Changed),
        (Looked::Unsure, Nothing::Refused),
    ] {
        let stand = Stand::of(&all);
        assert_eq!(sent(&stand, &plan, |s| s.set(20, to.clone())), Err(why));
        assert!(stand.asked.borrow().is_empty(), "{why:?}");
    }
    let mut stand = Stand::of(&all);
    stand.refuse.insert(id(20));
    assert_eq!(sent(&stand, &plan, |_| {}), Err(Nothing::Refused));
    assert!(stand.asked.borrow().is_empty());
}

#[test]
fn one_handle_or_one_look_missing_stops_all_of_it() {
    let (all, plan) = job();
    let mut stand = Stand::of(&all);
    stand.shut.insert(id(22));
    assert_eq!(sent(&stand, &plan, |_| {}), Err(Nothing::Refused));
    assert!(stand.asked.borrow().is_empty());

    let stand = Stand::of(&all);
    let unsure = sent(&stand, &plan, |s| s.set(22, Looked::Unsure));
    assert_eq!(unsure, Err(Nothing::Refused));
    assert!(stand.asked.borrow().is_empty());

    let stand = Stand::of(&all);
    let another = Seen {
        user: 0,
        ..all[4].clone()
    };
    let others = sent(&stand, &plan, |s| s.set(22, Looked::Is(another.clone())));
    assert_eq!(others, Err(Nothing::Refused));
    assert!(stand.asked.borrow().is_empty());
}

/// The shell stays the same process while its command goes from one to the next, even to one that
/// reads the same.
#[test]
fn what_changed_since_the_question_isnt_asked() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let mut next = plan.clone();
    next.agreed[3] = seen(31, "/usr/bin/cargo");
    let went = send(&stand, &order, &plan, &mut || Ok(next.clone()));
    assert_eq!(went, Err(Nothing::Changed));

    // Only at the second look, and only by its arguments.
    let order = Order::given(stand.now());
    let mut looks = 0;
    let went = send(&stand, &order, &plan, &mut || {
        looks += 1;
        let mut plan = plan.clone();
        plan.agreed[3].args = looks;
        Ok(plan)
    });
    assert_eq!((went, looks), (Err(Nothing::Changed), 2));

    // Right after it: a command that was named, and the session itself.
    for pid in [10, 11, 21] {
        let went = sent(&stand, &plan, |s| s.set(pid, Looked::Gone));
        assert_eq!(went, Err(Nothing::Changed), "{pid}");
        stand.set(
            pid,
            Looked::Is(all.iter().find(|s| s.id.pid == pid).unwrap().clone()),
        );
    }
    assert!(stand.asked.borrow().is_empty());
}

/// As a test that begins while the handles are had: the second look doesn't give the job any more.
#[test]
fn what_appears_at_the_last_look_stops_all_of_it() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let mut looks = 0;
    let went = send(&stand, &order, &plan, &mut || {
        looks += 1;
        if looks == 1 {
            Ok(plan.clone())
        } else {
            Err(Nothing::Changed)
        }
    });
    assert_eq!((went, looks), (Err(Nothing::Changed), 2));
    assert!(stand.asked.borrow().is_empty());
}

#[test]
fn another_compiler_is_no_change() {
    let (mut all, plan) = job();
    all.push(seen(23, "/usr/bin/rustc"));
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let mut looks = 0;
    let went = send(&stand, &order, &plan, &mut || {
        looks += 1;
        let mut plan = plan.clone();
        if looks == 2 {
            stand.set(22, Looked::Gone);
            plan.ends[2] = all[5].clone();
        }
        Ok(plan)
    });
    assert_eq!(went.unwrap().skipped, []);
    assert_eq!(*stand.asked.borrow(), [20, 21, 23]);
}

#[test]
fn a_child_that_changed_after_the_top_was_asked_is_skipped_and_one_that_ended_is_known() {
    struct Late(Stand, Looked);
    impl Processes for Late {
        type Handle = ();
        fn look(&self, id: ProcId) -> Looked {
            self.0.look(id)
        }
        fn open(&self, id: ProcId) -> Option<()> {
            self.0.open(id)
        }
        fn ask(&self, handle: &(), id: ProcId) -> bool {
            self.0.set(22, self.1.clone());
            self.0.ask(handle, id)
        }
        fn me(&self) -> u32 {
            ME
        }
        fn now(&self) -> Moment {
            self.0.now()
        }
        fn pause(&self, wait: Duration) {
            self.0.pause(wait);
        }
    }
    let (all, plan) = job();
    let changed = Looked::Is(seen(22, "/usr/bin/git"));
    for (now, skipped, gone) in [
        (changed, vec![id(22)], Vec::new()),
        (Looked::Gone, Vec::new(), vec![id(22)]),
    ] {
        let stand = Late(Stand::of(&all), now);
        let order = Order::given(stand.now());
        let went = send(&stand, &order, &plan, &mut || Ok(plan.clone())).unwrap();
        let is = Sent {
            asked: vec![id(20), id(21)],
            skipped,
            gone,
        };
        assert_eq!(went, is);
        assert_eq!(*stand.0.asked.borrow(), [20, 21]);
    }
    // As the handles are had, before anything is asked.
    let stand = Stand::of(&all);
    let went = sent(&stand, &plan, |stand| stand.set(22, Looked::Gone)).unwrap();
    assert_eq!(
        (went.asked, went.gone),
        (vec![id(20), id(21)], vec![id(22)])
    );
}

/// Does something at a process's nth look, as one that hangs lets time go by.
struct At<'a, P = Stand> {
    stand: &'a P,
    pid: u32,
    nth: usize,
    does: &'a dyn Fn(&P),
    looks: Cell<usize>,
    /// How often that one had been looked at as the first signal went.
    before: Cell<Option<usize>>,
}

impl<'a, P> At<'a, P> {
    /// Only counts the looks at `pid`.
    fn over(stand: &'a P, pid: u32) -> Self {
        Self::the(stand, (pid, 0), &|_| {})
    }

    fn the(stand: &'a P, (pid, nth): (u32, usize), does: &'a dyn Fn(&P)) -> Self {
        Self {
            stand,
            pid,
            nth,
            does,
            looks: Cell::new(0),
            before: Cell::new(None),
        }
    }
}

impl<P: Processes<Handle = ()>> Processes for At<'_, P> {
    type Handle = ();
    fn look(&self, id: ProcId) -> Looked {
        if id.pid == self.pid {
            self.looks.set(self.looks.get() + 1);
            if self.looks.get() == self.nth {
                (self.does)(self.stand);
            }
        }
        self.stand.look(id)
    }
    fn open(&self, id: ProcId) -> Option<()> {
        self.stand.open(id)
    }
    fn ask(&self, handle: &(), id: ProcId) -> bool {
        if self.before.get().is_none() {
            self.before.set(Some(self.looks.get()));
        }
        self.stand.ask(handle, id)
    }
    fn me(&self) -> u32 {
        ME
    }
    fn now(&self) -> Moment {
        self.stand.now()
    }
    fn pause(&self, wait: Duration) {
        self.stand.pause(wait);
    }
}

/// One whose every look takes that long.
struct Slow<'a>(&'a Stand, Duration);

impl Processes for Slow<'_> {
    type Handle = ();
    fn look(&self, id: ProcId) -> Looked {
        self.0.pass(self.1);
        self.0.look(id)
    }
    fn open(&self, id: ProcId) -> Option<()> {
        self.0.open(id)
    }
    fn ask(&self, handle: &(), id: ProcId) -> bool {
        self.0.ask(handle, id)
    }
    fn me(&self) -> u32 {
        ME
    }
    fn now(&self) -> Moment {
        self.0.now()
    }
    fn pause(&self, wait: Duration) {
        self.0.pause(wait);
    }
}

/// The top's last look hangs: past the time, or while the window goes. The order can still be
/// taken back then, and no signal goes when the look comes back (codex-review on e8a27ee80, 2).
#[test]
fn a_last_look_that_hangs_leaves_the_order_to_the_window() {
    const LAST: usize = 3;
    let (all, plan) = job();
    let run = |does: &dyn Fn(&Stand, &Order)| {
        let stand = Stand::of(&all);
        let order = Order::given(stand.now());
        let hangs = |stand: &Stand| does(stand, &order);
        let at = At::the(&stand, (20, LAST), &hangs);
        let went = send(&at, &order, &plan, &mut || Ok(plan.clone()));
        assert_eq!(at.looks.get(), LAST, "it was the last look");
        let asked = stand.asked.borrow().len();
        (went, asked, at.before.get())
    };
    // Its last look is before it's taken: none between that and the signal.
    let (went, asked, before) = run(&|_, _| {});
    assert_eq!((went.is_ok(), asked, before), (true, 3, Some(LAST)));

    let (went, asked, _) = run(&|stand, _| stand.pass(Duration::from_secs(21)));
    assert_eq!((went, asked), (Err(Nothing::Late), 0), "past the time");
    // As the window does at five seconds, and as it closes.
    let (went, asked, _) = run(&|stand, order| {
        stand.pass(IN_TIME);
        assert!(order.expire(), "the window can still take it back");
    });
    assert_eq!((went, asked), (Err(Nothing::Late), 0));
    let (went, asked, _) = run(&|_, order| assert!(order.expire(), "closed in time"));
    assert_eq!((went, asked), (Err(Nothing::Late), 0));
}

/// After the top was asked, a look at one of the rest that hangs is no reason to ask it later.
#[test]
fn nothing_is_asked_long_after_the_answer() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    // Twice as the handles are had, once among what was agreed to, then right before it's asked.
    let hangs = |stand: &Stand| stand.pass(Duration::from_secs(30));
    let at = At::the(&stand, (21, 4), &hangs);
    let went = send(&at, &order, &plan, &mut || Ok(plan.clone())).unwrap();
    assert_eq!(*stand.asked.borrow(), [20]);
    assert_eq!((went.asked, went.skipped.len()), (vec![id(20)], 2));
    assert_eq!(at.looks.get(), 4);
}

/// Once the time is over the rest aren't even looked at: a look can hang.
#[test]
fn nothing_is_looked_at_once_the_time_is_over() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let hangs = |stand: &Stand| stand.pass(Duration::from_secs(30));
    // Cargo's look hangs, and rustc's third, right before it would be asked, never comes.
    let slow = At::the(&stand, (21, 4), &hangs);
    let last = At::over(&slow, 22);
    let went = send(&last, &order, &plan, &mut || Ok(plan.clone())).unwrap();
    assert_eq!((went.asked, went.skipped.len()), (vec![id(20)], 2));
    assert_eq!(last.looks.get(), 2, "as its handle was had, at both looks");
}

/// A compiler nobody was told of is never asked, whichever look finds it first (codex-review on
/// 26eb79aec, 3).
#[test]
fn compilers_end_only_in_a_group_that_was_announced() {
    let (all, with) = job();
    let without = Plan {
        builds: Vec::new(),
        ends: all[2..4].to_vec(),
        ..with.clone()
    };
    // Any number will do that tells the two apart.
    let number = |plan: &Plan| plan.builds.len() as u64;
    let run = |asked: &Plan, looks: [&Plan; 2]| {
        let stand = Stand::of(&all);
        let order = Order::given(stand.now());
        let mut looks = looks.into_iter().cloned();
        let mut plan = || Ok(looks.next().expect("two looks"));
        let went = send_offered(&stand, &order, number(asked), &number, &mut plan);
        let asked = stand.asked.borrow().clone();
        (went.map(|sent| sent.asked.len()), asked)
    };
    let nobody = (Err(Nothing::Changed), vec![]);
    assert_eq!(run(&without, [&with, &with]), nobody, "at the first look");
    assert_eq!(run(&without, [&without, &with]), nobody, "at the second");
    assert_eq!(run(&without, [&without, &without]), (Ok(2), vec![20, 21]));
    // Announced, they come and go.
    assert_eq!(run(&with, [&with, &with]), (Ok(3), vec![20, 21, 22]));
    assert_eq!(run(&with, [&with, &without]), (Ok(2), vec![20, 21]));
    // Of another build than the one announced.
    let mut other = with.clone();
    other.builds = vec![all[2].clone()];
    assert_eq!(run(&with, [&with, &other]), nobody);
    // One that's in no group and wasn't named either.
    let mut stray = with.clone();
    stray.builds.clear();
    assert_eq!(run(&stray, [&stray, &stray]), nobody);
}

/// The five seconds are the clock's, with what the looks take in them, and one there was no time
/// for isn't known: not that it runs, nor that it ended.
#[test]
fn how_they_are_is_told_in_time_however_long_a_look_takes() {
    let (all, _) = job();
    let mut stand = Stand::of(&all);
    stand.end.insert(id(20));
    stand.ask(&(), id(20));
    let begun = stand.now().steady;
    let slow = Slow(&stand, Duration::from_millis(100));
    let how = after(&slow, &[id(20), id(21)], Duration::from_secs(5));
    assert_eq!(how.ended, [id(20)]);
    assert_eq!([how.runs, how.unknown].concat(), [id(21)]);
    let took = stand.now().steady.duration_since(begun);
    assert!(took <= Duration::from_millis(5100), "{took:?}");

    let slow = Slow(&stand, Duration::from_secs(6));
    let how = after(&slow, &[id(21), id(22)], Duration::from_secs(5));
    let is = After {
        runs: vec![id(21)],
        unknown: vec![id(22)],
        ..After::default()
    };
    assert_eq!(how, is, "the second wasn't looked at");
}

/// The window never looks here: the sender keeps the time by itself.
#[test]
fn a_look_that_hangs_past_the_time_sends_nothing() {
    let (all, plan) = job();
    for hangs in [1, 2] {
        let stand = Stand::of(&all);
        let order = Order::given(stand.now());
        let mut looks = 0;
        let went = send(&stand, &order, &plan, &mut || {
            looks += 1;
            if looks == hangs {
                stand.pass(Duration::from_secs(6));
            }
            Ok(plan.clone())
        });
        assert_eq!(went, Err(Nothing::Late));
        assert!(stand.asked.borrow().is_empty());
        assert!(order.expire(), "it's over for the window too");
    }
}

#[test]
fn an_order_the_window_let_go_of_is_never_sent() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let went = send(&stand, &order, &plan, &mut || {
        assert!(order.expire());
        Ok(plan.clone())
    });
    assert_eq!(went, Err(Nothing::Late));
    assert!(stand.asked.borrow().is_empty());
}

#[test]
fn an_order_is_sent_once() {
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let again = || send(&stand, &order, &plan, &mut || Ok(plan.clone()));
    assert!(again().is_ok());
    assert_eq!(again(), Err(Nothing::Late));
    assert_eq!(*stand.asked.borrow(), [20, 21, 22]);
    assert!(!order.expire(), "what was sent isn't said not to have been");
}

/// Both at the same moment, many times: always one of them, never both.
#[test]
fn either_the_window_or_the_sender_has_an_order() {
    let (all, plan) = job();
    for _ in 0..500 {
        let stand = Stand::of(&all);
        let order = Arc::new(Order::given(stand.now()));
        let gate = Arc::new(std::sync::Barrier::new(2));
        let window = {
            let (order, gate) = (order.clone(), gate.clone());
            std::thread::spawn(move || {
                gate.wait();
                order.expire()
            })
        };
        let mut looks = 0;
        let went = send(&stand, &order, &plan, &mut || {
            looks += 1;
            if looks == 2 {
                gate.wait();
            }
            Ok(plan.clone())
        });
        assert_ne!(went.is_ok(), window.join().unwrap());
        assert_eq!(went.is_ok(), !stand.asked.borrow().is_empty());
    }
}

/// The clock that only goes forward can stand still while the machine sleeps.
#[test]
fn an_answer_from_before_the_machine_slept_is_late() {
    let given = Moment::now();
    let order = Order::given(given);
    let hour = Duration::from_secs(3600);
    assert!(!order.late(given));
    for wall in [given.wall + hour, given.wall - hour] {
        assert!(order.late(Moment { wall, ..given }));
    }
    let steady = given.steady + IN_TIME;
    assert!(order.late(Moment { steady, ..given }));
}

#[test]
fn only_one_that_is_proven_gone_has_ended() {
    let (all, plan) = job();
    let mut stand = Stand::of(&all);
    stand.end.insert(id(20));
    let sent = sent(&stand, &plan, |_| {}).unwrap();
    stand.set(22, Looked::Unsure);
    let after = after(&stand, &sent.asked, Duration::from_secs(5));
    let is = After {
        ended: vec![id(20)],
        runs: vec![id(21)],
        unknown: vec![id(22)],
    };
    assert_eq!(after, is);
}

#[test]
fn a_tool_is_known_by_its_name_where_tools_are_installed() {
    let home = Path::new("/Users/you");
    let known = |file: &str| tool(Path::new(file), Some(home));
    assert_eq!(known("/bin/zsh"), Some(Tool::Shell));
    assert_eq!(known("/usr/bin/git"), Some(Tool::Other));
    assert_eq!(
        known("/opt/homebrew/Cellar/ripgrep/14.1/bin/rg"),
        Some(Tool::Other)
    );
    assert_eq!(known("/Users/you/.cargo/bin/cargo"), Some(Tool::Other));
    let rustc = "/Users/you/.rustup/toolchains/stable-aarch64-apple-darwin/bin/rustc";
    assert_eq!(known(rustc), Some(Tool::Compiler));
    assert_eq!(
        known("/usr/bin/x86_64-linux-gnu-gcc-13"),
        Some(Tool::Compiler)
    );
    assert_eq!(
        known("/usr/bin/x86_64-linux-gnu-ld.bfd"),
        Some(Tool::Compiler)
    );
    for not in [
        // The right name in any folder.
        "/Users/you/project/git",
        "/tmp/bin/git",
        "/Users/you/project/target/debug/cargo",
        "/Users/you/.cargo/bin/own/git",
        "/Users/other/.cargo/bin/git",
        "/usr/binaries/git",
        "/usr/bin/../../tmp/git",
        "git",
        // What cargo built, an agent, and what runs scripts.
        "/Users/you/project/target/debug/deps/app-1f0c",
        "/usr/bin/claude",
        "/Users/you/.cargo/bin/codex",
        "/usr/bin/python3",
        "/opt/homebrew/Cellar/node/25.0/bin/node",
        "/usr/bin/git (deleted)",
        "/usr/bin/x86_64-linux-gnu-python-3",
    ] {
        assert_eq!(known(not), None, "{not}");
    }
    assert_eq!(tool(Path::new("/Users/you/.cargo/bin/cargo"), None), None);
}

/// A program this test starts, ended with it.
struct Own(std::process::Child);

impl Own {
    /// `sleep`, by its real file, once it runs that: a moment before it's still this test.
    fn sleeps(system: &System) -> (Self, Seen) {
        let sleep = std::process::Command::new("/bin/sleep").arg("60").spawn();
        let own = Self(sleep.unwrap());
        let pid = own.0.id();
        for _ in 0..200 {
            let started = crate::hold::started_of(pid);
            let is = started.map(|started| system.look(ProcId { pid, started }));
            if let Some(Looked::Is(seen)) = is
                && seen.file.file_name().is_some_and(|name| name == "sleep")
            {
                return (own, seen);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("the sleep never ran");
    }
}

impl Drop for Own {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn a_real_program_is_asked_and_ends_and_another_with_its_number_isnt() {
    let system = System::new();
    let (mut own, seen) = Own::sleeps(&system);
    assert_eq!(system.look(seen.id), Looked::Is(seen.clone()));

    // One that started at another time isn't it.
    let mut other = seen.clone();
    other.id.started += 1;
    let plan = |one: &Seen| Plan {
        agreed: vec![one.clone()],
        builds: Vec::new(),
        ends: vec![one.clone()],
    };
    let order = Order::given(system.now());
    let is = plan(&other);
    let went = send(&system, &order, &is, &mut || Ok(is.clone()));
    assert_eq!(went, Err(Nothing::Ended));
    assert!(own.0.try_wait().unwrap().is_none(), "it still runs");

    let order = Order::given(system.now());
    let is = plan(&seen);
    let went = send(&system, &order, &is, &mut || Ok(is.clone())).unwrap();
    assert_eq!(went.asked, [seen.id]);
    use std::os::unix::process::ExitStatusExt;
    assert_eq!(own.0.wait().unwrap().signal(), Some(libc::SIGTERM));
    let after = after(&system, &went.asked, Duration::from_secs(5));
    assert_eq!(after.ended, [seen.id]);
}

#[test]
fn a_signal_never_goes_to_a_group_the_system_or_this_program() {
    let system = System::new();
    for pid in [0, 1, std::process::id(), u32::MAX] {
        assert!(system.open(ProcId { pid, started: 0 }).is_none(), "{pid}");
    }
}

/// The top was asked, and the last look at its child hangs. The window gives up at twenty seconds
/// and may stop something else, whether it waited or its page was shut, and the child isn't asked
/// when that look comes back (codex-review on 7240ac0fb, 6).
#[test]
fn a_look_that_hangs_between_signals_holds_up_no_other_stop() {
    use super::stopping::{Came, One};
    use std::sync::mpsc::channel;
    for shut in [false, true] {
        let given = Moment::now();
        let later = |by| {
            let by = Duration::from_secs(by);
            Moment {
                steady: given.steady + by,
                wall: given.wall + by,
            }
        };
        let one = One::default();
        let (tell, hangs) = channel();
        let (go, wait) = channel::<()>();
        let (told, went) = channel();
        // Its own clock stands, so only the window can have ended the order.
        let send = move |order: &Order| {
            let (all, plan) = job();
            let stand = Stand::of(&all);
            stand.now.set(given);
            let hang = |_: &Stand| {
                tell.send(()).unwrap();
                let _ = wait.recv();
            };
            let at = At::the(&stand, (21, 4), &hang);
            let sent = super::stop::send(&at, order, &plan, &mut || Ok(plan.clone()));
            let asked = stand.asked.borrow().clone();
            told.send((asked, sent.clone())).unwrap();
            sent
        };
        let mut first = one.begin(given, send, |_| After::default()).ok().unwrap();
        hangs.recv().unwrap();
        let begin = |at: Moment| {
            let send = move |order: &Order| {
                assert!(order.claim(at));
                Ok(Sent {
                    asked: Vec::new(),
                    skipped: Vec::new(),
                    gone: Vec::new(),
                })
            };
            one.begin(at, send, |_| After::default())
        };
        assert_eq!(begin(later(9)).err(), Some(Nothing::Busy), "it may go on");
        let kept = if shut {
            drop(first);
            None
        } else {
            assert_eq!(first.poll(later(19)), None);
            assert_eq!(first.poll(later(20)), Some(Came::Unsure));
            Some(first)
        };
        let second = begin(later(20));
        assert!(second.is_ok(), "shut: {shut}");

        go.send(()).unwrap();
        let (asked, sent) = went.recv().unwrap();
        assert_eq!(asked, [20], "no child, shut: {shut}");
        assert_eq!(sent.unwrap().skipped.len(), 2);
        drop(kept);
    }
}

/// The top's signal fails, and the look for why hangs: the order is over before that.
#[test]
fn a_signal_that_failed_holds_up_no_other_stop() {
    let (all, plan) = job();
    let mut stand = Stand::of(&all);
    stand.refuse.insert(id(20));
    let order = Order::given(stand.now());
    let hangs = |_: &Stand| assert!(!order.active(), "nothing goes by it any more");
    // Its fourth look, after the three before the signal.
    let at = At::the(&stand, (20, 4), &hangs);
    let went = send(&at, &order, &plan, &mut || Ok(plan.clone()));
    assert_eq!(went, Err(Nothing::Refused));
    assert_eq!(at.looks.get(), 4);
    assert!(stand.asked.borrow().is_empty());
}

/// While a signal goes the order is held, however late it is, and each next one takes it anew.
#[test]
fn an_order_is_held_across_each_signal() {
    struct Holds<'a>(&'a Stand, &'a Order, Cell<usize>);
    impl Processes for Holds<'_> {
        type Handle = ();
        fn look(&self, id: ProcId) -> Looked {
            self.0.look(id)
        }
        fn open(&self, id: ProcId) -> Option<()> {
            self.0.open(id)
        }
        fn ask(&self, handle: &(), id: ProcId) -> bool {
            let now = self.0.now();
            let late = Duration::from_secs(60);
            self.1.retire(Moment {
                steady: now.steady + late,
                wall: now.wall + late,
            });
            assert!(self.1.active(), "it's being sent");
            self.2.set(self.2.get() + 1);
            self.0.ask(handle, id)
        }
        fn me(&self) -> u32 {
            ME
        }
        fn now(&self) -> Moment {
            self.0.now()
        }
        fn pause(&self, wait: Duration) {
            self.0.pause(wait);
        }
    }
    let (all, plan) = job();
    let stand = Stand::of(&all);
    let order = Order::given(stand.now());
    let holds = Holds(&stand, &order, Cell::new(0));
    let went = send(&holds, &order, &plan, &mut || Ok(plan.clone())).unwrap();
    assert_eq!((went.asked.len(), holds.2.get()), (3, 3));
}

/// Where the first signal failed, a look for why that hangs, or ends as a panic does, is never
/// told as a job that may have been asked (codex-review on ac845cc92).
#[test]
fn a_failed_signal_is_told_as_nothing_sent_whatever_the_look_for_why_does() {
    use super::stopping::{Came, One};
    use std::sync::mpsc::channel;
    for panics in [false, true] {
        let given = Moment::now();
        let later = |by| {
            let by = Duration::from_secs(by);
            Moment {
                steady: given.steady + by,
                wall: given.wall + by,
            }
        };
        let (tell, hangs) = channel();
        let (go, wait) = channel::<()>();
        let send = move |order: &Order| {
            let (all, plan) = job();
            let mut stand = Stand::of(&all);
            stand.now.set(given);
            stand.refuse.insert(id(20));
            let hang = |_: &Stand| {
                tell.send(()).unwrap();
                let _ = wait.recv();
                if panics {
                    // With nothing printed.
                    std::panic::resume_unwind(Box::new(()));
                }
            };
            let at = At::the(&stand, (20, 4), &hang);
            super::stop::send(&at, order, &plan, &mut || Ok(plan.clone()))
        };
        let one = One::default();
        let mut stopping = one.begin(given, send, |_| After::default()).ok().unwrap();
        hangs.recv().unwrap();
        let refused = Some(Came::Nothing(Nothing::Refused));
        if panics {
            go.send(()).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(20);
            let came = loop {
                let came = stopping.poll(given);
                if came.is_some() || std::time::Instant::now() > deadline {
                    break came;
                }
                std::thread::sleep(Duration::from_millis(1));
            };
            assert_eq!(came, refused);
        } else {
            assert_eq!(stopping.poll(later(19)), None);
            assert_eq!(stopping.poll(later(20)), refused);
            go.send(()).unwrap();
        }
    }
}
