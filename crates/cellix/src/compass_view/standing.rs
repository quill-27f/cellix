//! Where a research project stands against what it planned and what it competes with: the
//! scoreboard (best so far against the target, the best published result and production),
//! whether the results would carry a paper, what the literature scout suggests trying next,
//! and the ledger of ideas tried. All of it is worked out in `compass::scoreboard` from the
//! project's files; this only lays it out.
use super::*;
use cellix_review::compass::scoreboard::{Bar, Outcome, ScoreRow, number};

/// A value column on the scoreboard, in cells.
const COLUMN: u16 = 17;
/// The bars, in the order the columns stand.
const BARS: [(&str, Option<Bar>); 4] = [
    ("Best so far", None),
    ("Target", Some(Bar::Target)),
    ("Best published", Some(Bar::Published)),
    ("Production", Some(Bar::Production)),
];
/// After this many days without a look, the published rows may be behind the field.
const STALE_DAYS: u64 = 60;

/// The runs' numbers in order as a line of bars, the latest last.
fn sparkline(values: &[f64], lower_better: bool) -> String {
    const BLOCKS: [char; 8] = ['▁', '▂', '▃', '▄', '▅', '▆', '▇', '█'];
    let (lo, hi) = values
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(*v), hi.max(*v))
        });
    values
        .iter()
        .map(|v| {
            let share = if hi > lo { (v - lo) / (hi - lo) } else { 0.5 };
            // Up is better, whichever way the metric goes.
            let share = if lower_better { 1.0 - share } else { share };
            BLOCKS[((share * 7.0).round() as usize).min(7)]
        })
        .collect()
}

fn signed(value: f64) -> String {
    if value >= 0.0 {
        format!("+{}", number(value))
    } else {
        format!("−{}", number(-value))
    }
}

/// A line that says something's wrong with the numbers, after the attention dot.
fn warn(pen: &mut Pen, (x, r, right): (u16, u16, u16), said: &str) -> u16 {
    let theme = pen.theme;
    if let Some(y) = pen.y(r) {
        let style = pen.style(theme.attention, false);
        if let Some(grid) = pen.grid.as_deref_mut() {
            grid.dot(
                f32::from(x) - 0.1,
                y,
                crate::measures::WAIT_SPIN,
                theme.attention,
                style,
            );
        }
    }
    pen.para((x + 2, r), said, (theme.attention, NOTE), right)
}

