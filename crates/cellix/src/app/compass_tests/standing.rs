//! A research project's standing on its Research view, driven as a person would: the
//! scoreboard against the target, the best published result and production; whether the
//! results carry a paper; the literature scout's suggestions, one press from a planned run;
//! a bar that moved; and the ledger of ideas tried. Each on a study the test writes.

use super::*;

/// A day, as the files write it, `days` from today.
fn day(days_ago: u64) -> String {
    view_date(crate::compass::now_ms() - days_ago * model::DAY)
}

fn view_date(at: u64) -> String {
    crate::compass_view::iso_date(at)
}

/// A study on two datasets: published rows, production's number, a target set against
/// TIGER, two seeds of the method, a reproduced baseline, an ablation, an idea that didn't
/// hold and one still running, and the scout's suggestion, checked three days ago.
fn study() -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let start = now_secs() - 30 * DAY_SECS;
    git(root, &["init", "-q", "-b", "main"], start);
    git(root, &["config", "user.email", "t@example.com"], start);
    git(root, &["config", "user.name", "T"], start);
    let write = |file: &str, text: &str| {
        let path = root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    };
    write(
        "runs/reference.json",
        &format!(
            r#"[{{"name": "SASRec", "source": "Kang and McAuley 2018", "year": 2018, "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {{"NDCG@10": 0.0318}}}},
            {{"name": "TIGER", "source": "Rajput et al. 2023", "year": 2023, "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {{"NDCG@10": 0.0384}}}},
            {{"name": "HSTU", "source": "Zhai et al. 2024", "year": 2024, "added": "{}", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {{"NDCG@10": 0.0410}}}},
            {{"name": "Serving ranker", "kind": "production", "source": "Serving dashboard", "date": "{}", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "metrics": {{"NDCG@10": 0.0350}}}},
            {{"name": "TIGER", "source": "Rajput et al. 2023", "dataset": "Sports", "evaluation_protocol": "leave-one-out", "metrics": {{"NDCG@10": 0.0181}}}}]"#,
            day(3),
            day(12)
        ),
    );
    write(
        "runs/targets.json",
        &format!(
            r#"{{"seeds": 3, "targets": [{{"metric": "NDCG@10", "dataset": "Beauty", "protocol": "leave-one-out", "value": 0.0400, "against": "TIGER", "primary": true, "set": "{}", "why": "Past TIGER by a clear margin"}}]}}"#,
            day(25)
        ),
    );
    let run = |folder: &str, body: String| write(&format!("runs/{folder}/results.json"), &body);
    let finished = |days_ago: u64| format!(r#""status": "done", "finished": "{}""#, day(days_ago));
    let beauty = r#""dataset": "Beauty", "evaluation_protocol": "leave-one-out""#;
    run(
        "ours-s1",
        format!(
            r#"{{"method": "Ours", {beauty}, {}, "seed": 1, "primary_metric": "NDCG@10", "metrics": {{"NDCG@10": 0.0395}}}}"#,
            finished(15)
        ),
    );
    run(
        "ours-s2",
        format!(
            r#"{{"method": "Ours", {beauty}, {}, "seed": 2, "commit": "abc123", "metrics": {{"NDCG@10": 0.0401}}}}"#,
            finished(10)
        ),
    );
    write("runs/ours-s2/config.json", "{}");
    run(
        "ours-sports",
        format!(
            r#"{{"method": "Ours", "dataset": "Sports", "evaluation_protocol": "leave-one-out", {}, "seed": 1, "metrics": {{"NDCG@10": 0.0190}}}}"#,
            finished(9)
        ),
    );
    run(
        "tiger",
        format!(
            r#"{{"method": "TIGER, reproduced", "role": "reproduced_baseline", {beauty}, {}, "seed": 1, "metrics": {{"NDCG@10": 0.0372}}}}"#,
            finished(20)
        ),
    );
    run(
        "no-codebook",
        format!(
            r#"{{"method": "Ours without the codebook", "role": "ablation", "ablation": "the codebook", {beauty}, {}, "metrics": {{"NDCG@10": 0.0330}}}}"#,
            finished(8)
        ),
    );
    run(
        "text",
        format!(
            r#"{{"method": "Text IDs", "idea": "text-ids", "hypothesis": "Titles carry what IDs miss", {beauty}, "primary_metric": "NDCG@10", {}, "metrics": {{"NDCG@10": 0.0360}}}}"#,
            finished(7)
        ),
    );
    run(
        "hstu-try",
        format!(
            r#"{{"method": "HSTU", "idea": "hstu", {beauty}, "status": "running", "progress": 0.5, "metrics": {{"NDCG@10": 0.0420}}}}"#
        ),
    );
    write(
        "runs/suggestions.json",
        &format!(
            r#"{{"checked": "{}", "by": "claude", "suggestions": [{{"id": "hstu", "technique": "HSTU", "paper": "Zhai et al. 2024", "link": "https://arxiv.org/abs/2402.17152", "metric": "NDCG@10", "dataset": "Beauty", "protocol": "leave-one-out", "row": "HSTU", "why": "Long-sequence attention", "cost": "2 GPU days", "risk": "Needs long histories"}}]}}"#,
            day(3)
        ),
    );
    write(".gitignore", ".cellix/\n");
    commit(root, "notes.txt", "n\n", "Start the study", 2);
    dir
}

/// The study tracked as research, its Research view open, scrolled to `words`.
fn opened(size: (u16, u16)) -> (TempDir, App) {
    let dir = study();
    let mut app = App::new(dir.path().to_path_buf(), size);
    track_research(&mut app);
    open_research(&mut app);
    (dir, app)
}

/// The screen with the page scrolled until `words` are in view.
fn scrolled_to(app: &mut App, words: &str) -> Grid {
    for _ in 0..200 {
        let grid = screen(app);
        if grid.text().contains(words) {
            return grid;
        }
        if app.route.enabled() {
            for _ in 0..2 {
                app.handle(Event::Key(cellix_input::KeyEvent::plain(
                    cellix_input::Key::Down,
                )));
            }
        } else if let Some(page) = &mut app.compass_page {
            page.top += 2;
        }
    }
    panic!("{words:?} never came into view:\n{}", screen(app).text());
}

/// The colour `words` are drawn in, where they start.
fn colour_of(grid: &Grid, words: &str) -> cellix_render::Rgb {
    let (x, y) = place(grid, words, false);
    grid.cell(x, y).style.fg
}

/// The scoreboard sets the best finished run against the target, the best published row and
/// production, each with its number and its row, the gap to each under it, the runs' trend,
/// and a run still going as live but never as the best.
#[test]
fn the_research_view_shows_the_scoreboard_against_target_published_and_production() {
    let (_dir, mut app) = opened((170, 70));
    let grid = scrolled_to(&mut app, "Scoreboard");
    let text = grid.text();
    for words in [
        "Best so far",
        "Target",
        "Best published",
        "Production",
        "NDCG@10 · Beauty · leave-one-out",
        "NDCG@10 · Sports · leave-one-out",
        "0.0401",
        "0.0400",
        "0.0410",
        "0.0350",
        "Set from TIGER",
        "Serving ranker",
        "HSTU",
        "✓ +0.0001",
        "✗ −0.0009",
        "✓ +0.0051",
        "Runs ▇█▁",
        "Running now: HSTU at 0.0420 so far, not final.",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    // The numbers stand in their columns, under their names.
    let header = place(&grid, "Best so far", false);
    let row = place(&grid, "NDCG@10 · Beauty", false).1;
    assert_eq!(place(&grid, "0.0401", false), (header.0, row));
    assert_eq!(
        place(&grid, "0.0400", false).0,
        place(&grid, "Target", false).0
    );
    assert_eq!(colour_of(&grid, "✓ +0.0001"), app.theme().git_added);
    assert_eq!(colour_of(&grid, "✗ −0.0009"), app.theme().attention);
}

/// Production is a reference row of its own kind, and the scoreboard says whether the best
/// run beats it, in a sentence under the row; a run of the serving system measured here
/// stands in its place, and the verdict turns.
#[test]
fn the_scoreboard_says_whether_the_best_run_beats_production() {
    let (dir, mut app) = opened((170, 70));
    let grid = scrolled_to(&mut app, "Beats production");
    let said =
        "Beats production on NDCG@10 by 0.0051: 0.0401 against production's 0.0350 on Beauty.";
    assert!(grid.text().contains(said), "{}", grid.text());
    // The sentence in the text's colour, after a mark in green.
    let (x, y) = place(&grid, "Beats production", false);
    assert_eq!(grid.cell(x, y).style.fg, app.theme().text.fg);
    assert_eq!(grid.cell(x - 2, y).symbol.as_str(), "✓");
    assert_eq!(grid.cell(x - 2, y).style.fg, app.theme().git_added);

    fs::create_dir_all(dir.path().join("runs/prod")).unwrap();
    fs::write(
        dir.path().join("runs/prod/results.json"),
        r#"{"method": "Serving ranker", "role": "production", "dataset": "Beauty", "evaluation_protocol": "leave-one-out", "status": "done", "metrics": {"NDCG@10": 0.0405}}"#,
    )
    .unwrap();
    app.compass.read();
    let grid = until(&mut app, "production measured here", |t| {
        t.contains("Not past production on NDCG@10 yet")
    });
    assert!(grid.text().contains("0.0405"), "{}", grid.text());
    assert!(!grid.text().contains("Beats production"));
}

/// Whether the results carry a paper: a verdict naming what's missing, and each point of
/// the checklist with its mark and what the files show.
#[test]
fn the_research_view_says_whether_the_results_carry_a_paper() {
    let (_dir, mut app) = opened((170, 90));
    let grid = scrolled_to(&mut app, "Paper-worthy?");
    let text = grid.text();
    for words in [
        "Not yet: a result past HSTU on Beauty, 1 more seed on Beauty",
        "✗ Beats the best published result",
        "✗ Repeated over 3 seeds",
        "Short of 3 seeds: 1 more seed on Beauty.",
        "✗ An interval for the difference that excludes zero",
        "✗ Holds on 2 datasets",
        "Ahead on Sports only.",
        "✓ Ablations",
        "✓ Reproducible from the repository",
        "not whether the",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert_eq!(colour_of(&grid, "✓ Ablations"), app.theme().git_added);
}

/// The scout's suggestion says what its paper reports on the same benchmark, read from the
/// reference file, what that would beat and the gain over your best; one press plans a run
/// of it as a to-do that says how to link the run back, and a second press doesn't plan it
/// twice.
#[test]
fn a_scouts_suggestion_becomes_a_planned_run_with_one_press() {
    let (dir, mut app) = opened((170, 90));
    let grid = scrolled_to(&mut app, "Try HSTU from Zhai et al. 2024");
    let text = grid.text();
    for words in [
        "Try next",
        "Scout again",
        "Suggested by claude on",
        "It reports NDCG@10 0.0410 on Beauty (leave-one-out), past SASRec, TIGER, production",
        "Long-sequence attention",
        "Cost: 2 GPU days",
        "Risk: Needs long histories",
        "Plan a run",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    click(&mut app, on_row(&grid, "Try HSTU", "Plan a run"));
    let wanted = "Try HSTU from Zhai et al. 2024 on Beauty to beat SASRec, TIGER, production and your best (Ours)";
    let items = cellix_review::todos::list(dir.path());
    let item = items
        .iter()
        .find(|i| i.text == wanted)
        .unwrap_or_else(|| panic!("{items:?}"));
    for words in [
        "Paper: Zhai et al. 2024 (https://arxiv.org/abs/2402.17152)",
        "Reported: NDCG@10 0.0410 on Beauty under leave-one-out (the paper's number, not reproduced)",
        "Cost: 2 GPU days",
        "\"idea\": \"hstu\"",
    ] {
        assert!(
            item.description.contains(words),
            "{words:?}: {}",
            item.description
        );
    }
    let grid = screen(&app);
    click(&mut app, on_row(&grid, "Try HSTU", "Plan a run"));
    let again = cellix_review::todos::list(dir.path());
    assert_eq!(again.iter().filter(|i| i.text == wanted).count(), 1);
}

/// Scout the literature starts the person's agent with the skill's scouting steps; what it
/// writes, a paper's row with its source and a suggestion tied to it, shows on the page.
#[cfg(unix)]
#[test]
fn scout_the_literature_starts_an_agent_whose_files_fill_the_suggestions() {
    let dir = study();
    fs::remove_file(dir.path().join("runs/suggestions.json")).unwrap();
    let bin = dir.path().join("bin");
    fs::create_dir_all(&bin).unwrap();
    let agent = bin.join("claude");
    // A stand-in for the person's agent: given the scouting steps as its first argument, it
    // writes what a scout writes and says so; anything else, it says what it got.
    crate::test_program::write_program(&agent, r#"#!/bin/sh
for last do :; done
case "$last" in
  "Scout the literature"*)
    printf '{"checked": "2026-12-01", "by": "stand-in", "suggestions": [{"id": "hstu", "technique": "HSTU", "paper": "Zhai et al. 2024", "metric": "NDCG@10", "dataset": "Beauty", "protocol": "leave-one-out", "row": "HSTU", "cost": "2 GPU days"}]}' > runs/suggestions.json
    printf 'scouted\n' ;;
  *) printf 'argv: %s\n' "$last" ;;
esac
while IFS= read -r line; do printf 'got: %s\n' "$line"; done
"#).unwrap();
    let mut app = App::new(dir.path().to_path_buf(), (170, 90));
    app.side_path = Some(bin.clone().into_os_string());
    app.agent_program = Some(agent.display().to_string());
    app.team.quiet = Duration::from_millis(100);
    track_research(&mut app);
    open_research(&mut app);
    let grid = scrolled_to(&mut app, "No suggestions yet.");
    click(&mut app, on_row(&grid, "Try next", "Scout the literature"));
    assert!(app.member_index("scout").is_some(), "the scout's tab");
    let deadline = Instant::now() + Duration::from_secs(30);
    while !dir.path().join("runs/suggestions.json").exists() {
        app.poll();
        assert!(
            Instant::now() < deadline,
            "the stand-in never wrote its file"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    app.compass.read();
    until(&mut app, "the scout's suggestion", |t| {
        t.contains("Try HSTU from Zhai et al. 2024") && t.contains("Suggested by stand-in")
    });
}

/// A newer paper past the row a target was set against flags the bar as moved, in the
/// attention colour, so a win isn't claimed against an old table; a leaderboard nobody has
/// checked in months says so too.
#[test]
fn a_newer_published_result_says_the_bar_moved() {
    let (dir, mut app) = opened((170, 70));
    let grid = scrolled_to(&mut app, "The bar moved");
    let text = grid.text();
    assert!(
        text.contains("The bar moved: HSTU (Zhai et al. 2024) reports 0.0410 on Beauty, past"),
        "{text}"
    );
    assert_eq!(colour_of(&grid, "The bar moved"), app.theme().attention);
    assert!(!text.contains("last checked"), "{text}");

    let path = dir.path().join("runs/suggestions.json");
    let body = fs::read_to_string(&path).unwrap();
    fs::write(&path, body.replace(&day(3), &day(90))).unwrap();
    app.compass.read();
    let grid = until(&mut app, "the old leaderboard", |t| {
        t.contains("The published rows were last checked 90 days ago")
    });
    assert_eq!(
        colour_of(&grid, "The published rows were last checked"),
        app.theme().attention
    );
}

/// The ledger: each idea, suggested or named by a run, what came of it, and its runs.
#[test]
fn the_ledger_says_what_came_of_each_idea() {
    let (_dir, mut app) = opened((170, 90));
    let grid = scrolled_to(&mut app, "Ideas tried");
    let text = grid.text();
    for words in [
        "HSTU from Zhai et al. 2024 · 1 run",
        "Its runs haven't finished.",
        "Didn't hold",
        "text-ids · 1 run",
        "Text IDs reached NDCG@10 0.0360 on Beauty, not past Ours's 0.0401.",
        "Titles carry what IDs miss",
    ] {
        assert!(text.contains(words), "{words:?} missing:\n{text}");
    }
    assert_eq!(colour_of(&grid, "Didn't hold"), app.theme().attention);
}

#[test]
fn the_state_research_page_scrolls_from_the_scoreboard_to_the_idea_ledger() {
    let dir = study();
    let mut app = App::new(dir.path().to_path_buf(), (170, 38));
    app.route.set(true);
    track_research(&mut app);
    open_research(&mut app);
    let first = scrolled_to(&mut app, "Scoreboard");
    assert!(first.text().contains("Scoreboard"));
    let end = scrolled_to(&mut app, "Titles carry what IDs miss");
    assert!(end.text().contains("Ideas tried"), "{}", end.text());
    assert!(!end.text().contains("Scoreboard"));
}
