//! Two real state links. All process identities, readings and stop orders
//! here come from a stand-in. No system process is opened or signalled.
use super::state_harness::*;
use super::*;
use crate::machine::{After, Watch};
use crate::workspaces::machine_tests::short;
use cellix_wire::machine::{Busy, Came, MOST_ROWS, Notice, Press, ProcId, Sample};
use cellix_wire::state::{Action, Change, Delta, Outcome, SHELL};

const JOB: ProcId = ProcId {
    pid: 10,
    started: 1,
};

fn watch(client: &mut StateClient, opening: u64) {
    let out = client.state.watch_machine(opening);
    client.out(out);
}

fn press(client: &mut StateClient, press: Press) {
    let out = client
        .state
        .window
        .act_on(&client.state.replica, SHELL, Action::Machine(press));
    client.out(out);
}

fn ask(core: &mut Core, client: &mut StateClient) -> u64 {
    let revision = client.state.machine.revision;
    press(client, Press::Ask { revision, id: JOB });
    settle(core, &mut [client]);
    let Some(Notice::Asked {
        question, id: JOB, ..
    }) = client.state.machine.notice.take()
    else {
        panic!("no Stop offered: {:?}", client.replies)
    };
    question
}

#[test]
fn state_machine_show_from_the_palette_and_sign_opens_only_the_asking_window() {
    let (_dir, mut core) = two_files();
    core.app.machine_totals(&short().machine);
    let mut a = StateClient::attach(&mut core, (150, 42));
    let mut b = StateClient::attach(&mut core, (88, 40));
    // Start installs a fresh Window. The terminal supplies its foot after that.
    settle(&mut core, &mut [&mut a, &mut b]);
    a.state.window.foot.framed = true;
    b.state.window.foot.framed = true;
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.grid.text().contains("Memory short"));
    a.input(Input::Key {
        key: Key::Char('p'),
        mods: Mods {
            ctrl: true,
            shift: true,
            ..Default::default()
        },
        repeat: false,
    });
    a.typed("Show Machine");
    a.key(Key::Enter, false);
    settle(&mut core, &mut [&mut a, &mut b]);
    let requests = |client: &StateClient| {
        client
            .said
            .iter()
            .filter(|msg| {
                matches!(
                    msg,
                    ServerMsg::Workspace(cellix_wire::WorkspaceAsk::Above(
                        cellix_wire::AboveTab::Machine
                    ))
                )
            })
            .count()
    };
    assert_eq!((requests(&a), requests(&b)), (1, 0), "{}", a.grid.text());
    press_word(&mut b, "Memory short");
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!((requests(&a), requests(&b)), (1, 1));
}

#[test]
fn state_machine_reads_once_for_two_widths_and_goes_idle_with_the_last_watcher() {
    let (_dir, mut core) = two_files();
    let (asked, read) = std::sync::mpsc::channel();
    core.feed_machine(
        Watch::by(move |first| {
            asked.send(first).unwrap();
            short()
        }),
        |_| Some(1),
    );
    let mut a = StateClient::attach(&mut core, (40, 40));
    let mut b = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(read.try_recv().is_err());
    watch(&mut a, 1);
    watch(&mut b, 1);
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs.iter().all(|c| c.state.machine.sample.is_some())
    });
    assert_eq!(read.try_recv(), Ok(true));
    assert!(read.try_recv().is_err());
    let first = a.state.machine.sample.take().unwrap();
    assert_eq!(first, b.state.machine.sample.take().unwrap());
    assert_eq!(first.reading.unwrap(), short());
    watch(&mut a, 0);
    settle(&mut core, &mut [&mut a, &mut b]);
    let now = Instant::now() + Duration::from_secs(3);
    core.step(now);
    assert_eq!(read.recv_timeout(Duration::from_secs(10)), Ok(false));
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs[1].state.machine.sample.is_some()
    });
    assert!(a.state.machine.sample.is_none());
    drop(b);
    core.step(now + Duration::from_secs(3));
    core.step(now + Duration::from_secs(6));
    assert!(read.recv_timeout(Duration::from_millis(100)).is_err());
}