/// The scoreboard: a row of numbers for each metric, dataset and protocol, the gap to each
/// bar under it, and what it comes to in a sentence.
pub(super) fn scoreboard(
    pen: &mut Pen,
    research: &Research,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let board = &research.scoreboard;
    let reading = right.min(x + READING);
    let mut r = r;
    pen.words((x, r), "Scoreboard", (text, true, 100), right);
    r += 1;
    if board.rows.is_empty() {
        // One paragraph: why there's nothing, and what would make a row.
        let mut said = String::from("Nothing to compare yet.");
        for note in &board.notes {
            said.push(' ');
            said.push_str(note);
        }
        said.push_str(
            " A run and a reference row stand side by side when they name the same dataset \
             and evaluation_protocol.",
        );
        r += pen.para((x, r), &said, (quiet, NOTE), reading);
        return r;
    }
    let labels: Vec<String> = board
        .rows
        .iter()
        .map(|row| {
            let arrow = if row.lower_is_better { " ↓" } else { "" };
            format!("{}{arrow} · {} · {}", row.metric, row.dataset, row.protocol)
        })
        .collect();
    let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
    let room = right.saturating_sub(x);
    let label_w = (longest + 3).clamp(20, 44);
    // Where the page is too narrow for the label beside the numbers, it goes over them.
    let stacked = room < label_w + 4 * COLUMN;
    let first = if stacked { x } else { x + label_w };
    let columns: Vec<u16> = (0..4).map(|i| first + i * COLUMN).collect();
    // The columns' names, once.
    for (i, (name, _)) in BARS.iter().enumerate() {
        pen.words((columns[i], r), name, (quiet, true, 85), right);
    }
    pen.rule((x, r), right, 1.0);
    r += 1;
    for (n, (row, label)) in board.rows.iter().zip(&labels).enumerate() {
        // Each metric's block apart from the one above by a rule through the row between.
        if n > 0 {
            pen.rule((x, r), right, 0.5);
        }
        r += 1;
        pen.words(
            (x, r),
            label,
            (text, true, 100),
            if stacked { right } else { first - 2 },
        );
        if stacked {
            r += 1;
        }
        let marks = [
            row.best.as_ref().map(|m| (m.value, m.name.clone())),
            row.target.as_ref().map(|t| {
                let from = t
                    .against
                    .as_ref()
                    .map_or_else(|| "Planned".to_string(), |a| format!("Set from {a}"));
                (t.value, from)
            }),
            row.published.as_ref().map(|m| (m.value, m.name.clone())),
            row.production.as_ref().map(|m| (m.value, m.name.clone())),
        ];
        for (i, mark) in marks.iter().enumerate() {
            let end = (columns[i] + COLUMN - 2).min(right);
            match mark {
                Some((value, name)) => {
                    pen.words((columns[i], r), &number(*value), (text, i == 0, 100), end);
                    if !name.is_empty() {
                        pen.words((columns[i], r + 1), name, (quiet, false, NOTE), end);
                    }
                }
                None => {
                    pen.words((columns[i], r), "—", (quiet, false, 100), end);
                }
            }
            // The gap from the best so far to this bar.
            if let Some(bar) = BARS[i].1
                && let Some(verdict) = row.verdict(bar)
            {
                let (said, color) = if verdict.beats {
                    (format!("✓ {}", signed(verdict.ahead)), theme.git_added)
                } else {
                    (format!("✗ {}", signed(verdict.ahead)), theme.attention)
                };
                pen.words((columns[i], r + 2), &said, (color, false, NOTE), end);
            }
        }
        if !stacked && row.trend.len() > 1 {
            let line = sparkline(&row.trend, row.lower_is_better);
            pen.words(
                (x, r + 1),
                &format!("Runs {line}"),
                (quiet, false, NOTE),
                first - 2,
            );
        }
        r += 3;
        r = takeaway(pen, research, row, (x, r, reading));
    }
    r += 1;
    for note in &board.notes {
        r += pen.para((x, r), note, (quiet, NOTE), reading);
    }
    // A leaderboard read long ago may be behind the field.
    let now = crate::compass::now_ms();
    let has_published = research
        .reference
        .iter()
        .any(|r| r.kind == cellix_review::compass::scoreboard::ReferenceKind::Published);
    match board.checked {
        Some(at) if now.saturating_sub(at) > STALE_DAYS * DAY => {
            r += warn(
                pen,
                (x, r, reading),
                &format!(
                    "The published rows were last checked {} days ago: newer results may have \
                     raised the bar. Scout the literature reads what came since.",
                    now.saturating_sub(at) / DAY
                ),
            );
        }
        None if has_published => {
            r += pen.para(
                (x, r),
                "The published rows haven't been checked against newer papers. Scout the \
                 literature does that.",
                (quiet, NOTE),
                reading,
            );
        }
        _ => {}
    }
    r
}

