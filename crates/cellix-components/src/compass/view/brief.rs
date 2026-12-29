pub(super) mod comparison;
use super::*;
use cellix_wire::compass::brief::Recommendation;
use cellix_wire::compass::{HarnessReport, brief_actions::State};

fn status(state: Option<&State>) -> &'static str {
    match state {
        None => "Proposed",
        Some(State::Deferred) => "Not now",
        Some(State::Ignored) => "Not useful",
        Some(State::AwaitingApproval) => "Awaiting approval",
        Some(State::Scheduled) => "Scheduled",
        Some(State::Accepted) => "Acceptance recorded",
        Some(State::InProgress) => "In progress",
        Some(State::AwaitingValidation) => "Awaiting validation",
        Some(State::Blocked) => "Blocked",
    }
}

/// A row of buttons, wrapping at `right`. The one main action of a row is filled and the
/// rest are quiet; keyboard focus inverts a button, so it shows on either kind.
fn controls(
    pen: &mut Pen,
    page: &Page,
    (left, row, right): (u16, u16, u16),
    actions: Vec<(&str, Hit, bool)>,
) -> u16 {
    let (mut x, mut r) = (left, row);
    for (label, hit, main) in actions {
        let width = pen.button_width(label);
        if x > left && x + width > right {
            x = left;
            r += 1;
        }
        let focused = page.brief.focus.as_ref() == Some(&hit);
        x = pen.button((x, r), label, main != focused, hit) + 1;
    }
    r + 1
}

fn evidence(
    pen: &mut Pen,
    page: &Page,
    links: &[String],
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    for link in links {
        let hit = Hit::BriefEvidence(link.clone());
        let start = r;
        let colour = if page.brief.focus.as_ref() == Some(&hit) {
            pen.theme.heading
        } else {
            pen.theme.accent
        };
        r += pen.para((x, r), link, (colour, NOTE), right);
        pen.spot((x, start), (right - x, r - start), hit);
    }
    r
}