thread_local! {
    static START: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

fn start(pid: u32) -> Option<u64> {
    (pid == JOB.pid).then(|| START.with(|n| n.get()))
}

fn reader(core: &mut Core) -> std::sync::mpsc::Receiver<crate::machine::Wanted> {
    START.with(|n| n.set(1));
    let (tell, got) = std::sync::mpsc::channel();
    let watch = Watch::by(|_| short()).that_stops(
        false,
        || {},
        move |wanted, how| {
            assert_eq!(how, "sent");
            tell.send(wanted).unwrap();
        },
        |id| After {
            runs: vec![id],
            ..After::default()
        },
    );
    core.feed_machine(watch, start);
    got
}

#[test]
fn state_machine_stop_is_private_single_use_and_reports_after_the_page_closes() {
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    let mut b = StateClient::attach(&mut core, (108, 50));
    settle(&mut core, &mut [&mut a, &mut b]);
    watch(&mut a, 1);
    watch(&mut b, 1);
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs.iter().all(|c| c.state.machine.revision != 0)
    });
    let question = ask(&mut core, &mut a);
    assert!(b.state.machine.notice.is_none());
    press(
        &mut b,
        Press::Answer {
            question,
            stop: true,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(b.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
    press(
        &mut a,
        Press::Answer {
            question,
            stop: true,
        },
    );
    watch(&mut a, 0);
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs[0].state.machine.stopped.is_some()
    });
    let sent = got.try_recv().unwrap();
    assert_eq!((sent.id, sent.offer), (JOB, 7));
    assert_eq!(sent.socket, PathBuf::from("/made-up/Claude 1.sock"));
    assert!(matches!(
        a.state.machine.stopped.take(),
        Some(Notice::Stopped {
            came: Came::Asked { .. },
            ..
        })
    ));
    assert!(b.state.machine.stopped.is_none());
    press(
        &mut a,
        Press::Answer {
            question,
            stop: true,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
}

#[test]
fn state_machine_a_question_dies_with_its_opening_even_when_the_job_survives() {
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    let mut b = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a, &mut b]);
    watch(&mut a, 1);
    watch(&mut b, 1);
    settle_until(&mut core, &mut [&mut a, &mut b], |cs| {
        cs.iter().all(|c| c.state.machine.revision != 0)
    });
    let question = ask(&mut core, &mut a);
    let revision = a.state.machine.revision;
    watch(&mut a, 0);
    watch(&mut a, 2);
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.state.machine.revision, revision);
    press(
        &mut a,
        Press::Answer {
            question,
            stop: true,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
    let next = ask(&mut core, &mut a);
    assert_ne!(question, next);
    press(
        &mut a,
        Press::Answer {
            question: next,
            stop: false,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    press(
        &mut a,
        Press::Answer {
            question: next,
            stop: true,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
}

#[test]
fn state_machine_slow_link_rechecks_process_start_even_before_the_next_reading() {
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a]);
    watch(&mut a, 1);
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.machine.revision != 0
    });
    let revision = a.state.machine.revision;
    // The pid has changed hands while the question is in the pipe.
    press(&mut a, Press::Ask { revision, id: JOB });
    START.with(|s| s.set(2));
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.machine.notice.is_none());
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    START.with(|s| s.set(1));
    let question = ask(&mut core, &mut a);
    press(
        &mut a,
        Press::Answer {
            question,
            stop: true,
        },
    );
    START.with(|s| s.set(2));
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
}