/// Under a scoreboard row: whether it's better than production, said first; a bar that
/// moved; and a run still going.
fn takeaway(
    pen: &mut Pen,
    research: &Research,
    row: &ScoreRow,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let mut r = r;
    let lead = row
        .verdict(Bar::Production)
        .or(row.verdict(Bar::Published))
        .or(row.verdict(Bar::Target));
    if let Some(verdict) = lead {
        // The mark says which way it went; the sentence is read in the text's colour.
        let (mark, color) = if verdict.beats {
            ("✓", theme.git_added)
        } else {
            ("✗", theme.attention)
        };
        pen.words((x, r), mark, (color, true, NOTE), x + 2);
        r += pen.para((x + 2, r), &verdict.said, (theme.text.fg, NOTE), right);
    } else if row.best.is_none() {
        r += pen.para(
            (x + 2, r),
            &format!("No finished run of yours on {} yet.", row.dataset),
            (quiet, NOTE),
            right,
        );
    }
    if let Some(moved) = &row.bar_moved {
        r += warn(pen, (x, r, right), moved);
    }
    if let Some(live) = &row.live {
        // A run copied from another machine says where from and how fresh.
        let copied = live
            .run
            .as_deref()
            .and_then(|folder| research.runs.iter().find(|r| r.folder == folder))
            .and_then(|run| run.live.as_ref());
        let now = crate::compass::now_ms();
        let from = copied.map_or_else(String::new, |c| match c.copied {
            Some(at) => {
                let ago = now.saturating_sub(at) / 60_000;
                let when = match ago {
                    0 => "just now".to_string(),
                    1..=59 => format!("{ago} min ago"),
                    _ => match when_words(at, now).as_str() {
                        "today" | "yesterday" => when_words(at, now),
                        day => format!("on {day}"),
                    },
                };
                format!(" Copied from {} {when}.", c.from)
            }
            None => format!(" Not copied from {} yet.", c.from),
        });
        r += pen.para(
            (x + 2, r),
            &format!(
                "Running now: {} at {} so far, not final.{from}",
                live.name,
                number(live.value)
            ),
            (theme.keyword, NOTE),
            right,
        );
        if let Some(error) = copied.and_then(|c| c.error.as_deref()) {
            r += pen.para(
                (x + 2, r),
                &format!("The last copy didn't come: {error}."),
                (quiet, NOTE),
                right,
            );
        }
    }
    r
}

/// Whether the results would carry a paper: the verdict, then each point with its mark.
pub(super) fn paper_check(
    pen: &mut Pen,
    research: &Research,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let Some(check) = &research.paper_check else {
        return r;
    };
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let reading = right.min(x + READING);
    let mut r = r;
    pen.words((x, r), "Paper-worthy?", (text, true, 100), right);
    r += 1;
    let color = if check.ready { theme.git_added } else { text };
    r += pen.para((x, r), &check.verdict, (color, 100), reading);
    r += 1;
    // Each point its mark and name, and what the files show under the name.
    for (n, item) in check.items.iter().enumerate() {
        // A row between points, so each line of what the files show reads with its own.
        if n > 0 {
            r += 1;
        }
        let (mark, color) = match item.met {
            Some(true) => ("✓", theme.git_added),
            Some(false) => ("✗", theme.attention),
            None => ("?", quiet),
        };
        pen.words((x, r), mark, (color, true, 100), x + 2);
        pen.words((x + 2, r), &item.name, (text, false, 100), reading);
        r += 1;
        r += pen.para((x + 2, r), &item.said, (quiet, NOTE), reading);
    }
    r += 1;
    r += pen.para(
        (x, r),
        "Checked against the results files only: it says what they support, not whether the \
         science holds.",
        (quiet, NOTE),
        reading,
    );
    r
}

