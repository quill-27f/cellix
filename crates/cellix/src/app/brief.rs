use super::*;
use crate::compass_view::{BriefAction, Hit};
use cellix_review::brief_actions::Action;
use cellix_review::compass::brief::Recommendation;
use std::collections::BTreeMap;

/// Resolve a file named by project evidence inside the attached workspace. A source
/// can include a one-based line after its final colon.
pub(super) fn evidence_file(root: &Path, link: &str) -> std::io::Result<(PathBuf, Option<usize>)> {
    let (path, line) = link
        .rsplit_once(':')
        .and_then(|(file, line)| {
            line.parse()
                .ok()
                .filter(|n| *n > 0)
                .map(|n| (file, Some(n)))
        })
        .unwrap_or((link, None));
    let file = inside(root, Path::new(path))
        .map_err(|_| std::io::Error::other("This evidence is unavailable in the workspace."))?;
    Ok((file, line))
}

/// The file at `path` from the folder `root`, where it is one inside it: a path of plain
/// names, with no `..`, no root of its own, and no link that leads out of the folder.
pub(super) fn inside(root: &Path, path: &Path) -> std::io::Result<PathBuf> {
    let invalid = || std::io::Error::other("That file isn't inside the project's folder");
    if path.as_os_str().is_empty()
        || path
            .components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(invalid());
    }
    let root = dunce::canonicalize(root)?;
    let file = dunce::canonicalize(root.join(path))?;
    if !file.starts_with(root) || !file.is_file() {
        return Err(invalid());
    }
    Ok(file)
}

impl App {
    pub(super) fn brief_hit(&mut self, hit: Hit) {
        // What the sidebar shows beside the page, the Brief leaves out, and so does what
        // Select all picks.
        let beside = self
            .compass_page
            .as_ref()
            .is_some_and(|page| self.compass_beside(page));
        let Some(page) = &self.compass_page else {
            return;
        };
        let Some(root) = page.project.clone() else {
            return;
        };
        let (preview, selected) = (page.brief.preview, page.brief.selected.clone());
        self.brief_do(root, (preview, &selected), hit, Some(beside));
    }

