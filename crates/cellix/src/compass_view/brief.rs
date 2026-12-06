use super::*;
use cellix_review::compass::brief::Recommendation;
use cellix_review::{brief_actions::State, compass::HarnessReport};

fn status(state: Option<&State>) -> &'static str {
    match state {
        None => "Proposed",
        Some(State::Deferred) => "Deferred",
        Some(State::Ignored) => "Ignored",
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
    let approved = cfg!(unix) && matches!(project.harness, Some(HarnessReport::Approved { .. }));
    let state = project.brief_states.get(&rec.id);
    let meta = format!("{} · {} priority", status(state), rec.priority);
    pen.words((x, r), &meta, (quiet, false, NOTE), right);
    r += 1;
    r += pen.para((x, r), &rec.title, (text, 105), right);
    r += pen.para((x, r), &rec.reason, (text, NOTE), right);
    let expanded = page.brief.expanded.as_ref() == Some(&rec.id);
    let action = |op| Hit::BriefAction(rec.id.clone(), op);
    let mut actions = Vec::new();
    if !page.brief.preview {
        if state.is_none() {
            // A picked recommendation says so in its filled button; the bulk bar above
            // then holds the main action for all of them.
            let picked = page.brief.selected.get(&rec.id) == Some(rec);
            actions.extend([
                // The check mark is the state; solid fill stays for actions.
                (
                    if picked { "✓ Selected" } else { "Select" },
                    Hit::BriefSelect(rec.id.clone()),
                    false,
                ),
                if approved {
                    ("Schedule work", action(BriefAction::Schedule), !picked)
                } else {
                    ("Request work", action(BriefAction::Request), !picked)
                },
                ("Defer", action(BriefAction::Defer), false),
                ("Ignore", action(BriefAction::Ignore), false),
            ]);
        } else if matches!(state, Some(State::Ignored | State::Deferred)) {
            actions.push(("Restore", action(BriefAction::Restore), true));
        } else if state != Some(&State::Blocked) {
            let schedule = approved && state == Some(&State::AwaitingApproval);
            if schedule {
                actions.push(("Schedule work", action(BriefAction::Schedule), true));
            }
            actions.push(("Open To-do", Hit::BriefTodo(rec.id.clone()), !schedule));
        }
        actions.push(("Discuss", action(BriefAction::Discuss), false));
    }
    actions.push((
        if expanded {
            "Hide details"
        } else {
            "View evidence"
        },
        Hit::BriefExpand(rec.id.clone()),
        false,
    ));
    r = controls(pen, page, (x, r, right), actions);
    let details_start = r;
    if expanded {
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
    rows: &[cellix_review::compass::brief::Comparison],
    (x, mut r, findings_right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    if let Some(first) = rows.first() {
        pen.words(
            (x, r),
            "Comparable results",
            (text, true, 105),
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
            let name = format!("{} · {}", row.role, row.name);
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

pub(super) fn project_brief(
    pen: &mut Pen,
    compass: &Compass,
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
        .then(|| compass.preview_for(&project.root))
        .flatten();
    let local = preview.and_then(|p| p.report.as_ref());
    let Some(brief) = local
        .map(|read| &read.brief)
        .or_else(|| compass.briefs.get(&project.root))
    else {
        return r + pen.para((x, r), "Reading project evidence…", (quiet, NOTE), right);
    };
    let checked = if preview.map_or(compass.fresh, |p| !p.loading()) {
        local
            .map(|read| read.checked)
            .or(compass.last_read)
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
    r += pen.para((x, r), &brief.summary, (text, 105), right.min(x + READING));
    r += 1;
    let beside = right.saturating_sub(x) >= 102;
    let divide = x + (right - x) / 2;
    let findings_right = if beside {
        divide - 2
    } else {
        right.min(x + READING)
    };
    let top = r;
    let saved = project.brief_synthesis.as_ref();
    let current = local.map_or_else(
        || compass.current_syntheses.contains(&project.root),
        |read| read.current_synthesis,
    );
    if let Some(saved) = saved {
        let clock = saved.at / 1000;
        let when = format!(
            "{} {:02}:{:02} UTC",
            iso_date(saved.at),
            clock / 3600 % 24,
            clock / 60 % 60
        );
        let label = if current {
            "Lead briefing"
        } else {
            "Earlier lead briefing · evidence changed"
        };
        r += pen.para(
            (x, r),
            &format!("{label} · {} · {when}", saved.by),
            (pen.theme.heading, NOTE),
            findings_right,
        );
        if !current {
            r = controls(
                pen,
                page,
                (x, r, findings_right),
                vec![(
                    "Open project journal",
                    Hit::BriefEvidence(cellix_review::compass::LOG.into()),
                    false,
                )],
            );
        }
        if current {
            for (i, paragraph) in saved.narrative.iter().enumerate() {
                r += pen.para((x, r), paragraph, (text, NOTE), findings_right);
                if let Some(sources) = saved.evidence.get(i) {
                    for source in sources {
                        if brief.findings.iter().any(|f| f.evidence.contains(source)) {
                            r = evidence(
                                pen,
                                page,
                                std::slice::from_ref(source),
                                (x, r, findings_right),
                            );
                        } else {
                            r += pen.para((x, r), source, (quiet, NOTE), findings_right);
                        }
                    }
                }
            }
        }
        r += 1;
    }
    pen.words((x, r), "Findings", (text, true, 105), findings_right);
    r += 1;
    for (index, finding) in brief.findings.iter().enumerate() {
        let with_table = brief.comparison_finding == Some(index) && !brief.comparisons.is_empty();
        if current
            && saved.is_some_and(|s| {
                s.narrative.iter().any(|p| {
                    p == &format!(
                        "{} ({}). {}",
                        finding.title, finding.provenance, finding.detail
                    )
                })
            })
        {
            if with_table {
                r = comparisons(pen, page, &brief.comparisons, (x, r, findings_right)) + 1;
            }
            continue;
        }
        r += pen.para(
            (x, r),
            &format!("{} · {}", finding.title, finding.provenance),
            (pen.theme.heading, 100),
            findings_right,
        );
        r += pen.para((x, r), &finding.detail, (text, NOTE), findings_right);
        if let Some(id) = &finding.source_id
            && !finding.detail.contains(id)
            && !finding.evidence.contains(id)
        {
            pen.words((x, r), id, (quiet, false, NOTE), findings_right);
            r += 1;
        }
        if with_table {
            r = comparisons(pen, page, &brief.comparisons, (x, r, findings_right));
        }
        for source in &finding.evidence {
            if !with_table || !brief.comparisons.iter().any(|row| row.evidence == *source) {
                r = evidence(
                    pen,
                    page,
                    std::slice::from_ref(source),
                    (x, r, findings_right),
                );
            }
        }
        r += 1;
    }
    let findings_end = r;
    let (x, mut r) = if beside { (divide + 2, top) } else { (x, r) };
    pen.words((x, r), "Recommendations", (text, true, 105), right);
    r += 1;
    if compass.brief_busy.as_ref() == Some(&project.root) {
        r += pen.para((x, r), "Updating recommendations…", (quiet, NOTE), right);
    }
    if brief.recommendations.is_empty() {
        r += pen.para(
            (x, r),
            "No recommendations from the current evidence.",
            (quiet, NOTE),
            right,
        );
    } else {
        let eligible = brief
            .recommendations
            .iter()
            .filter(|rec| !project.brief_states.contains_key(&rec.id));
        let total = eligible.clone().count();
        let selected = eligible
            .filter(|rec| page.brief.selected.get(&rec.id) == Some(rec))
            .count();
        if total > 0 && !page.brief.preview {
            let approved =
                cfg!(unix) && matches!(project.harness, Some(HarnessReport::Approved { .. }));
            let request = if approved {
                format!("Schedule selected ({selected})")
            } else {
                format!("Request selected ({selected})")
            };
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
                buttons.push(("Ignore selected", Hit::BriefIgnoreSelected, false));
            }
            r = controls(pen, page, (x, r, right), buttons) + 1;
        }
        let mut shown = 0;
        for rec in &brief.recommendations {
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
        if page.brief.show_all || shown < brief.recommendations.len() {
            let label = if page.brief.show_all {
                "Show top recommendations".to_string()
            } else {
                format!("Show all {} recommendations", brief.recommendations.len())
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
