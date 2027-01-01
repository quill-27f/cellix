//! The Agents list by urgency, driven through the app and read off the drawn grid.

use std::fs;
use std::time::{Duration, Instant};

use cellix_agent::{AgentEvent, AgentState, Request};
use cellix_input::{Event, Mods, MouseEvent, MouseKind};
use cellix_render::Grid;
use tempfile::TempDir;

use super::App;

fn project() -> (TempDir, App) {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("alpha.txt"), "first line\n").unwrap();
    let app = App::new(dir.path().to_path_buf(), (130, 36));
    (dir, app)
}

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

/// The Agents list by urgency: who needs you, then who's done and not yet looked at, then
/// who's working, then who's idle, each section with how many are in it and none that's
/// empty; a row is the agent's mark, its name, how long since what it's doing changed, and
/// that.
#[test]
fn the_agents_list_puts_who_needs_you_first() {
    let (_dir, mut app) = project();
    app.turn_at = Some(2);
    let event = |session: &str, agent: &str, state: AgentState, detail: &str| {
        Request::Agent(AgentEvent {
            session: session.into(),
            agent: agent.into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    };
    // Each with a tab here: the list shows no agent running outside Cellix.
    for (agent, session) in [
        ("Claude Code", "a"),
        ("Codex", "b"),
        ("Gemini", "c"),
        ("Codex", "d"),
    ] {
        app.tab_for(agent, session);
    }
    app.serve(event("a", "Claude Code", AgentState::Working, "Working"));
    app.serve(event("b", "Codex", AgentState::Working, "Working"));
    app.serve(event("b", "Codex", AgentState::Idle, "Finished"));
    app.serve(event("c", "Gemini", AgentState::NeedsYou, "Allow Bash?"));
    app.serve(event("d", "Codex", AgentState::Idle, "Ready"));
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let text = grid.text();
    let lines: Vec<&str> = text.lines().collect();
    let at = |words: &str| {
        (lines.iter().position(|line| line.contains(words)))
            .unwrap_or_else(|| panic!("no {words}: {text}"))
    };
    let (needs, done, working, idle) = (
        at("NEEDS YOU 1"),
        at("DONE 1"),
        at("WORKING 1"),
        at("IDLE 1"),
    );
    assert!(needs < done && done < working && working < idle, "{text}");
    // What it's asking is on the row under its own; its pill says what it wants, in the word
    // a notification of it says. Each by the name other agents reach it by, its tab saying no
    // more than its program (#199).
    assert!(
        lines[needs + 1].contains("✦ gemini-1")
            && lines[needs + 1].contains(crate::above::approval_word())
    );
    assert!(lines[needs + 2].contains("Allow Bash?"), "{text}");
    assert!(lines[needs + 1].contains("<1m"), "how long since: {text}");
    assert!(lines[done + 1].contains("⬡ codex-1") && lines[done + 1].contains('●'));
    assert!(lines[working + 1].contains("✻ claude-1"));
    assert!(
        lines[working + 1].contains(cellix_render::spinner::FRAMES[2]),
        "turning: {text}"
    );
    assert!(lines[idle + 1].contains("⬡ codex-2") && !lines[idle + 1].contains('●'));
    // A section with nobody in it isn't there.
    app.serve(event("c", "Gemini", AgentState::Working, "Working"));
    let text = screen(&app).text();
    assert!(
        !text.contains("NEEDS YOU") && text.contains("WORKING 2"),
        "{text}"
    );
    // Done stays done until the agent is looked at: a press on its row brings its tab forward.
    let grid = screen(&app);
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("⬡ codex-1") && grid.row_text(*y).contains('●'));
    let y = y.expect("the done row");
    let row = grid.row_text(y);
    let x = row[..row.find("codex-1").unwrap()].chars().count() as u16;
    app.handle(mouse(MouseKind::Left, x, y));
    assert_eq!(app.dock.active, Some(1), "its tab, in front");
    app.run(cellix_input::Command::ListAgents);
    let text = screen(&app).text();
    assert!(!text.contains("DONE") && text.contains("IDLE 2"), "{text}");
}

/// How long ago stands in one column down the list, an idle row's too: every row keeps room at
/// its end as wide as the "needs you" chip, whatever its state, and an idle row's is empty. The
/// row that needs you had its time pushed six columns left of the others', and an idle row's
/// time, moved to its row's end, stood 139 px right of every other row's, in the column the
/// states are in (the release review of 0.12.0, m2-agents-urgency). For a while this test had
/// an idle row's time end where the chip does; it's back to one column for every row.
#[test]
fn the_agents_lists_times_stand_in_one_column() {
    let (_dir, mut app) = project();
    let event = |session: &str, agent: &str, state: AgentState, detail: &str| {
        Request::Agent(AgentEvent {
            session: session.into(),
            agent: agent.into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    };
    for (agent, session) in [
        ("Claude Code", "a"),
        ("Codex", "b"),
        ("Gemini", "c"),
        ("Codex", "d"),
    ] {
        app.tab_for(agent, session);
    }
    app.serve(event("a", "Claude Code", AgentState::Working, "Working"));
    app.serve(event("b", "Codex", AgentState::Idle, "Finished"));
    app.serve(event("c", "Gemini", AgentState::NeedsYou, "Allow Bash?"));
    app.serve(event("d", "Codex", AgentState::Idle, "Ready"));
    app.run(cellix_input::Command::ListAgents);
    // On cells: where each row's "<1m" ends, and nothing after an idle row's.
    let grid = screen(&app);
    let is_idle = |row: &str, at: usize| row[at + 3..].trim().is_empty();
    let mut ends = Vec::new();
    for y in 0..grid.height() {
        let row = grid.row_text(y);
        let Some(at) = row.find("<1m") else { continue };
        ends.push((row[..at].chars().count() + 3, is_idle(&row, at)));
    }
    // Gemini asking, a Codex done unseen and Claude Code working; the other Codex idle, its
    // state's room empty.
    let idle = ends.iter().filter(|(_, idle)| *idle).count();
    assert_eq!((ends.len(), idle), (4, 1), "{}", grid.text());
    assert!(
        ends.windows(2).all(|w| w[0].0 == w[1].0),
        "{ends:?}\n{}",
        grid.text()
    );
    // With pictures: the same right edge for every painted time, the idle row's too, short of
    // the chip's end by the chip's room.
    app.set_measure(std::rc::Rc::new(cellix_render::FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let unit = cellix_render::UNIT;
    let row_of = |y: i32| grid.row_text((y / unit) as u16);
    let times: Vec<(i32, bool)> = (grid.paint.iter())
        .filter_map(|p| match p {
            cellix_render::Paint::Text { x, y, text, .. } if text == "<1m" => {
                let row = row_of(*y);
                let at = row.find("<1m")?;
                Some((*x, is_idle(&row, at)))
            }
            _ => None,
        })
        .collect();
    assert_eq!(times.len(), 4, "{times:?}");
    assert_eq!(times.iter().filter(|t| t.1).count(), 1, "{times:?}");
    assert!(times.windows(2).all(|w| w[0].0 == w[1].0), "{times:?}");
    let chip_end = (grid.paint.iter())
        .find_map(|p| match p {
            cellix_render::Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if *fill != app.theme().sidebar.bg
                && row_of(bounds.y + bounds.h / 2).contains(crate::above::approval_word())
                && bounds.w < unit * 14
                && bounds.w > unit * 3 =>
            {
                Some(bounds.x + bounds.w)
            }
            _ => None,
        })
        .expect("the chip's wash");
    assert!(
        chip_end - times[0].0 > unit * 3,
        "the times end at {}, the chip at {chip_end}",
        times[0].0
    );
}

/// Where no row shows a state, there's no column of states for the times to stand clear of:
/// they end at the row's end, as the commands under START do. With every agent idle the times
/// stood 130 px short of it, keeping the room of a chip nothing drew (#126, 14-agents).
#[test]
fn with_no_state_shown_the_times_end_at_the_rows_end() {
    use cellix_render::{FontMeasure, Measure, Paint};
    let (_dir, mut app) = project();
    // A command to compare with whatever is installed: Linux CI has no agent CLI at all.
    app.agents.pretend_installed(&["claude"]);
    for session in ["a", "b"] {
        app.tab_for("Claude Code", session);
        app.serve(Request::Agent(AgentEvent {
            session: session.into(),
            agent: "Claude Code".into(),
            state: AgentState::Idle,
            detail: "Ready".into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
    }
    app.run(cellix_input::Command::ListAgents);
    // On cells: "<1m" ends in the column "claude" does.
    let grid = screen(&app);
    let end_of = |word: &str| {
        (0..grid.height()).find_map(|y| {
            let row = grid.row_text(y);
            let at = row.find(word)?;
            row[at + word.len()..]
                .trim()
                .is_empty()
                .then(|| row[..at].chars().count() + word.chars().count())
        })
    };
    let time = end_of("<1m").unwrap_or_else(|| panic!("no time\n{}", grid.text()));
    let command = end_of("claude").unwrap_or_else(|| panic!("no command\n{}", grid.text()));
    assert_eq!(time, command, "\n{}", grid.text());
    // With pictures: where their ink ends, to a pixel.
    let measure = FontMeasure::new(17, 37);
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 37)));
    let grid = screen(&app);
    let ends: Vec<(String, f32)> = (grid.paint.iter())
        .filter_map(|p| match p {
            Paint::Text {
                x,
                text,
                font,
                align_right,
                ..
            } if text == "<1m" || text == "claude" => {
                let x = *x as f32 / cellix_render::UNIT as f32;
                // A right-aligned text's x is where it ends.
                let wide = if *align_right {
                    0.0
                } else {
                    measure.width(text, *font)
                };
                Some((text.clone(), x + wide))
            }
            _ => None,
        })
        .collect();
    let time = ends
        .iter()
        .find(|(t, _)| t == "<1m")
        .expect("a painted time")
        .1;
    let command = ends
        .iter()
        .find(|(t, _)| t == "claude")
        .expect("a painted command")
        .1;
    assert!(
        (time - command).abs() * 17.0 < 1.0,
        "the time ends at {time:.2} columns, the command at {command:.2}"
    );
}

#[test]
fn how_long_ago_is_said_in_a_few_letters() {
    use crate::agents::ago;
    let now = Instant::now();
    assert_eq!(ago(now), "<1m");
    assert_eq!(ago(now - Duration::from_secs(5 * 60 + 3)), "5m");
    assert_eq!(ago(now - Duration::from_secs(2 * 3600 + 40)), "2h");
    assert_eq!(ago(now - Duration::from_secs(3 * 86_400)), "3d");
}

/// A helper an agent started always stands under it, a step in, whatever it's doing: in a
/// section of its own it read as one more agent (0.11.0's release review, 172). One asking the
/// person brings its agent and the agent's other helpers up to "NEEDS YOU", where agents come
/// in the order they came.
#[test]
fn a_helper_stands_under_the_agent_that_started_it() {
    use crate::agents::{Row, Urgency, ordered};
    let row = |session: &str, urgency, parent: Option<&str>| Row {
        icon: cellix_render::Icon::AgentCodex,
        name: session.to_string(),
        urgency,
        since: None,
        ago: None,
        detail: String::new(),
        session: session.to_string(),
        parent: parent.map(str::to_string),
        usage: None,
        warn: false,
        title: String::new(),
        family: Default::default(),
    };
    let rows = vec![
        row("idle", Urgency::Idle, None),
        row("helper", Urgency::NeedsYou, Some("lead")),
        row("lead", Urgency::Working, None),
        row("asking", Urgency::NeedsYou, None),
        row("worker", Urgency::Working, Some("lead")),
    ];
    let order: Vec<(&str, u8)> = ordered(&rows)
        .into_iter()
        .map(|(r, d)| (r.name.as_str(), d))
        .collect();
    assert_eq!(
        order,
        [
            ("lead", 0),
            ("helper", 1),
            ("worker", 1),
            ("asking", 0),
            ("idle", 0)
        ]
    );
    // Answered, the lead stands with the working, its helpers under it whatever they do.
    let mut rows = rows;
    rows[1].urgency = Urgency::Done;
    let order: Vec<(&str, u8)> = ordered(&rows)
        .into_iter()
        .map(|(r, d)| (r.name.as_str(), d))
        .collect();
    assert_eq!(
        order,
        [
            ("asking", 0),
            ("lead", 0),
            ("helper", 1),
            ("worker", 1),
            ("idle", 0)
        ]
    );
}

/// An agent's name stands on the line of the time at its row's end, bold or not, on every row
/// with room: it stood 2 px under it (ui-expert, 0.41). Measured in the picture.
#[test]
fn a_name_stands_on_its_times_line() {
    use cellix_render::{FontMeasure, Paint, Rasterizer, SoftwareRasterizer, UNIT};
    let (_dir, mut app) = project();
    for (session, state) in [("a", AgentState::Working), ("b", AgentState::Idle)] {
        app.tab_for("Claude Code", session);
        app.serve(Request::Agent(AgentEvent {
            session: session.into(),
            agent: "Claude Code".into(),
            state,
            detail: "Ready".into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
    }
    app.run(cellix_input::Command::ListAgents);
    for (wide, tall, set) in [(17, 50, 36), (19, 56, 40), (17, 54, 36), (17, 37, 36)] {
        app.set_measure(std::rc::Rc::new(
            FontMeasure::new(wide, tall).with_type_row(set),
        ));
        let grid = screen(&app);
        let mut raster = SoftwareRasterizer::new(wide, tall)
            .expect("fonts are in the binary")
            .with_type_row(set);
        let mut seen = 0;
        for y in 0..grid.height() {
            let words: Vec<(&str, i32, bool)> = (grid.paint_on_row(y))
                .filter_map(|p| match p {
                    Paint::Text {
                        text,
                        x,
                        align_right,
                        ..
                    } => Some((&**text, *x, *align_right)),
                    _ => None,
                })
                .collect();
            let name = words
                .iter()
                .find(|(text, _, _)| text.starts_with("claude-"));
            let time = words.iter().find(|(text, _, _)| *text == "<1m");
            let (Some(name), Some(time)) = (name, time) else {
                continue;
            };
            seen += 1;
            let image = raster.row(&grid, y);
            // The foot of the ink in two columns from `x`, of letters with no tails.
            let foot = |x: i32| {
                let from = (x * wide as i32 / UNIT) as usize;
                let at = |x: usize, y: usize| image.rgb[(y * image.width + x) * 3];
                (0..image.height)
                    .rev()
                    .find(|y| {
                        (from + 2..from + 2 * wide - 4)
                            .any(|x| at(x, *y).abs_diff(at(from - 3, *y)) > 60)
                    })
                    .expect("ink")
            };
            assert!(time.2, "the time ends at its column");
            let (name, time) = (foot(name.1), foot(time.1 - 2 * UNIT));
            assert_eq!(name, time, "the name's foot and the time's at {tall}");
        }
        assert!(seen >= 2, "both rows at {tall}: {seen}");
    }
}

/// Every agent has a row, however long the chain it stands at the end of, and one asking there
/// brings the whole family up; agents the records have under one another in a ring have
/// theirs, each once (codex-review on #250).
#[test]
fn every_agent_has_a_row_however_deep_it_stands() {
    use crate::agents::{Row, Urgency, ordered, steps_in};
    let row = |name: String, urgency, parent: Option<String>| Row {
        icon: cellix_render::Icon::AgentCodex,
        name: name.clone(),
        urgency,
        since: None,
        ago: None,
        detail: String::new(),
        session: name,
        parent,
        usage: None,
        warn: false,
        title: String::new(),
        family: Default::default(),
    };
    let mut rows = vec![row("busy".into(), Urgency::Working, None)];
    rows.extend((0..14).map(|i| {
        let over = (i > 0).then(|| format!("a{}", i - 1));
        let asks = if i == 13 {
            Urgency::NeedsYou
        } else {
            Urgency::Idle
        };
        row(format!("a{i}"), asks, over)
    }));
    let order = ordered(&rows);
    let names: Vec<&str> = order.iter().map(|(r, _)| r.name.as_str()).collect();
    let mut expected: Vec<String> = (0..14).map(|i| format!("a{i}")).collect();
    expected.push("busy".into());
    assert_eq!(names, expected);
    assert_eq!(order[13].1, 13);
    assert_eq!(steps_in(order[13].1, 40), 2, "drawn no further in");
    // In the panel, under the one heading.
    let (_dir, mut app) = project();
    app.run(cellix_input::Command::ListAgents);
    let grid = {
        let mut grid = Grid::new(60, 44, app.background());
        let area = cellix_render::Rect::new(0, 0, 60, 44);
        let theme = crate::theme::Theme::default();
        let look = (
            &cellix_render::CellMeasure as &dyn cellix_render::Measure,
            &theme,
        );
        app.agents
            .draw(&mut grid, area, (0, &rows, 0.0), None, look);
        grid
    };
    let text = grid.text();
    let at = |word: &str| text.find(word).unwrap_or_else(|| panic!("{word}: {text}"));
    assert!(at("NEEDS YOU") < at("a13") && at("a13") < at("WORKING"));

    let ring = vec![
        row("x".into(), Urgency::Idle, Some("y".into())),
        row("y".into(), Urgency::Idle, Some("x".into())),
        row("self".into(), Urgency::Idle, Some("self".into())),
        row("top".into(), Urgency::Idle, None),
    ];
    let mut names: Vec<&str> = ordered(&ring)
        .iter()
        .map(|(r, _)| r.name.as_str())
        .collect();
    names.sort_unstable();
    assert_eq!(names, ["self", "top", "x", "y"]);
}

/// A lead folded over a helper that asks says which of them asks and what, on a row as tall
/// as that takes, never its own words under the helper's pill (codex-review on #250).
#[test]
fn a_folded_lead_says_which_helper_asks_and_what() {
    use crate::agents::{Family, Row, Urgency};
    let row = |name: &str, urgency, detail: &str, parent: Option<&str>, folded| Row {
        icon: cellix_render::Icon::AgentCodex,
        name: name.to_string(),
        urgency,
        since: None,
        ago: None,
        detail: detail.to_string(),
        session: name.to_string(),
        parent: parent.map(str::to_string),
        usage: None,
        warn: false,
        title: String::new(),
        family: Family {
            folded,
            ..Family::default()
        },
    };
    let (_dir, mut app) = project();
    app.run(cellix_input::Command::ListAgents);
    // One whose own words take a second row, and one whose don't.
    for own in ["Compiling 40%", "Working"] {
        let mut rows = vec![
            row("lead", Urgency::Working, own, None, Some(true)),
            row("ports", Urgency::NeedsYou, "Run lsof?", Some("lead"), None),
            row("gate", Urgency::Idle, "", Some("lead"), None),
            row("after", Urgency::NeedsYou, "Which port?", None, None),
        ];
        let draw = |app: &App, rows: &[Row]| {
            let mut grid = Grid::new(60, 44, app.background());
            let area = cellix_render::Rect::new(0, 0, 60, 44);
            let theme = crate::theme::Theme::default();
            let look = (
                &cellix_render::CellMeasure as &dyn cellix_render::Measure,
                &theme,
            );
            app.agents.draw(&mut grid, area, (0, rows, 0.0), None, look);
            (0..44).map(|y| grid.row_text(y)).collect::<Vec<_>>()
        };
        let said = draw(&app, &rows);
        let lead = said
            .iter()
            .position(|l| l.contains("lead"))
            .expect("the lead");
        assert!(said[lead + 1].contains("ports: Run lsof?"), "{said:#?}");
        assert!(said[lead + 2].contains("after"), "{said:#?}");
        assert!(!said.iter().any(|l| l.contains("Compiling")), "{said:#?}");
        // A press on either of its rows is on it, and the next row is the next one's.
        let area = cellix_render::Rect::new(0, 0, 60, 44);
        for (y, name) in [(lead, "lead"), (lead + 1, "lead"), (lead + 2, "after")] {
            let hit = app.agents.hit(area, y as u16, 0, &rows);
            let on = matches!(&hit, Some(crate::agents::Hit::Agent(id)) if id == name);
            assert!(on, "row {y}: {name}");
        }
        // Answered, it says its own again.
        rows[1].urgency = Urgency::Idle;
        rows[1].detail.clear();
        let said = draw(&app, &rows);
        assert_eq!(
            said.iter().any(|l| l.contains("Compiling")),
            own != "Working"
        );
        assert!(!said.iter().any(|l| l.contains("ports:")), "{said:#?}");
    }
    // The pill is the helper's own, however long the name before what it asks.
    let long = "a-helper-with-quite-a-long-name";
    for (detail, want) in [
        (
            "Claude asks: Which port?",
            cellix_components::want::Want::Question,
        ),
        ("Run lsof?", cellix_components::want::Want::Approval),
    ] {
        let rows = [
            row("lead", Urgency::Working, "Working", None, Some(true)),
            row(long, Urgency::NeedsYou, detail, Some("lead"), None),
        ];
        let shown = crate::agents::as_shown(&rows[0], &rows);
        assert_eq!(shown.detail, format!("{long}: {detail}"));
        assert_eq!(crate::agents::want_of(&shown), want);
        assert_eq!(crate::agents::want_of(&rows[1]), want);
    }
}

/// What an agent that needs the person says is what a notification says (#154): the pill of
/// its want, in the approval amber, with its shape and its verb, APPROVE for a permission and
/// ANSWER for a question, on pictures and on cells alike. The tag of its own, lower-case and
/// tinted, was a second component for one thing.
#[test]
fn an_agent_that_needs_you_says_it_in_the_pill_a_notification_has() {
    use cellix_render::{FontMeasure, Paint};
    for (detail, verb) in [
        ("Allow Bash?", crate::above::approval_word()),
        ("Gemini asks: Which branch?", "ANSWER"),
    ] {
        for pictures in [false, true] {
            let (_dir, mut app) = project();
            if pictures {
                app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
            }
            app.tab_for("Gemini", "c");
            app.serve(Request::Agent(AgentEvent {
                session: "c".into(),
                agent: "Gemini".into(),
                state: AgentState::NeedsYou,
                detail: detail.into(),
                folder: "/w".into(),
                pid: None,
                transcript: String::new(),
                name: String::new(),
                prompt: String::new(),
                by: None,
            }));
            app.run(cellix_input::Command::ListAgents);
            let grid = screen(&app);
            let text = grid.text();
            let row = text
                .lines()
                .find(|line| line.contains("gemini-1") && line.contains("<1m"))
                .unwrap_or_else(|| panic!("the row: {text}"));
            assert!(row.contains(verb), "{verb} in {row:?} ({pictures})");
            assert!(!row.contains("needs you"), "{row:?} ({pictures})");
            if pictures {
                let amber = app.theme().approval;
                let pill = grid
                    .paint
                    .iter()
                    .any(|p| matches!(p, Paint::Panel { fill: Some(f), .. } if *f == amber));
                assert!(pill, "a pill of the approval amber");
            } else {
                // It ends where the rows' other last words do, whatever its verb.
                let ends = |line: &str| line.trim_end().chars().count();
                let shell = text.lines().find(|l| l.trim_end().ends_with(" shell"));
                let shell = shell.unwrap_or_else(|| panic!("Terminal's row: {text}"));
                assert_eq!(ends(row), ends(shell), "{row:?} against {shell:?}");
            }
        }
    }
}

/// The pill that says an agent needs you stands in its row's middle with its words (#154;
/// its height and the air round its words are `above`'s, where a notification has it).
#[test]
fn the_needs_you_pill_stands_in_its_rows_middle() {
    use cellix_render::{FontMeasure, Paint, UNIT, stood};
    let (_dir, mut app) = project();
    let (row, line) = (50.0, 36.0);
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    app.tab_for("Gemini", "c");
    app.serve(Request::Agent(AgentEvent {
        session: "c".into(),
        agent: "Gemini".into(),
        state: AgentState::NeedsYou,
        detail: "Allow Bash?".into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let y = (0..grid.height())
        .find(|y| {
            grid.row_text(*y).contains(crate::above::approval_word())
                && grid.row_text(*y).contains("gemini-1")
        })
        .expect("the row that needs you");
    let (top, bottom) = (i32::from(y) * UNIT, i32::from(y + 1) * UNIT);
    let amber = app.theme().approval;
    let chip = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            fill: Some(fill),
            ..
        } if bounds.y >= top && bounds.y < bottom && *fill == amber && bounds.w > UNIT * 3 => {
            Some(*bounds)
        }
        _ => None,
    });
    let chip = chip.expect("the chip");
    let (chip_top, chip_high) = stood(chip.y, chip.h, row, line);
    let high = chip_high;
    // In its row's middle, where its words are.
    let middle = f32::from(y) * row + row / 2.0;
    assert!(
        (chip_top + high / 2.0 - middle).abs() <= 1.0,
        "its middle at {} where the row's is {middle}",
        chip_top + high / 2.0
    );
    // Its words' ink in its middle, measured in the picture: capitals as far from the pill's
    // top as from its foot (0.11.0's final review, T9, as the chip had it).
    let rows = super::strip_tests::picture(&grid, y);
    let (from, to) = (
        (chip.x as f32 / UNIT as f32 * 17.0) as usize + 2,
        ((chip.x + chip.w) as f32 / UNIT as f32 * 17.0) as usize - 2,
    );
    // The picture is the row's own, from its top.
    let top = chip_top - f32::from(y) * row;
    // Its fill, at its middle before its shape.
    let fill = rows[(top + high / 2.0) as usize][from + 4];
    let inked: Vec<usize> = (top.ceil() as usize + 1..(top + high) as usize - 1)
        // Clear of its round corners, over the words and not the shape.
        .filter(|line| {
            rows[*line][from + (to - from) / 3..to - 10]
                .iter()
                .any(|p| super::strip_tests::apart(*p, fill))
        })
        .collect();
    let (ink_top, ink_foot) = (inked[0] as f32, inked[inked.len() - 1] as f32 + 1.0);
    let (over, under) = (ink_top - top, top + high - ink_foot);
    assert!(
        (over - under).abs() <= 1.5,
        "{over} px over its words' ink and {under} under it"
    );
}

/// A step that failed, marked `==failed==` as a transcript has it, is a chip in the failed
/// colour's tint, its word in that colour with 12 px either side: it was a highlighter's
/// amber, 2 px past the word (0.11.0's final review, T9, 65-67).
#[test]
fn a_failed_step_is_a_chip_of_the_failed_colour() {
    use cellix_render::{FontMeasure, Paint, UNIT};
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("transcript.md");
    fs::write(&page, "- Bash `cargo test orders` · ==failed==\n").unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (130, 36));
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    app.open(&page).unwrap();
    let grid = screen(&app);
    let theme = *app.theme();
    let tint = theme.failed_tint();
    let chip = grid.paint.iter().find_map(|p| match p {
        Paint::Panel {
            bounds,
            fill: Some(fill),
            ..
        } if *fill == tint => Some(*bounds),
        _ => None,
    });
    let chip = chip.expect("a chip in the failed colour's tint");
    assert!(
        !grid.paint.iter().any(|p| matches!(p,
            Paint::Panel { fill: Some(fill), .. } if *fill == theme.highlighter())),
        "no highlighter's amber"
    );
    let word = grid.paint.iter().find_map(|p| match p {
        Paint::Text { x, text, color, .. } if text.trim() == "failed" => {
            Some((*x, text.clone(), *color))
        }
        _ => None,
    });
    let (x, text, color) = word.expect("the word, painted on its own");
    assert_eq!(color, theme.deleted(), "in the failed colour");
    let px = |units: i32| units as f32 / UNIT as f32 * 17.0;
    let measure = FontMeasure::new(17, 50).with_type_row(36);
    let wide = cellix_render::Measure::width(&measure, &text, cellix_render::Font::default());
    let lead = text.len() - text.trim_start().len();
    let spaces =
        cellix_render::Measure::width(&measure, &text[..lead], cellix_render::Font::default());
    let start = px(x) + spaces * 17.0;
    let end = px(x) + wide * 17.0
        - cellix_render::Measure::width(
            &measure,
            &text[text.trim_end().len()..],
            cellix_render::Font::default(),
        ) * 17.0;
    let (before, after) = (start - px(chip.x), px(chip.x + chip.w) - end);
    assert!(
        (11.0..=13.0).contains(&before) && (11.0..=13.0).contains(&after),
        "{before} px before the word, {after} after it"
    );
    // On cells, where nothing is painted, the word stands on the tint itself.
    let mut cells = App::new(dir.path().to_path_buf(), (130, 36));
    cells.open(&page).unwrap();
    let grid = screen(&cells);
    let y = (0..grid.height())
        .find(|y| grid.row_text(*y).contains("failed"))
        .expect("its row");
    let at = grid.row_text(y).find("failed").unwrap();
    let column = grid.row_text(y)[..at].chars().count() as u16;
    assert_eq!(grid.cell(column, y).style.bg, cells.theme().failed_tint());
}

/// A line that parts a list in the side pane runs from where its rows start to where they
/// end, as far in from the pane's right edge as from its left, measured in what's painted:
/// the Agents list's under its agents, beside START's "shell" and a "needs you" chip, and the
/// Inbox's when it's empty. They ended 6 to 9 px short of the rows, two columns in from the
/// pane's edge where the rows' ends are a column and a half in (the release review of 0.12.0,
/// 14-agents, 51-agent-copilot-asks, 51-inbox-empty).
#[test]
fn a_lists_lines_end_where_its_rows_end() {
    use cellix_render::{FontMeasure, Paint, UNIT};
    let (_dir, mut app) = project();
    // The line under START parts it from the agents installed, so there are some whatever
    // this machine has: CI's runners have none, and with none there's no line to measure.
    app.agents.pretend_installed(&["claude", "codex", "gemini"]);
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    app.tab_for("Gemini", "c");
    app.serve(Request::Agent(AgentEvent {
        session: "c".into(),
        agent: "Gemini".into(),
        state: AgentState::NeedsYou,
        detail: "Allow Bash?".into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    app.run(cellix_input::Command::ListAgents);
    let px = |units: i32| units as f32 / UNIT as f32 * 17.0;
    let border = app.theme().border;
    screen(&app);
    let area = app.dock_area().expect("the pane");
    let (pane_left, pane_right) = (
        (f32::from(area.x) + app.pane_edge()) * 17.0,
        f32::from(area.right()) * 17.0,
    );
    // The lines across the pane under its tabs, as (start, end) in pixels.
    let lines = |grid: &Grid| -> Vec<(f32, f32)> {
        (grid.paint.iter())
            .filter_map(|p| match p {
                Paint::Hairline { bounds, color }
                    if *color == border
                        && bounds.h == 0
                        && bounds.y >= i32::from(area.y + 1) * UNIT =>
                {
                    Some((px(bounds.x), px(bounds.x + bounds.w)))
                }
                _ => None,
            })
            .filter(|(start, end)| {
                end - start > 17.0 * 10.0 && *start > pane_left && *end < pane_right
            })
            .collect()
    };
    let grid = screen(&app);
    let found = lines(&grid);
    let rule = *found
        .last()
        .unwrap_or_else(|| panic!("the line under START: {found:?}"));
    // Where the rows end: START's "shell", and the chip that says Gemini needs you.
    let shell = (grid.paint.iter())
        .find_map(|p| match p {
            Paint::Text { x, text, .. } if text == "shell" => Some(px(*x)),
            _ => None,
        })
        .expect("shell");
    assert!(
        (rule.1 - shell).abs() < 0.5,
        "the line ends at {}, shell at {shell}",
        rule.1
    );
    let (left, right) = (rule.0 - pane_left, pane_right - rule.1);
    assert!(
        (left - right).abs() <= 1.0,
        "{left} px from the pane's left to the line, {right} from its end to the right"
    );
}

/// The words on a chip of their own colour's wash read at 4.5 to 1 or better on it, in both
/// themes and on a light terminal's white: in the light theme the "needs you" chip read at 4.28 and a
/// transcript's "failed" at 4.4 (the release review of 0.12.0, m2-agents-urgency-light and
/// 66-transcript-light). Read off what's painted: the chip's fill and its words' colour.
#[test]
fn a_chips_words_read_at_four_and_a_half_to_one_in_every_theme() {
    use crate::theme::{Theme, contrast};
    use cellix_render::{FontMeasure, Paint, Rgb};
    let dir = tempfile::tempdir().unwrap();
    let page = dir.path().join("transcript.md");
    fs::write(&page, "- Bash `cargo test orders` · ==failed==\n").unwrap();
    let themes = [
        Theme::named(Some("dark")),
        Theme::named(Some("light")),
        Theme::named(Some("light")).on_background(Rgb(255, 255, 255)),
    ];
    // The colour of the painted words `word`, and the fill of the panel under them.
    let chip = |grid: &Grid, word: &str| {
        let (x, color) = (grid.paint.iter())
            .find_map(|p| match p {
                Paint::Text { x, text, color, .. } if text.trim() == word => Some((*x, *color)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{word}, painted"));
        // Inside the word, past any spaces it starts with.
        let x = x + cellix_render::UNIT * 3 / 2;
        let fill = (grid.paint.iter()).rev().find_map(|p| match p {
            Paint::Panel {
                bounds,
                fill: Some(fill),
                ..
            } if bounds.x <= x
                && x < bounds.x + bounds.w
                && bounds.w < 50 * cellix_render::UNIT =>
            {
                Some(*fill)
            }
            _ => None,
        });
        (color, fill.unwrap_or_else(|| panic!("{word}'s chip")))
    };
    for theme in themes {
        let measure = std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36));
        let mut app = App::new(dir.path().to_path_buf(), (130, 36));
        app.set_measure(measure.clone());
        app.view.theme = theme;
        app.open(&page).unwrap();
        let (ink, ground) = chip(&screen(&app), "failed");
        assert_eq!(ground, theme.failed_tint(), "the failed colour's tint");
        let ratio = contrast(ink, ground);
        assert!(ratio >= 4.5, "failed: {ink:?} on {ground:?} is {ratio}");
        let (_dir, mut app) = project();
        app.set_measure(measure);
        app.view.theme = theme;
        app.tab_for("Gemini", "c");
        app.serve(Request::Agent(AgentEvent {
            session: "c".into(),
            agent: "Gemini".into(),
            state: AgentState::NeedsYou,
            detail: "Allow Bash?".into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        }));
        app.run(cellix_input::Command::ListAgents);
        // Its pill is a notification's: the approval amber, its verb in the ink that reads.
        let word = crate::above::approval_word();
        let (ink, ground) = chip(&screen(&app), word);
        assert_eq!(ground, theme.approval, "the approval amber");
        let ratio = contrast(ink, ground);
        assert!(ratio >= 4.5, "{word}: {ink:?} on {ground:?} is {ratio}");
    }
}

/// A row's end is as far in from the pane's right edge as its mark is from its left, so the
/// band under the pointer has as much air round what it holds on both sides, measured in the
/// picture: what stood at the row's end ended 36 px from the band's end, against 15 from its
/// start to the mark (0.11.0's review of `next`, m2-agents-urgency-hover).
#[test]
fn a_rows_band_has_the_same_air_either_side_of_what_it_holds() {
    use cellix_render::FontMeasure;
    let (_dir, mut app) = project();
    app.set_measure(std::rc::Rc::new(FontMeasure::new(17, 50).with_type_row(36)));
    let event = |state: AgentState, detail: &str| {
        Request::Agent(AgentEvent {
            session: "c".into(),
            agent: "Gemini".into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    };
    // Done behind another tab, so its row ends in the green dot.
    app.tab_for("Gemini", "c");
    app.tab_for("Codex", "d");
    app.serve(event(AgentState::Working, "Working"));
    app.serve(event(AgentState::Idle, "Finished"));
    app.run(cellix_input::Command::ListAgents);
    let grid = screen(&app);
    let y = (1..grid.height())
        .find(|y| grid.row_text(*y).contains("gemini-1") && grid.row_text(*y).contains('●'))
        .unwrap_or_else(|| panic!("the done row: {}", grid.text()));
    let row = grid.row_text(y);
    let x = row[..row.find("gemini-1").unwrap()].chars().count() as u16;
    app.handle(mouse(MouseKind::Move, x, y));
    let grid = screen(&app);
    let rows = super::strip_tests::picture(&grid, y);
    let band = app.theme().row_hover;
    // The band: the longest run of its colour across the row, over its words, whose round
    // corners take as much off both its ends.
    let middle = &rows[9];
    let mut best = (0, 0);
    let mut start = None;
    for (at, pixel) in middle
        .iter()
        .enumerate()
        .chain([(middle.len(), &cellix_render::Rgb(0, 0, 0))])
    {
        match (start, *pixel == band) {
            (None, true) => start = Some(at),
            (Some(from), false) => {
                if at - from > best.1 - best.0 {
                    best = (from, at);
                }
                start = None;
            }
            _ => {}
        }
    }
    let (from, to) = best;
    assert!(to - from > 400, "the band: {from}..{to}");
    // What it holds: anything off its colour inside it, its round ends left out.
    let inked: Vec<usize> = (from + 6..to - 6)
        .filter(|x| (12..38).any(|line| super::strip_tests::apart(rows[line][*x], band)))
        .collect();
    let (first, last) = (inked[0], inked[inked.len() - 1]);
    let (left, right) = (first - from, to - 1 - last);
    assert!(
        left.abs_diff(right) <= 2,
        "{left} px from the band's start to its mark, {right} from its end to the dot"
    );
}

/// An agent whose question waits stays under "NEEDS YOU" while its helpers' tools finish, and
/// goes back to working only when the one that asked goes on. A helper that ends answers what
/// it asked; one that asked nothing changes nothing, and a turn's end answers everything.
#[test]
fn an_agent_needs_you_until_the_one_that_asked_goes_on() {
    let (_dir, mut app) = project();
    app.turn_at = Some(2);
    let event = |state: AgentState, detail: &str, by: Option<&str>| {
        Request::Agent(AgentEvent {
            session: "a".into(),
            agent: "Claude Code".into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: by.map(str::to_string),
        })
    };
    app.tab_for("Claude Code", "a");
    app.run(cellix_input::Command::ListAgents);
    let shows = |app: &App, words: &str| screen(app).text().contains(words);
    app.serve(event(AgentState::Working, "Working", None));
    let question = "Claude Code asks: Which database?";
    app.serve(event(AgentState::NeedsYou, question, Some("")));
    assert!(shows(&app, "NEEDS YOU") && shows(&app, "Which database?"));
    // Claude Code's own notification, six seconds on, keeps what it asks.
    app.serve(event(
        AgentState::NeedsYou,
        "Claude needs your permission",
        None,
    ));
    assert!(shows(&app, "Which database?"), "{}", screen(&app).text());

    // Its helpers go on working: their tools finishing don't answer it.
    app.serve(event(AgentState::Working, "Working", Some("a1")));
    app.serve(event(AgentState::Working, "Working", Some("a2")));
    assert!(shows(&app, "NEEDS YOU"), "{}", screen(&app).text());
    assert!(shows(&app, "Which database?"));
    // A helper that asked nothing ends, and nothing changes.
    app.serve(event(
        AgentState::Working,
        cellix_agent::hook::HELPER_ENDED,
        Some("a2"),
    ));
    assert!(shows(&app, "NEEDS YOU"));

    // Answered: the agent's own next tool.
    app.serve(event(AgentState::Working, "Working", Some("")));
    assert!(!shows(&app, "NEEDS YOU"), "{}", screen(&app).text());
    assert!(shows(&app, "WORKING"));

    // A helper asks, and ends without a tool once denied: the asking ends with it.
    app.serve(event(
        AgentState::NeedsYou,
        "Claude Code asks to run rm -r build",
        Some("a1"),
    ));
    assert!(shows(&app, "NEEDS YOU"));
    app.serve(event(
        AgentState::Working,
        cellix_agent::hook::HELPER_ENDED,
        Some("a1"),
    ));
    assert!(!shows(&app, "NEEDS YOU") && shows(&app, "WORKING"));

    // Asking when the turn ends, as after an interrupt: the end of the turn answers it.
    app.serve(event(AgentState::NeedsYou, question, Some("")));
    app.serve(event(AgentState::Idle, "Waiting for you", None));
    assert!(!shows(&app, "NEEDS YOU"), "{}", screen(&app).text());
    app.serve(event(AgentState::Working, "Working", Some("a3")));
    assert!(shows(&app, "WORKING"));
}

/// Stop… asks with what the agent is doing, as its row says it: one idle between turns was said
/// to be working, as its program runs; one working, or waiting on the person, says so (ui-expert's
/// review of #199).
#[test]
fn stop_asks_with_what_the_agent_is_doing() {
    let (_dir, mut app) = project();
    app.tab_for("Codex", "d");
    let event = |state: AgentState, detail: &str| {
        Request::Agent(AgentEvent {
            session: "d".into(),
            agent: "Codex".into(),
            state,
            detail: detail.into(),
            folder: "/w".into(),
            pid: None,
            transcript: String::new(),
            name: String::new(),
            prompt: String::new(),
            by: None,
        })
    };
    for (state, detail, said) in [
        (AgentState::Idle, "Ready", "It's idle."),
        (AgentState::Working, "Working", "It's working."),
        (AgentState::NeedsYou, "Allow Bash?", "It's waiting on you."),
    ] {
        app.serve(event(state, detail));
        app.run(cellix_input::Command::ListAgents);
        let grid = screen(&app);
        let y = (0..grid.height())
            .find(|y| grid.row_text(*y).contains("codex-1"))
            .unwrap_or_else(|| panic!("its row: {}", grid.text()));
        let row = grid.row_text(y);
        let x = row[..row.find("codex-1").unwrap()].chars().count() as u16;
        app.handle(mouse(MouseKind::Right, x, y));
        let grid = screen(&app);
        let (y, row) = (0..grid.height())
            .map(|y| (y, grid.row_text(y)))
            .find(|(_, row)| row.contains("Stop…"))
            .unwrap_or_else(|| panic!("Stop…: {}", grid.text()));
        let x = row[..row.find("Stop…").unwrap()].chars().count() as u16;
        app.handle(mouse(MouseKind::Left, x + 1, y));
        app.handle(mouse(MouseKind::Up, x + 1, y));
        let text = screen(&app).text();
        assert!(
            text.contains("Stop codex-1?") && text.contains(said),
            "{detail}: {said}\n{text}"
        );
        app.handle(Event::Key(cellix_input::KeyEvent::plain(
            cellix_input::Key::Esc,
        )));
        app.run(cellix_input::Command::ListAgents);
    }
}

/// Peek says what the agent is doing as its row says it: an agent sent to the background
/// opens in peek, whose header said "starting", turning, beside its row's IDLE (#199).
#[test]
fn peek_says_what_its_row_says() {
    let (_dir, mut app) = project();
    app.tab_for("Codex", "d");
    app.serve(Request::Agent(AgentEvent {
        session: "d".into(),
        agent: "Codex".into(),
        state: AgentState::Idle,
        detail: "Ready".into(),
        folder: "/w".into(),
        pid: None,
        transcript: String::new(),
        name: String::new(),
        prompt: String::new(),
        by: None,
    }));
    let index = (app.dock.sessions.iter())
        .position(|s| s.called() == Some("codex-1"))
        .expect("codex-1");
    // With no other tab, the list shows in its place.
    app.send_to_background(index);
    assert!(
        screen(&app).text().contains("IDLE"),
        "{}",
        screen(&app).text()
    );
    app.open_agent_at(index);
    assert_eq!(app.peek.as_deref(), Some("codex-1"));
    let grid = screen(&app);
    let at = (0..grid.height())
        .find(|&y| {
            let row = grid.row_text(y);
            row.contains("codex-1") && row.contains("Open in Tab")
        })
        .unwrap_or_else(|| panic!("peek's header: {}", grid.text()));
    let header = grid.row_text(at);
    assert!(
        header.contains("idle") && !header.contains("starting"),
        "{header}"
    );
    // A row of room under the header's line before the agent's screen: its cursor, a cell
    // tall, stood 2 px under the line (#199's tour).
    let (_, cursor) = grid.cursor.expect("the agent's cursor");
    assert!(
        cursor >= at + 2,
        "cursor on row {cursor}, the header on {at}"
    );
}
