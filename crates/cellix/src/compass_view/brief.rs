use super::*;
use cellix_review::compass::brief::Recommendation;
use cellix_review::{brief_actions::State, compass::HarnessReport};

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
    let approved = cfg!(unix) && matches!(project.harness, Some(HarnessReport::Approved { .. }));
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
    if !page.brief.preview {
        if state.is_none() {
            // Picked, the bar above holds the main action for all of them, so the row's
            // own is quiet.
            actions.push(if approved {
                ("Schedule work", action(BriefAction::Schedule), !picked)
            } else {
                ("Request work", action(BriefAction::Request), !picked)
            });
        } else if matches!(state, Some(State::Ignored | State::Deferred)) {
            actions.push(("Restore", action(BriefAction::Restore), true));
        } else if state != Some(&State::Blocked) {
            let schedule = approved && state == Some(&State::AwaitingApproval);
            if schedule {
                actions.push(("Schedule work", action(BriefAction::Schedule), true));
            }
            actions.push(("Open To-do", Hit::BriefTodo(rec.id.clone()), !schedule));
        }
    }
    actions.push((
        if expanded { "Less" } else { "More" },
        Hit::BriefExpand(rec.id.clone()),
        false,
    ));
    r = controls(pen, page, (x, r, right), actions);
    let details_start = r;
    if expanded {
        // The rest of what can be done with it, each saying what it does.
        if !page.brief.preview {
            let mut more = Vec::new();
            if state.is_none() {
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
                        cellix_review::brief_actions::DEFER_DAYS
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
    rows: &[cellix_review::compass::brief::Comparison],
    (x, mut r, findings_right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    if let Some(first) = rows.first() {
        pen.words(
            (x, r),
            "Comparable results",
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
fn summary(
    pen: &mut Pen,
    compass: &Compass,
    page: &Page,
    project: &Project,
    brief: &cellix_review::compass::brief::Brief,
    (saved, current): (Option<&cellix_review::brief_synthesis::Saved>, bool),
    (x, mut r, right): (u16, u16, u16),
) -> u16 {
    let text = pen.theme.text.fg;
    let quiet = pen.theme.secondary_words();
    let writing = compass.writing_summary.as_ref() == Some(&project.root);
    let agent = compass.summary_agent.as_deref();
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
        let cited: Vec<&cellix_review::compass::brief::Fact> = if saved.written() {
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
    (compass, side): (&Compass, bool),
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
        || compass.current_syntheses.contains(&project.root),
        |read| read.current_synthesis,
    );
    // A current written summary says where the project stands; the composed headline
    // would say it again just above it.
    if !(current && saved.is_some_and(|s| s.written())) {
        r += pen.para((x, r), &brief.summary, (text, 105), right);
    }
    r += 1;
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
                r = comparisons(pen, page, &brief.comparisons, (x, r, findings_right)) + 1;
            }
            continue;
        }
        // Its title in bold; how it was recorded only where that isn't plainly "recorded".
        let end = pen.words((x, r), &finding.title, (text, true, 100), findings_right);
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
            r = comparisons(pen, page, &brief.comparisons, (x, r, findings_right));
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
    if compass.brief_busy.as_ref() == Some(&project.root) {
        r += pen.para((x, r), "Updating recommendations…", (quiet, NOTE), right);
    }
    let recs: Vec<&Recommendation> = brief
        .recommendations
        .iter()
        .filter(|rec| !(side && says_a_need(rec)))
        .collect();
    if recs.is_empty() {
        // Where the only ones say what the sidebar's cards ask, the Brief says where they are.
        let said = if brief.recommendations.is_empty() {
            "No recommendations from the current evidence."
        } else {
            "Nothing more than the sidebar's cards ask of you."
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