#[test]
fn state_machine_rechecks_the_offer_and_refuses_a_late_row_or_a_job_frames_cannot_stop() {
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a]);
    watch(&mut a, 1);
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.machine.revision != 0
    });
    let revision = a.state.machine.revision;
    let question = ask(&mut core, &mut a);
    let mut next = short();
    next.workspaces[1].sessions[0].jobs[0].stops = false;
    core.shared.machine.publish(Ok(next));
    press(
        &mut a,
        Press::Answer {
            question,
            stop: true,
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    // A press outlives one reading that crossed it, never two.
    let mut next = short();
    next.workspaces[1].sessions[0].jobs[0].stops = false;
    core.shared.machine.publish(Ok(next));
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.machine.revision > revision + 1
    });
    let new = a.state.machine.revision;
    press(
        &mut a,
        Press::Go {
            revision,
            session: 0,
        },
    );
    press(
        &mut a,
        Press::Ask {
            revision: new,
            id: JOB,
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.machine.notice.is_none());
    assert!(got.try_recv().is_err());
    assert!(
        a.replies
            .iter()
            .filter(|r| r.outcome == Outcome::Rejected)
            .count()
            >= 3
    );
    press(
        &mut a,
        Press::Go {
            revision: new,
            session: 0,
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert!(matches!(
        a.state.machine.notice,
        Some(Notice::Go { session: 0, .. })
    ));
}

#[test]
fn state_machine_oversized_watches_and_older_links_cannot_request_a_process_table() {
    let (_dir, mut core) = two_files();
    core.app.machine_totals(&short().machine);
    let mut a = StateClient::attach(&mut core, (88, 40));
    let mut b = StateClient::attach_at(&mut core, (88, 40), 106);
    let (server, mut conn) = cellix_wire::Pipe::pair();
    conn.send(&hello(12, cellix_wire::state::VERSION, (88, 40)))
        .unwrap();
    core.connect(server).unwrap();
    let mut old = FrameClient {
        conn,
        mirror: grid::Mirror::new(),
        bitmaps: ledger::Held::new(),
        copied: vec![],
    };
    settle(&mut core, &mut [&mut a, &mut b]);
    assert!(a.state.replica.shell.memory_tip.is_some());
    assert!(b.state.replica.shell.memory_tip.is_none());
    press(
        &mut a,
        Press::Watch {
            generation: 1,
            rows: u32::MAX,
        },
    );
    press(
        &mut b,
        Press::Watch {
            generation: 1,
            rows: MOST_ROWS as u32,
        },
    );
    settle(&mut core, &mut [&mut a, &mut b]);
    for client in [&a, &b] {
        assert_eq!(client.replies.last().unwrap().outcome, Outcome::Rejected);
        assert!(client.state.machine.sample.is_none());
        assert_eq!(client.frames, 0);
    }
    assert_eq!(old.take(), 0);
    assert!(old.mirror.grid().width() > 0);
}

#[test]
fn state_machine_late_readings_do_not_mix_and_a_bad_batch_copies_nothing() {
    let (_dir, mut core) = two_files();
    let mut a = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a]);
    let _ = a.state.watch_machine(2);
    let mut sample = Sample {
        generation: 2,
        revision: 7,
        reading: Ok(short()),
    };
    let delta = |a: &mut StateClient, changes| {
        let r = &a.state.replica;
        let batch = Delta {
            epoch: r.epoch,
            base: r.seq,
            seq: r.seq + 1,
            through: 0,
            changes,
        };
        let out = a.state.take(ServerMsg::Delta(batch));
        a.out(out);
    };
    let reading = |s: &Sample| Change::Machine(Box::new(s.clone()));
    delta(&mut a, vec![reading(&sample)]);
    sample.revision = 6;
    delta(&mut a, vec![reading(&sample)]);
    sample.generation = 1;
    sample.revision = 10;
    delta(&mut a, vec![reading(&sample)]);
    assert_eq!(a.state.machine.sample.as_ref().unwrap().revision, 7);
    let before = a.state.replica.seq;
    sample.generation = 2;
    let job = sample.reading.as_mut().unwrap().workspaces[1].sessions[0].jobs[0].clone();
    sample.reading.as_mut().unwrap().workspaces[1].sessions[0]
        .jobs
        .push(job);
    delta(
        &mut a,
        vec![
            Change::Copy {
                id: SHELL,
                text: "partial".into(),
            },
            reading(&sample),
        ],
    );
    assert_eq!(a.state.replica.seq, before);
    assert_eq!(a.state.machine.revision, 7);
    assert!(a.copied.is_empty());
    assert!(!a.state.problems.is_empty());
    sample.reading = Err("x".repeat(cellix_wire::machine::MOST_BYTES));
    assert!(sample.cost().is_none());
}