fn recommendation(
    pen: &mut Pen,
    page: &Page,
    project: &Project,
    rec: &Recommendation,
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    let state = project.brief_states.get(&rec.id);
    let expanded = page.brief.expanded.as_ref() == Some(&rec.id);
    let action = |op| Hit::BriefAction(rec.id.clone(), op);
    // A row is its box, its words and one main button with More beside it, as a list's
    // rows are: the box picks it for the bar above, More holds the rest (13 December 2026:
    // six buttons stood as equals, Defer and Ignore not told apart). Its words stand after
    // the box, and every row's at the same place, so titles line up down the list.
    let picked = page.brief.selected.get(&rec.id) == Some(rec);
    let x = if page.brief.preview {
        x
    } else {
        if state.is_none() {
            let hit = Hit::BriefSelect(rec.id.clone());
            let focused = page.brief.focus.as_ref() == Some(&hit);
            let on = pen.spot((x, r + 1), (2, 1), hit);
            if on || focused {
                let hover = pen.theme.row_hover;
                pen.band((x, r + 1), (1, 1), hover);
            }
            super::draw_box(pen, (x, r + 1), picked);
        }
        x + 2
    };
    let meta = format!("{} · {} priority", status(state), rec.priority);
    pen.words((x, r), &meta, (quiet, false, NOTE), right);
    r += 1;
    r += pen.para((x, r), &rec.title, (text, 105), right);
    r += pen.para((x, r), &rec.reason, (text, NOTE), right);
    let mut actions = Vec::new();
    // Its one main action is Give, to the default agent or the harness's lead, with its ▾ for
    // anyone else (to-do #58): Request work and Schedule work went, and More holds Add as a
    // to-do. One waiting to be given out in the harness keeps Give too.
    let givable =
        !page.brief.preview && (state.is_none() || state == Some(&State::AwaitingApproval));
    let mut from = x;
    if givable {
        let (label, icon) = page
            .brief
            .give
            .clone()
            .unwrap_or_else(|| ("Give to…".to_string(), None));
        // Picked, the bar above holds the main action for all of them, so the row's own is
        // quiet.
        from = pen.give_split(
            (x, r),
            (&label, icon),
            !picked,
            (
                Hit::BriefGive(rec.id.clone()),
                Hit::BriefGiveMenu(rec.id.clone()),
            ),
        ) + 2;
    }
    if !page.brief.preview {
        if givable {
            if state.is_some() {
                actions.push(("Open To-do", Hit::BriefTodo(rec.id.clone()), false));
            }
        } else if matches!(state, Some(State::Ignored | State::Deferred)) {
            actions.push(("Restore", action(BriefAction::Restore), true));
        } else if state != Some(&State::Blocked) {
            actions.push(("Open To-do", Hit::BriefTodo(rec.id.clone()), true));
        }
    }
    // More stands at the row's right as a ghost button, as the approved board has it, so
    // Give is the one filled button of the row.
    let ghost = pen.ghost_right(
        (right, r),
        if expanded {
            "\u{22ef} Less"
        } else {
            "\u{22ef} More"
        },
        Hit::BriefExpand(rec.id.clone()),
    );
    r = controls(
        pen,
        page,
        (from, r, ghost.saturating_sub(1).max(from)),
        actions,
    );
    let details_start = r;
    if expanded {
        // The rest of what can be done with it, each saying what it does.
        if !page.brief.preview {
            let mut more = Vec::new();
            if state.is_none() {
                more.push(("Add as a to-do", action(BriefAction::Request), false));
                more.push(("Not now", action(BriefAction::Defer), false));
                more.push(("Not useful", action(BriefAction::Ignore), false));
            }
            more.push(("Discuss", action(BriefAction::Discuss), false));
            r = controls(pen, page, (x, r, right), more);
            if state.is_none() {
                r += pen.para(
                    (x, r),
                    &format!(
                        "Not now hides it for {} days. Not useful hides it until its evidence \
                         changes.",
                        cellix_wire::compass::brief_actions::DEFER_DAYS
                    ),
                    (quiet, NOTE),
                    right,
                );
            }
            // A row between what can be done with it and what it says, so the two groups
            // don't run together.
            r += 1;
        }
        r += pen.para((x, r), &rec.benefit, (text, NOTE), right);
        if let Some(effort) = &rec.effort {
            r += pen.para(
                (x, r),
                &format!("Estimated effort · {effort}"),
                (quiet, NOTE),
                right,
            );
        }
        if !rec.dependencies.is_empty() {
            r += pen.para(
                (x, r),
                &format!("Depends on {}", rec.dependencies.join(", ")),
                (quiet, NOTE),
                right,
            );
        }
        if !rec.acceptance.is_empty() {
            pen.words((x, r), "Acceptance criteria", (text, true, NOTE), right);
            r += 1;
            for criterion in &rec.acceptance {
                r += pen.para((x, r), criterion, (text, NOTE), right);
            }
        }
        if rec.evidence.is_empty() {
            r += pen.para((x, r), "No supporting file recorded.", (quiet, NOTE), right);
        } else {
            r = evidence(pen, page, &rec.evidence, (x, r, right));
        }
        pen.shown = Some((details_start.saturating_sub(1), r));
    }
    r + 1
}