    /// Does what a press in the Brief of the project at `root` asks: of its preview, or of
    /// what Compass read, with these recommendations selected. `own` is whether the sidebar
    /// shows beside this window's page, for a press on it; a state window's press (None) moves
    /// nothing of this window's view, which isn't the one it pressed in.
    pub(super) fn brief_do(
        &mut self,
        root: PathBuf,
        (preview, selected): (bool, &BTreeMap<String, Recommendation>),
        hit: Hit,
        own: Option<bool>,
    ) {
        let (project, brief) = if preview {
            let Some(preview) = self.compass.preview_for(&root) else {
                return;
            };
            if hit == Hit::BriefRefresh {
                let scope = preview.scope.clone();
                if let Err(error) = self.compass.preview_brief(scope) {
                    self.say(format!("Couldn't read this workspace: {error}"));
                }
                return;
            }
            if !matches!(
                hit,
                Hit::BriefEvidence(_)
                    | Hit::BriefExpand(_)
                    | Hit::BriefCompare(_)
                    | Hit::BriefShowAll
            ) {
                return;
            }
            let Some(report) = &preview.report else {
                return;
            };
            (&report.project, &report.brief)
        } else {
            let Some(brief) = self.compass.briefs.get(&root) else {
                return;
            };
            let Some(project) = self.compass.project(&root) else {
                return;
            };
            (project, brief)
        };
        if matches!(
            hit,
            Hit::BriefTodo(_)
                | Hit::BriefAction(_, BriefAction::Discuss)
                | Hit::BriefGive(_)
                | Hit::BriefGiveMenu(_)
        ) && self.workspace.root() != root
            && !dunce::canonicalize(self.workspace.root()).is_ok_and(|workspace| {
                dunce::canonicalize(&root).is_ok_and(|project| workspace == project)
            })
        {
            self.say(format!(
                "Open {} as a workspace to use its To-dos and comments.",
                root.display()
            ));
            return;
        }
        let items = &brief.recommendations;
        match hit {
            Hit::BriefRefresh => self.compass.read(),
            Hit::BriefWrite => {
                let revision = cellix_review::brief_synthesis::revision(brief);
                self.start_briefing(root, revision);
            }
            Hit::BriefSelect(id) => {
                let Some(page) = self.compass_page.as_mut().filter(|_| own.is_some()) else {
                    return;
                };
                if let Some(rec) = items.iter().find(|r| r.id == id)
                    && !project.brief_states.contains_key(&id)
                    && page.brief.selected.remove(&id).as_ref() != Some(rec)
                {
                    page.brief.selected.insert(id, rec.clone());
                }
            }
            Hit::BriefSelectAll => {
                let (Some(page), Some(beside)) = (self.compass_page.as_mut(), own) else {
                    return;
                };
                let all: std::collections::BTreeMap<_, _> = items
                    .iter()
                    .filter(|rec| !project.brief_states.contains_key(&rec.id))
                    .filter(|rec| !(beside && crate::compass_view::says_a_need(rec)))
                    .map(|rec| (rec.id.clone(), rec.clone()))
                    .collect();
                if all == page.brief.selected {
                    page.brief.selected.clear();
                } else {
                    page.brief.selected = all;
                    page.brief.show_all = true;
                }
            }
            Hit::BriefCompare(pick) => {
                if let Some(page) = self.compass_page.as_mut().filter(|_| own.is_some()) {
                    page.brief.comparison = pick;
                }
            }
            Hit::BriefShowAll => {
                if let Some(page) = self.compass_page.as_mut().filter(|_| own.is_some()) {
                    page.brief.show_all = !page.brief.show_all;
                }
            }
            Hit::BriefExpand(id) => {
                let Some(page) = self.compass_page.as_mut().filter(|_| own.is_some()) else {
                    return;
                };
                page.brief.expanded = (page.brief.expanded.as_ref() != Some(&id)).then_some(id);
                self.reveal_compass_opened();
            }
            Hit::BriefTodo(id) => {
                if project.brief_states.contains_key(&id) {
                    self.todos.show(self.workspace.root());
                    self.open_todo_form_id(&format!("brief-{id}"));
                }
            }
            Hit::BriefEvidence(link) => {
                let listed = brief
                    .findings
                    .iter()
                    .flat_map(|f| &f.evidence)
                    .chain(items.iter().flat_map(|r| &r.evidence))
                    .any(|p| p == &link)
                    || brief.comparisons.iter().any(|row| row.evidence == link)
                    || brief.facts.iter().any(|fact| fact.links.contains(&link))
                    || (project.brief_synthesis.is_some() && link == cellix_review::compass::LOG);
                if listed {
                    match evidence_file(&root, &link) {
                        Ok((file, line)) => {
                            if let Err(error) = self.open(&file) {
                                self.say(format!("Couldn't open evidence: {error}"));
                            } else if let Some(line) = line {
                                self.go_to(crate::palette::Place { line, column: None });
                            }
                        }
                        Err(error) => self.say(format!("Couldn't open evidence: {error}")),
                    }
                }
            }
            // Give: the recommendation made a to-do and given to the default agent, or the
            // ▾'s menu of everyone else, under the pointer.
            Hit::BriefGive(ref id) | Hit::BriefGiveMenu(ref id) => {
                if !items.iter().any(|rec| rec.id == *id) {
                    return;
                }
                let giving = crate::give::Giving::Brief(root, id.clone());
                match (matches!(hit, Hit::BriefGive(_)), self.give_default()) {
                    (true, Some(default)) => self.give(giving, default.to),
                    _ => {
                        let (x, y) = self.view.pointer;
                        self.show_give_menu((x as u16, y as u16 + 1), giving);
                    }
                }
            }
            Hit::BriefAction(id, BriefAction::Discuss) => {
                let Some(rec) = items.iter().find(|r| r.id == id) else {
                    return;
                };
                let source = rec
                    .evidence
                    .iter()
                    .find_map(|file| evidence_file(&root, file).ok());
                let (file, line) = source.map_or_else(
                    || (String::new(), 1),
                    |(path, line)| (self.relative(&path), line.unwrap_or(1)),
                );
                let context = format!("Compass recommendation {}\n{}", rec.id, rec.title);
                let thread = self
                    .threads
                    .iter()
                    .find(|t| t.selection == context && !t.resolved)
                    .map(|t| t.id);
                self.write_comment(Draft {
                    thread,
                    file,
                    line,
                    quote: rec.title.clone(),
                    selection: context,
                    text: TextBox::default(),
                    copy: (0, 0),
                    basis: None,
                    ask: false,
                    code: false,
                    about: None,
                    editing: false,
                    reply: None,
                    kind: String::new(),
                });
            }
            Hit::BriefScheduleSelected | Hit::BriefAction(_, BriefAction::Schedule) => {
                let Some(cellix_review::compass::HarnessReport::Approved { runtime, .. }) =
                    &project.harness
                else {
                    return;
                };
                let ids = match hit {
                    Hit::BriefAction(id, _) if items.iter().any(|rec| rec.id == id) => vec![id],
                    Hit::BriefScheduleSelected
                        if !selected.is_empty()
                            && selected.values().all(|rec| {
                                items.contains(rec) && !project.brief_states.contains_key(&rec.id)
                            }) =>
                    {
                        selected.keys().cloned().collect()
                    }
                    _ => return,
                };
                self.workspace_request = Some(WorkspaceRequest::ScheduleBrief(
                    root,
                    runtime.revision.clone(),
                    ids,
                ));
            }
            Hit::BriefAction(_, _) | Hit::BriefRequestSelected | Hit::BriefIgnoreSelected => {
                let (recs, action) = match hit {
                    Hit::BriefAction(id, op) => {
                        let Some(rec) = items.iter().find(|r| r.id == id) else {
                            return;
                        };
                        let action = match op {
                            BriefAction::Request => Action::Request,
                            BriefAction::Defer => Action::Defer,
                            BriefAction::Ignore => Action::Ignore,
                            BriefAction::Restore => Action::Restore,
                            BriefAction::Discuss | BriefAction::Schedule => return,
                        };
                        (vec![rec.clone()], action)
                    }
                    _ => {
                        let picked: Vec<_> = items
                            .iter()
                            .filter(|r| {
                                selected.get(&r.id) == Some(*r)
                                    && !project.brief_states.contains_key(&r.id)
                            })
                            .cloned()
                            .collect();
                        if picked.is_empty() || picked.len() != selected.len() {
                            self.say(
                                "The selection changed. Select the current recommendations again.",
                            );
                            return;
                        }
                        let action = if hit == Hit::BriefIgnoreSelected {
                            Action::Ignore
                        } else {
                            Action::Request
                        };
                        (picked, action)
                    }
                };
                if let Err(error) = self.compass.apply_brief(root, recs, action) {
                    self.say(error.to_string());
                }
            }
            _ => (),
        }
    }