/// Publishes a reading and waits for the window to have it: with no event it goes at the
/// server's next tick.
fn arrives(core: &mut Core, a: &mut StateClient, busy: Busy) {
    let was = a.state.machine.revision;
    core.shared.machine.publish(Ok(busy));
    settle_until(core, &mut [a], |cs| cs[0].state.machine.revision > was);
}

/// A new reading comes by itself every little while, so on a slow link many a press crosses
/// one. What was pressed is compared, not everything else on the page.
#[test]
fn state_machine_a_press_that_crosses_a_new_reading_still_finds_its_row() {
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a]);
    watch(&mut a, 1);
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.machine.revision != 0
    });
    // One more workspace, first: every row after it has moved. It's sent before the press comes.
    let more = || {
        let mut busy = short();
        let mut first = busy.workspaces[1].clone();
        first.folder = "/elsewhere".into();
        first.sessions.truncate(1);
        first.sessions[0].socket = "/elsewhere/a.sock".into();
        first.sessions[0].jobs.clear();
        busy.workspaces.insert(0, first);
        busy
    };
    for sent in [true, false] {
        let revision = a.state.machine.revision;
        if sent {
            arrives(&mut core, &mut a, more());
            assert_eq!(a.state.machine.revision, revision + 1);
        } else {
            core.shared.machine.publish(Ok(more()));
        }
        press(&mut a, Press::Ask { revision, id: JOB });
        settle(&mut core, &mut [&mut a]);
        let Some(Notice::Asked { question, .. }) = a.state.machine.notice.take() else {
            panic!("sent {sent}: {:?}", a.replies)
        };
        press(
            &mut a,
            Press::Answer {
                question,
                stop: false,
            },
        );
        settle(&mut core, &mut [&mut a]);
    }
    // Back to the first reading's rows: the session is another row by then, and the same one.
    let revision = a.state.machine.revision;
    arrives(&mut core, &mut a, short());
    press(
        &mut a,
        Press::Go {
            revision,
            session: 1,
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert!(
        matches!(a.state.machine.notice.take(), Some(Notice::Go { revision: of, session: 1, .. }) if of == revision),
        "{:?}",
        a.replies
    );
    // The one that has gone is no other's row.
    let refused = a.replies.len();
    arrives(&mut core, &mut a, more());
    let revision = a.state.machine.revision;
    arrives(&mut core, &mut a, short());
    press(
        &mut a,
        Press::Go {
            revision,
            session: 0,
        },
    );
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.machine.notice.is_none());
    assert!(a.replies.len() > refused);
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
}

/// Stop names all it would end: with one more process in the job it's another offer, which
/// the window hasn't shown.
#[test]
fn state_machine_refuses_a_stop_whose_job_changed_as_the_press_crossed_it() {
    use cellix_wire::machine::Stop;
    let (_dir, mut core) = two_files();
    let got = reader(&mut core);
    let mut a = StateClient::attach(&mut core, (88, 40));
    settle(&mut core, &mut [&mut a]);
    watch(&mut a, 1);
    settle_until(&mut core, &mut [&mut a], |cs| {
        cs[0].state.machine.revision != 0
    });
    let revision = a.state.machine.revision;
    let mut next = short();
    let Some(Stop::Ends(ends)) = &mut next.workspaces[1].sessions[0].jobs[0].stop else {
        panic!("no offer to change")
    };
    ends.offer += 1;
    arrives(&mut core, &mut a, next);
    press(&mut a, Press::Ask { revision, id: JOB });
    settle(&mut core, &mut [&mut a]);
    assert!(a.state.machine.notice.is_none());
    assert_eq!(a.replies.last().unwrap().outcome, Outcome::Rejected);
    assert!(got.try_recv().is_err());
}