/// What to try next: the scout's suggestions, each with what its paper reports on the same
/// benchmark, what that would beat, and a button that plans a run of it.
pub(super) fn suggestions(
    pen: &mut Pen,
    project: &Project,
    research: &Research,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let reading = right.min(x + READING);
    let mut r = r;
    pen.words((x, r), "Try next", (text, true, 100), right);
    let label = if research.scout.is_some() {
        "Scout again"
    } else {
        "Scout the literature"
    };
    let width = pen.button_width(label);
    pen.button(
        (reading.saturating_sub(width).max(x + 12), r),
        label,
        research.scout.is_none(),
        Hit::Scout(project.root.clone()),
    );
    r += 1;
    let Some(scout) = &research.scout else {
        r += pen.para(
            (x, r),
            "No suggestions yet. Your agent can read recent papers on this benchmark, add their \
             numbers with their sources, and suggest what to try.",
            (quiet, NOTE),
            reading,
        );
        return r;
    };
    let who = if scout.by.is_empty() {
        "the literature scout".to_string()
    } else {
        scout.by.clone()
    };
    let when = scout
        .checked
        .map_or_else(String::new, |at| format!(" on {}", date_words(at)));
    r += pen.para(
        (x, r),
        &format!(
            "Suggested by {who}{when}. What a paper reports is its own number, read from \
             runs/reference.json, not a result here."
        ),
        (quiet, NOTE),
        reading,
    );
    if scout.suggestions.is_empty() {
        r += pen.para(
            (x, r),
            "It found nothing worth trying.",
            (quiet, NOTE),
            reading,
        );
        return r;
    }
    for s in &scout.suggestions {
        r += 1;
        let title = format!("Try {} from {}", s.technique, s.paper);
        let button = "Plan a run";
        let bw = pen.button_width(button);
        let words_end = reading.saturating_sub(bw + 2).max(x + 12);
        pen.words((x, r), &title, (text, true, 100), words_end);
        pen.button(
            (reading.saturating_sub(bw).max(x + 12), r),
            button,
            false,
            Hit::PlanRun(s.id.clone()),
        );
        r += 1;
        let reported = match (s.reported, &s.metric, &s.dataset) {
            (Some(value), Some(metric), Some(dataset)) => {
                let mut said = format!("It reports {metric} {} on {dataset}", number(value));
                if let Some(p) = &s.protocol {
                    said.push_str(&format!(" ({p})"));
                }
                if !s.beats.is_empty() {
                    said.push_str(&format!(
                        ", past {}",
                        cellix_review::compass::scoreboard::join_names(&s.beats)
                    ));
                }
                match s.gain {
                    Some(gain) if gain > 0.0 => said.push_str(&format!(
                        ": {} over your best if it reproduces.",
                        signed(gain)
                    )),
                    Some(gain) => {
                        said.push_str(&format!(", {} under your best.", number(gain.abs())))
                    }
                    None => said.push('.'),
                }
                said
            }
            _ => s.unmatched.clone().unwrap_or_default(),
        };
        r += pen.para((x, r), &reported, (text, NOTE), reading);
        // Why it should work, then what it costs and risks, each its own line.
        if !s.why.is_empty() {
            r += pen.para((x, r), &s.why, (quiet, NOTE), reading);
        }
        for (label, words) in [("Cost", &s.cost), ("Risk", &s.risk)] {
            if !words.is_empty() {
                r += pen.para((x, r), &format!("{label}: {words}"), (quiet, NOTE), reading);
            }
        }
    }
    r
}

/// The colour an idea's outcome is said in.
fn outcome_colour(outcome: Outcome, theme: &Theme) -> Rgb {
    match outcome {
        Outcome::Held => theme.git_added,
        Outcome::DidNotHold => theme.attention,
        Outcome::Running => theme.keyword,
        Outcome::Inconclusive => theme.warning(),
        Outcome::Untried => theme.secondary_words(),
    }
}

/// The experiment ledger: each idea, what came of it, and the runs that tried it.
pub(super) fn ledger(pen: &mut Pen, research: &Research, (x, r, right): (u16, u16, u16)) -> u16 {
    if research.ledger.is_empty() {
        return r;
    }
    let theme = pen.theme;
    let quiet = theme.secondary_words();
    let text = theme.text.fg;
    let reading = right.min(x + READING);
    let mut r = r;
    pen.words((x, r), "Ideas tried", (text, true, 100), right);
    r += 1;
    // The chips' column, as wide as the widest.
    let chips = [
        Outcome::Untried,
        Outcome::Running,
        Outcome::Held,
        Outcome::DidNotHold,
        Outcome::Inconclusive,
    ]
    .iter()
    .map(|o| pen.chip_wide(o.words()))
    .fold(0.0_f32, f32::max)
    .ceil() as u16
        + 2;
    for idea in &research.ledger {
        r += 1;
        pen.chip(
            (f32::from(x), r),
            idea.outcome.words(),
            outcome_colour(idea.outcome, theme),
        );
        let runs = match idea.runs.len() {
            0 => String::new(),
            1 => " · 1 run".to_string(),
            n => format!(" · {n} runs"),
        };
        let end = pen.words((x + chips, r), &idea.title, (text, true, 100), reading);
        pen.words((end.ceil() as u16, r), &runs, (quiet, false, NOTE), reading);
        r += 1;
        let by = if idea.recorded {
            " The run's own record."
        } else if matches!(idea.outcome, Outcome::Held | Outcome::DidNotHold) {
            " Read from the results files."
        } else {
            ""
        };
        r += pen.para(
            (x + chips, r),
            &format!("{}{by}", idea.said),
            (quiet, NOTE),
            reading,
        );
        if !idea.why.is_empty() {
            r += pen.para((x + chips, r), &idea.why, (quiet, NOTE), reading);
        }
    }
    r
}