    pub(super) fn brief_key(&mut self, key: KeyEvent) -> bool {
        if self
            .compass_page
            .as_ref()
            .is_none_or(|p| p.view != crate::compass_view::View::Brief)
        {
            return false;
        }
        // Writing a question for Ask Compass: the keys are its, Enter asks, Escape leaves it.
        if self
            .compass_page
            .as_ref()
            .is_some_and(|page| page.brief.typing)
        {
            match key.key {
                Key::Enter => self.submit_compass_question(),
                Key::Esc | Key::Tab | Key::BackTab => {
                    if let Some(page) = &mut self.compass_page {
                        page.brief.typing = false;
                    }
                }
                _ => {
                    if let Some(page) = &mut self.compass_page {
                        page.brief.question.line_key(key);
                    }
                }
            }
            return true;
        }
        match key.key {
            Key::Char('r') => self.brief_hit(Hit::BriefRefresh),
            Key::Tab | Key::BackTab => {
                let reverse = key.key == Key::BackTab || key.mods.shift;
                let mut available = Vec::new();
                for hit in self
                    .compass_page_spots()
                    .0
                    .into_iter()
                    .map(|(_, hit)| hit)
                    .filter(|hit| {
                        matches!(
                            hit,
                            Hit::View(_)
                                | Hit::BriefRefresh
                                | Hit::BriefWrite
                                | Hit::BriefEvidence(_)
                                | Hit::BriefTodo(_)
                                | Hit::BriefAction(..)
                                | Hit::BriefSelect(_)
                                | Hit::BriefCompare(_)
                                | Hit::BriefExpand(_)
                                | Hit::BriefSelectAll
                                | Hit::BriefScheduleSelected
                                | Hit::BriefRequestSelected
                                | Hit::BriefIgnoreSelected
                                | Hit::BriefShowAll
                                | Hit::BriefSummarySettings
                                | Hit::BriefQuestion
                                | Hit::BriefAsk
                        )
                    })
                {
                    if !available.contains(&hit) {
                        available.push(hit);
                    }
                }
                if !available.is_empty() {
                    let page = self.compass_page.as_mut().unwrap();
                    let current = available
                        .iter()
                        .position(|hit| Some(hit) == page.brief.focus.as_ref());
                    let next = if reverse {
                        current
                            .unwrap_or(0)
                            .checked_sub(1)
                            .unwrap_or(available.len() - 1)
                    } else {
                        current.map_or(0, |i| (i + 1) % available.len())
                    };
                    page.brief.focus = Some(available[next].clone());
                }
            }
            Key::Enter | Key::Char(' ') => {
                if let Some(hit) = self
                    .compass_page
                    .as_ref()
                    .and_then(|p| p.brief.focus.clone())
                    && self.compass_page_spots().0.iter().any(|(_, h)| *h == hit)
                {
                    self.use_compass_hit(hit);
                }
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::evidence_file;
    use std::fs;

    #[test]
    fn compass_brief_evidence_stays_in_its_workspace() {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().join("project");
        fs::create_dir(&root).unwrap();
        fs::write(home.path().join("private.md"), "private").unwrap();
        fs::write(root.join("plan.md"), "plan").unwrap();
        assert_eq!(evidence_file(&root, "plan.md:2").unwrap().1, Some(2));
        assert!(evidence_file(&root, "../private.md").is_err());
        assert!(evidence_file(&root, home.path().join("private.md").to_str().unwrap()).is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(home.path(), root.join("elsewhere")).unwrap();
            assert!(evidence_file(&root, "elsewhere/private.md").is_err());
        }
    }
}