fn comparisons(
    pen: &mut Pen,
    page: &Page,
    study: Option<&Research>,
    rows: &[cellix_wire::compass::brief::Comparison],
    (x, mut r, findings_right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    if let Some(first) = rows.first() {
        pen.words(
            (x, r),
            "Individual runs and references",
            (text, true, 100),
            findings_right,
        );
        r += 1;
        r += pen.para(
            (x, r),
            &format!("{} · {} · {}", first.metric, first.dataset, first.protocol),
            (quiet, NOTE),
            findings_right,
        );
        pen.words(
            (x, r),
            "Source",
            (quiet, true, NOTE),
            findings_right.saturating_sub(8),
        );
        pen.words_right((findings_right, r), "Value", (quiet, NOTE));
        r += 1;
        for row in rows {
            let width = pen
                .measure
                .width(
                    &row.value,
                    Font {
                        size: NOTE,
                        ..Font::default()
                    },
                )
                .ceil() as u16;
            let number_x = findings_right.saturating_sub(width + 2);
            let mut name = format!("{} · {}", row.role, row.name);
            if let Some(seed) = study
                .and_then(|s| s.runs.iter().find(|r| r.file == row.evidence))
                .and_then(|run| run.seed.as_deref())
                .filter(|seed| !seed.trim().is_empty())
            {
                name.push_str(&format!(" · seed {seed}"));
            }
            if number_x >= x + 12 {
                pen.words_right((findings_right, r), &row.value, (text, NOTE));
                r += pen.para((x, r), &name, (text, NOTE), number_x);
            } else {
                r += pen.para((x, r), &name, (text, NOTE), findings_right);
                r += pen.para((x, r), &row.value, (text, NOTE), findings_right);
            }
            r = evidence(
                pen,
                page,
                std::slice::from_ref(&row.evidence),
                (x, r, findings_right),
            );
        }
    }
    r
}

/// When, as the summary's line says it: `2026-12-06 14:02 UTC`.
fn stamp(at: u64) -> String {
    let clock = at / 1000;
    format!(
        "{} {:02}:{:02} UTC",
        iso_date(at),
        clock / 3600 % 24,
        clock / 60 % 60
    )
}

/// The agent's summary above the findings: its paragraphs, with the facts they cite a press
/// away; an earlier one marked as earlier, with only the paragraphs that still hold; or,
/// with none, what writes one and the button that asks for it.
///
/// Under it, how it's kept current, in a quiet line with a link to the setting: by itself
/// up to the person's cap a day, or only when they ask, the default.
fn keeping(
    pen: &mut Pen,
    compass: &dyn Source,
    page: &Page,
    (x, r, right): (u16, u16, u16),
) -> u16 {
    let quiet = pen.theme.secondary_words();
    let said = match compass.summaries_a_day() {
        0 => "Updated when you ask.".to_string(),
        1 => "Kept current by itself as work lands, once a day at most.".to_string(),
        n => format!("Kept current by itself as work lands, up to {n} times a day."),
    };
    let link = if compass.summaries_a_day() == 0 {
        "Keep it current"
    } else {
        "Change"
    };
    let end = pen.words((x, r), &said, (quiet, false, NOTE), right);
    let at = end.ceil() as u16 + 1;
    let wide = pen
        .measure
        .width(
            link,
            Font {
                size: NOTE,
                ..Font::default()
            },
        )
        .ceil() as u16;
    let (at, row) = if at + wide <= right {
        (at, r)
    } else {
        (x, r + 1)
    };
    let hit = Hit::BriefSummarySettings;
    let on = pen.spot((at, row), (wide, 1), hit.clone());
    let colour = if on || page.brief.focus.as_ref() == Some(&hit) {
        pen.theme.heading
    } else {
        pen.theme.accent
    };
    pen.words((at, row), link, (colour, false, NOTE), right);
    row + 1
}

fn summary(
    pen: &mut Pen,
    compass: &dyn Source,
    page: &Page,
    project: &Project,
    brief: &cellix_wire::compass::brief::Brief,
    (saved, current): (Option<&cellix_wire::compass::brief_synthesis::Saved>, bool),
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    let writing = compass.writing_summary() == Some(project.root.as_path());
    let agent = compass.summary_agent();
    pen.words((x, r), "Summary", (text, true, 105), right);
    r += 1;
    let ask = |pen: &mut Pen, r: u16, label: &str| -> u16 {
        if page.brief.preview || writing {
            return r;
        }
        match agent {
            Some(_) => controls(
                pen,
                page,
                (x, r, right),
                vec![(label, Hit::BriefWrite, false)],
            ),
            None => r,
        }
    };
    if let Some(saved) = saved.filter(|s| current || s.written() && !s.narrative.is_empty()) {
        let label = if current {
            format!("By {} · {}", saved.by, stamp(saved.at))
        } else {
            format!(
                "Earlier summary by {} · {} · the evidence has changed since",
                saved.by,
                stamp(saved.at)
            )
        };
        r += pen.para((x, r), &label, (quiet, NOTE), right);
        // How it's kept current, under who wrote it and when, which it's about.
        if !page.brief.preview && agent.is_some() {
            r = keeping(pen, compass, page, (x, r, right));
        }
        if writing {
            let said = format!("{} is updating the summary…", agent.unwrap_or("An agent"));
            r += pen.para((x, r), &said, (quiet, NOTE), right);
        }
        // A status: its bottom line, then each section's heading over its points, a list
        // with no rows between; plain paragraphs before statuses, a row between each.
        let mut after_point = false;
        for (i, (block, layout)) in saved.blocks().into_iter().enumerate() {
            if let Some(heading) = &layout.heading {
                r += 1;
                pen.words((x, r), heading, (text, true, 100), right);
                r += 1;
            } else if i > 0 && !(layout.point && after_point) {
                r += 1;
            }
            if layout.point {
                pen.words((x, r), "•", (quiet, false, 100), right);
                r += pen.para((x + 2, r), block, (text, 100), right);
            } else {
                r += pen.para((x, r), block, (text, 100), right);
            }
            after_point = layout.point;
        }
        if !saved.written() {
            // A selection of findings shows each one's own sources under it.
            for sources in &saved.evidence {
                for source in sources {
                    if brief.findings.iter().any(|f| f.evidence.contains(source)) {
                        r = evidence(pen, page, std::slice::from_ref(source), (x, r, right));
                    } else {
                        r += pen.para((x, r), source, (quiet, NOTE), right);
                    }
                }
            }
        }
        let cited: Vec<&cellix_wire::compass::brief::Fact> = if saved.written() {
            let mut ids: Vec<&String> = saved.evidence.iter().flatten().collect();
            ids.dedup();
            brief
                .facts
                .iter()
                .filter(|fact| ids.contains(&&fact.id))
                .collect()
        } else {
            Vec::new()
        };
        // The project's files a status cites, beside the facts.
        let files: Vec<String> = if saved.written() {
            let mut files: Vec<String> = (saved.evidence.iter().flatten())
                .filter(|id| !brief.facts.iter().any(|f| &f.id == *id))
                .cloned()
                .collect();
            files.sort();
            files.dedup();
            files
        } else {
            Vec::new()
        };
        let key = "summary".to_string();
        let open = page.brief.expanded.as_ref() == Some(&key);
        let mut buttons: Vec<(String, Hit, bool)> = Vec::new();
        if !cited.is_empty() || !files.is_empty() {
            buttons.push((
                if open {
                    "Hide evidence".to_string()
                } else {
                    format!("Evidence ({})", cited.len() + files.len())
                },
                Hit::BriefExpand(key),
                false,
            ));
        }
        if !current && !writing && !page.brief.preview && agent.is_some() {
            buttons.push(("Update summary".to_string(), Hit::BriefWrite, false));
        }
        if !buttons.is_empty() {
            // Under a status's last section, a row apart, so it reads as the whole status's.
            if saved.status() {
                r += 1;
            }
            r = controls(
                pen,
                page,
                (x, r, right),
                buttons
                    .iter()
                    .map(|(l, h, m)| (l.as_str(), h.clone(), *m))
                    .collect(),
            );
        }
        if open {
            let start = r;
            for fact in cited {
                r += pen.para((x, r), &fact.text, (quiet, NOTE), right);
                r = evidence(pen, page, &fact.links, (x, r, right));
            }
            if !files.is_empty() {
                r += pen.para(
                    (x, r),
                    "Read from the project's files:",
                    (quiet, NOTE),
                    right,
                );
                r = evidence(pen, page, &files, (x, r, right));
            }
            pen.shown = Some((start.saturating_sub(1), r));
        }
    } else {
        let said = if writing {
            format!(
                "{} is writing the summary from these facts…",
                agent.unwrap_or("An agent")
            )
        } else if saved.is_some() {
            "The last summary no longer matches the evidence. The facts below are current.".into()
        } else if page.brief.preview {
            "No summary yet: track this workspace for an agent to write one.".into()
        } else if let Some(agent) = agent {
            format!(
                "No summary yet. {agent}, your Default agent, can write one from the facts below."
            )
        } else {
            "No summary yet: one needs an agent (Claude Code, Codex or Gemini CLI). The facts below are read from the project.".into()
        };
        r += pen.para((x, r), &said, (quiet, NOTE), right);
        let label = if saved.is_some() {
            "Update summary"
        } else {
            "Write summary"
        };
        r = ask(pen, r, label);
        if !page.brief.preview && agent.is_some() {
            r = keeping(pen, compass, page, (x, r, right));
        }
    }
    r + 1
}

/// How many asked questions the Brief shows, newest first.
const ASKED_SHOWN: usize = 2;

/// Ask Compass: a field for a question about the project, with Ask beside it, and the
/// newest questions under it, each with its answer as points and its sources a press away,
/// or the agent answering it. An answer from evidence that has since moved says so.
fn ask_compass(
    pen: &mut Pen,
    compass: &dyn Source,
    page: &Page,
    (project, brief): (&Project, &cellix_wire::compass::brief::Brief),
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    pen.words((x, r), "Ask Compass", (text, true, 105), right);
    r += 1;
    let label = "Ask";
    let wide = pen.button_width(label);
    let field_right = right.saturating_sub(wide + 1).max(x + 10);
    let hit = Hit::BriefQuestion;
    let focused = page.brief.typing || page.brief.focus.as_ref() == Some(&hit);
    pen.spot((x, r), (field_right - x, 1), hit);
    if let (Some(y), Some(grid)) = (pen.y(r), pen.grid.as_deref_mut()) {
        let input = crate::palette::Input::of(
            &page.brief.question,
            "Where are we on…? Why did we…?",
            focused,
            pen.ground,
        );
        // This question has a row of its own. Leave room below descenders
        // in a question like “What changed?”.
        let air = if grid.roomy {
            0.0
        } else {
            cellix_render::FIELD_AIR
        };
        crate::palette::input_with_air(
            grid,
            Rect::new(x, y, field_right - x, 1),
            &input,
            pen.measure,
            pen.theme,
            air,
        );
    }
    let ask = Hit::BriefAsk;
    let primary = !page.brief.question.text().trim().is_empty();
    let on_ask = page.brief.focus.as_ref() == Some(&ask);
    pen.button((field_right + 1, r), label, primary != on_ask, ask);
    r += 1;
    // The field spans the page, as Refresh's row does; what's read under it keeps to a
    // reading width.
    let right = right.min(x + READING);
    if compass.summary_agent().is_none() {
        r += pen.para(
            (x, r),
            "Answering needs an agent: Claude Code, Codex or Gemini CLI.",
            (quiet, NOTE),
            right,
        );
    }
    let revision = cellix_wire::compass::brief_synthesis::revision(brief);
    for asked in project.asked.iter().take(ASKED_SHOWN) {
        r += 1;
        // The question in bold, wrapped as a paragraph is.
        for line in pen.wrap(&asked.question, right.saturating_sub(x), 100) {
            pen.words((x, r), &line, (text, true, 100), right);
            r += 1;
        }
        let Some(answer) = &asked.answer else {
            let said = if compass.answering() == Some(asked.id.as_str()) {
                format!(
                    "{} is answering from the project's facts and files…",
                    compass.summary_agent().unwrap_or("An agent")
                )
            } else {
                "No answer was kept for this one.".to_string()
            };
            r += pen.para((x, r), &said, (quiet, NOTE), right);
            continue;
        };
        for point in &answer.points {
            pen.words((x, r), "•", (quiet, false, 100), right);
            r += pen.para((x + 2, r), point, (text, 100), right);
        }
        let mut said = format!("By {} · {}", answer.by, stamp(answer.at));
        if answer.revision != revision {
            said.push_str(" · the evidence has changed since");
        }
        let end = pen.words((x, r), &said, (quiet, false, NOTE), right);
        let mut cited: Vec<&String> = answer.evidence.iter().flatten().collect();
        cited.sort();
        cited.dedup();
        let key = format!("answer:{}", asked.id);
        let open = page.brief.expanded.as_ref() == Some(&key);
        let label = if open {
            "Hide sources".to_string()
        } else {
            format!("Sources ({})", cited.len())
        };
        let at = end.ceil() as u16 + 2;
        let button = pen.button_width(&label);
        let row = if at + button <= right { r } else { r + 1 };
        let at = if row == r { at } else { x };
        let expand = Hit::BriefExpand(key);
        let focused = page.brief.focus.as_ref() == Some(&expand);
        pen.button((at, row), &label, focused, expand);
        r = row + 1;
        if open {
            let start = r;
            let (facts, files): (Vec<&String>, Vec<&String>) = cited
                .into_iter()
                .partition(|id| brief.facts.iter().any(|f| &f.id == *id));
            for id in facts {
                if let Some(fact) = brief.facts.iter().find(|f| &f.id == id) {
                    r += pen.para((x, r), &fact.text, (quiet, NOTE), right);
                    r = evidence(pen, page, &fact.links, (x, r, right));
                }
            }
            if !files.is_empty() {
                let files: Vec<String> = files.into_iter().cloned().collect();
                r += pen.para(
                    (x, r),
                    "Read from the project's files:",
                    (quiet, NOTE),
                    right,
                );
                r = evidence(pen, page, &files, (x, r, right));
            }
            pen.shown = Some((start.saturating_sub(1), r));
        }
    }
    r + 1
}

/// Whether a recommendation only says again what the sidebar's Needs you shows with its
/// own answer: the open decision, an agent's note, the catch-up's notes. While the sidebar
/// shows this project beside the Brief, the Brief leaves those out.
pub fn says_a_need(rec: &Recommendation) -> bool {
    ["review-decision-", "review-note-", "review-catch-up-"]
        .iter()
        .any(|kind| rec.id.starts_with(kind))
}

pub(super) fn project_brief(
    pen: &mut Pen,
    (compass, side): (&dyn Source, bool),
    page: &Page,
    project: &Project,
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    let title_end = pen.words(
        (x, r),
        "Project brief",
        (pen.theme.heading, true, 115),
        right,
    );
    let refresh = Hit::BriefRefresh;
    let refresh_x = right.saturating_sub(pen.button_width("Refresh")).max(x);
    if f32::from(refresh_x) < title_end + 1.0 {
        r += 1;
    }
    pen.button(
        (refresh_x, r),
        "Refresh",
        page.brief.focus.as_ref() == Some(&refresh),
        refresh,
    );
    r += 1;
    let preview = page
        .brief
        .preview
        .then(|| compass.preview(&project.root))
        .flatten();
    let local = preview.and_then(|p| p.report);
    let Some(brief) = local
        .map(|read| &read.brief)
        .or_else(|| compass.brief(&project.root))
    else {
        return r + pen.para((x, r), "Reading project evidence…", (quiet, NOTE), right);
    };
    let checked = if preview.map_or(compass.fresh(), |p| !p.loading) {
        local
            .map(|read| read.checked)
            .or(compass.last_read())
            .map_or_else(
                || "Read from workspace files".to_string(),
                |at| {
                    let sec = at / 1000;
                    format!(
                        "Checked {:02}:{:02}:{:02} UTC",
                        sec / 3600 % 24,
                        sec / 60 % 60,
                        sec % 60
                    )
                },
            )
    } else {
        "Refreshing workspace evidence…".to_string()
    };
    let freshness = match brief.latest_evidence_at {
        Some(at) => format!("{checked} · Latest evidence {}", iso_date(at)),
        None => checked,
    };
    r += pen.para((x, r), &freshness, (quiet, NOTE), right);
    let before_comparison = r;
    if let Some(study) = &project.research {
        r = comparison::draw(pen, page, study, (x, r, right));
    }
    let comparing = r != before_comparison;
    // What changed since the person last looked, as All projects says it, so the Brief
    // answers "what's new?" before anyone asks an agent.
    if !page.brief.preview
        && !comparing
        && let Some(Some(seen)) = page.seen_before.get(&project.root)
    {
        // What needs the person is the sidebar's to say while it's beside the Brief, and a
        // look with nothing new says nothing here. Otherwise it says how many of all that
        // needs the person are here, beside the bar's count of every tracked project's.
        let needs = cellix_wire::compass::needs_said(project, None);
        let scoped = cellix_wire::compass::needs_said(project, Some(compass.needs_count()));
        let said: Vec<String> = cellix_wire::compass::since(project, *seen)
            .into_iter()
            .filter_map(|s| {
                if Some(&s) == needs.as_ref() {
                    return if side { None } else { scoped.clone() };
                }
                (s != "Nothing has changed since then.").then_some(s)
            })
            .collect();
        if !said.is_empty() {
            let when = match when_words(*seen, crate::compass::now_ms()).as_str() {
                "today" => "earlier today".to_string(),
                "yesterday" => "yesterday".to_string(),
                date => format!("on {date}"),
            };
            let lead = format!("Since you last looked {when}:");
            r += pen.para(
                (x, r),
                &format!("{lead} {}", said.join(" ")),
                (quiet, NOTE),
                right.min(x + READING),
            );
        }
    }
    // How the agents work here is set up in the Agents tab; the Brief only says when there's
    // nothing approved, with the button that sets it up.
    let harness = match project.harness {
        None | Some(HarnessReport::Unavailable) => Some(("No harness yet", "Set up")),
        Some(HarnessReport::Proposed { .. }) => Some(("Harness drafted, not approved", "Review")),
        Some(HarnessReport::Approved { .. } | HarnessReport::ApprovalUnavailable) => None,
    };
    if let Some((said, press)) = harness {
        let end = pen.words((x, r), said, (quiet, false, NOTE), right);
        let at = end.ceil() as u16 + 2;
        if at + pen.button_width(press) <= right {
            pen.button(
                (at, r),
                press,
                false,
                Hit::AdoptHarness(project.root.clone()),
            );
        }
        r += 1;
    }
    let saved = project.brief_synthesis.as_ref();
    let current = local.map_or_else(
        || compass.current_synthesis(&project.root),
        |read| read.current_synthesis,
    );
    // A current written summary says where the project stands; the composed headline
    // would say it again just above it.
    if comparing {
        if let Some(HarnessReport::Approved { objective, .. }) = &project.harness {
            r += pen.para((x, r), objective, (text, 100), right.min(x + READING));
        }
    } else if !(current && saved.is_some_and(|s| s.written())) {
        r += pen.para((x, r), &brief.summary, (text, 105), right);
    }
    r += 1;
    // Ask Compass, over the summary and findings it answers from, at a reading width.
    if !page.brief.preview {
        r = ask_compass(pen, compass, page, (project, brief), (x, r, right));
    }
    let beside = right.saturating_sub(x) >= 102;
    let divide = x + (right - x) / 2;
    let findings_right = if beside {
        divide - 2
    } else {
        right.min(x + READING)
    };
    let top = r;
    r = summary(
        pen,
        compass,
        page,
        project,
        brief,
        (saved, current),
        (x, r, findings_right),
    );
    pen.words((x, r), "Findings", (text, true, 105), findings_right);
    r += 1;
    for (index, finding) in brief.findings.iter().enumerate() {
        let with_table = brief.comparison_finding == Some(index) && !brief.comparisons.is_empty();
        if current
            && saved.is_some_and(|s| {
                !s.written()
                    && s.narrative.iter().any(|p| {
                        p == &format!(
                            "{} ({}). {}",
                            finding.title, finding.provenance, finding.detail
                        )
                    })
            })
        {
            if with_table {
                r = comparisons(
                    pen,
                    page,
                    project.research.as_ref(),
                    &brief.comparisons,
                    (x, r, findings_right),
                ) + 1;
            }
            continue;
        }
        // Its title in bold; how it was recorded only where that isn't plainly "recorded".
        let title = if comparing && finding.id == "scoreboard" {
            "Scoreboard · Best runs"
        } else {
            &finding.title
        };
        let end = pen.words((x, r), title, (text, true, 100), findings_right);
        if finding.provenance != "recorded" {
            let at = (end.ceil() as u16).saturating_add(1);
            if at + 4 < findings_right {
                pen.words(
                    (at, r),
                    &format!("· {}", finding.provenance),
                    (quiet, false, NOTE),
                    findings_right,
                );
            }
        }
        r += 1;
        r += pen.para((x, r), &finding.detail, (text, NOTE), findings_right);
        if with_table {
            r = comparisons(
                pen,
                page,
                project.research.as_ref(),
                &brief.comparisons,
                (x, r, findings_right),
            );
        }
        // Where it was read (files, notes, commits) is evidence: a press away, not the
        // finding's words.
        let sources: Vec<&String> = finding
            .evidence
            .iter()
            .filter(|source| {
                !with_table || !brief.comparisons.iter().any(|row| row.evidence == **source)
            })
            .collect();
        let id = finding
            .source_id
            .as_ref()
            .filter(|id| !finding.detail.contains(id.as_str()) && !finding.evidence.contains(id));
        let count = sources.len() + usize::from(id.is_some());
        if count > 0 {
            let key = format!("finding:{}", finding.id);
            let open = page.brief.expanded.as_ref() == Some(&key);
            let label = if open {
                "Hide sources".to_string()
            } else {
                format!("Sources ({count})")
            };
            r = controls(
                pen,
                page,
                (x, r, findings_right),
                vec![(&label, Hit::BriefExpand(key), false)],
            );
            if open {
                let start = r;
                if let Some(id) = id {
                    r += pen.para((x, r), id, (quiet, NOTE), findings_right);
                }
                for source in sources {
                    r = evidence(
                        pen,
                        page,
                        std::slice::from_ref(source),
                        (x, r, findings_right),
                    );
                }
                pen.shown = Some((start.saturating_sub(1), r));
            }
        }
        r += 1;
    }
    let findings_end = r;
    let (x, mut r) = if beside { (divide + 2, top) } else { (x, r) };
    pen.words((x, r), "Recommendations", (text, true, 105), right);
    r += 1;
    if compass.brief_busy() == Some(project.root.as_path()) {
        r += pen.para((x, r), "Updating recommendations…", (quiet, NOTE), right);
    }
    let recs: Vec<&Recommendation> = brief
        .recommendations
        .iter()
        .filter(|rec| !(side && says_a_need(rec)))
        .collect();
    if recs.is_empty() {
        // Where the only ones say what the sidebar asks, the Brief says where they are: under
        // Needs you, as rows and cards both ("the sidebar's cards" left out an open decision,
        // which is a row).
        let said = if brief.recommendations.is_empty() {
            "No recommendations from the current evidence."
        } else {
            "Nothing more than the sidebar's Needs you asks of you."
        };
        r += pen.para((x, r), said, (quiet, NOTE), right);
    } else {
        let eligible = recs
            .iter()
            .filter(|rec| !project.brief_states.contains_key(&rec.id));
        let total = eligible.clone().count();
        let selected = eligible
            .filter(|rec| page.brief.selected.get(&rec.id) == Some(**rec))
            .count();
        if total > 0 && !page.brief.preview {
            let approved =
                cfg!(unix) && matches!(project.harness, Some(HarnessReport::Approved { .. }));
            let request = format!("Add as to-dos ({selected})");
            let mut buttons = vec![(
                if selected == total {
                    "Clear selection"
                } else {
                    "Select all"
                },
                Hit::BriefSelectAll,
                false,
            )];
            if selected > 0 {
                buttons.push((
                    &request,
                    if approved {
                        Hit::BriefScheduleSelected
                    } else {
                        Hit::BriefRequestSelected
                    },
                    true,
                ));
                buttons.push(("Not useful", Hit::BriefIgnoreSelected, false));
            }
            r = controls(pen, page, (x, r, right), buttons) + 1;
        }
        let mut shown = 0;
        for rec in recs.iter().copied() {
            if !page.brief.show_all
                && (shown >= 3
                    || matches!(
                        project.brief_states.get(&rec.id),
                        Some(State::Deferred | State::Ignored)
                    ))
            {
                continue;
            }
            shown += 1;
            r = recommendation(pen, page, project, rec, (x, r, right));
        }
        if page.brief.show_all || shown < recs.len() {
            let label = if page.brief.show_all {
                "Show top recommendations".to_string()
            } else {
                format!("Show all {} recommendations", recs.len())
            };
            r = controls(
                pen,
                page,
                (x, r, right),
                vec![(&label, Hit::BriefShowAll, false)],
            );
        }
    }
    r.max(findings_end)
}
