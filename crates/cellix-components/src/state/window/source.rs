//! Source Control is a list of controls. Only the draft is selectable.
//! It stays in the window, including through resync and rejected commits.
use super::{Applied, Input, Key, LinkPick, MouseKind, Out, Replica, Window};
use crate::{
    look::Look,
    menu::{Item, Menu},
    source::{Hit, Source, StashAction},
};
use cellix_input::Command;
use cellix_render::{Grid, Measure, Rect};
use cellix_wire::{
    source::{Keep, MOST_ROWS, Press, SINCE},
    state::{Action, SHELL},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Painted {
    revision: u64,
    area: Rect,
    top: usize,
    folded: (bool, bool),
    cells: bool,
    pixels: Option<(u32, u32)>,
    size: (u16, u16),
}

#[derive(Default)]
pub(super) struct Panel {
    pub new_cards: Vec<Card>,
    cards: Vec<Card>,
    card_down: Option<Card>,
    pub shown: bool,
    pub beside: bool,
    pub asking: Option<u64>,
    pub review_draft: String,
    pub review_commit: Option<u64>,
    pub view: Source,
    generation: u64,
    revision: u64,
    stashes_omitted: bool,
    pub drawn: Option<Painted>,
    pub visible: Option<Painted>,
    down: Option<(Painted, Hit, u16)>,
    selecting: Option<usize>,
    committing: Option<(u64, String)>,
}
impl std::fmt::Debug for Panel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Source")
            .field("visible", &self.visible)
            .finish()
    }
}
impl Panel {
    pub fn unseen(&mut self) {
        self.cancel();
        self.cards.clear();
        self.new_cards.clear();
        self.card_down = None;
    }
    pub fn cancel(&mut self) {
        self.visible = None;
        self.down = None;
        self.selecting = None;
        self.drawn = None;
    }
    pub fn take(&mut self, applied: &Applied) {
        if applied.snapshot {
            self.generation = 0;
            self.revision = 0;
            self.committing = None;
            self.cancel();
        }
        if let Some(serial) = applied.committed
            && let Some((sent, text)) = &self.committing
            && serial == *sent
        {
            if self.view.message.text() == text {
                self.view.message.clear();
                self.view.focused = false;
            }
            self.committing = None;
        }
        if let Some(list) = applied.source.as_deref()
            && self.generation != 0
            && list.generation == self.generation
            && list.revision > self.revision
        {
            self.revision = list.revision;
            self.stashes_omitted = list.stashes_omitted;
            self.view.replace_list(list.clone());
            self.cancel();
        }
    }

    fn stamp(&self, area: Rect, measure: &dyn Measure, size: (u16, u16)) -> Painted {
        Painted {
            revision: self.revision,
            area,
            top: self.view.offset(),
            folded: (self.view.graph_folded, self.view.stashes_folded),
            cells: measure.in_cells(),
            pixels: measure.cell_pixels(),
            size,
        }
    }
}
const ADVICE: &str = " Add a .gitignore or use Git.";

fn too_many(n: usize) -> String {
    format!("Too many changes to list ({n}).{ADVICE}")
}

impl Panel {
    pub(super) fn status<'a>(&self, words: &'a str, width: u16) -> &'a str {
        if self.shown
            && self.view.too_large.is_some()
            && width < crate::source::ADVICE_IN_PANEL_BELOW
        {
            words.strip_suffix(ADVICE).unwrap_or(words)
        } else {
            words
        }
    }
}

impl Window {
    pub(super) fn take_source(&mut self, replica: &Replica, applied: &Applied) {
        let s = &mut self.source;
        let before = s.revision;
        s.take(applied);
        if s.revision != before
            && let Some(list) = applied.source.as_deref()
        {
            if let Some(n) = list.too_large
                && list.staged_omitted.is_none()
            {
                self.said = Some(too_many(n));
            } else if list.files_omitted {
                self.said = Some("Too many files to list here".into());
            }
        }
        if s.committing
            .as_ref()
            .is_some_and(|(serial, _)| replica.through >= *serial)
        {
            s.committing = None;
        }
        if let Some(serial) = s.asking
            && replica.through >= serial
        {
            s.asking = None;
            if applied.commit_prompt == Some(serial)
                && self.prompt.is_none()
                && self.review.id.is_some()
            {
                self.prompt = Some((
                    super::go_to_line::Prompt::Commit(serial),
                    s.review_draft.clone().into(),
                ));
            }
        }
        if let Some(serial) = s.review_commit
            && replica.through >= serial
        {
            s.review_commit = None;
            if applied.committed == Some(serial) {
                s.review_draft.clear();
            }
        }
    }

    pub fn source_graph(&self) -> &crate::source::Graph {
        &self.source.view.graph
    }
    /// The commit field owned by this window.
    pub fn source_message(&self) -> (&str, bool) {
        (self.source.view.message.text(), self.source.view.focused)
    }

    /// Source Control at the side of Review as it opens, where there's room for both, as on
    /// frames.
    pub(super) fn source_beside_review(&mut self, replica: &Replica) -> Vec<Out> {
        let shown = self.source.shown && !self.tree_hidden;
        let wide = crate::review::MIN_SIDE_BY_SIDE;
        let sidebar = (self.size.0 / 4).clamp(crate::tree::LEAST_WIDTH, crate::tree::WIDTH);
        let room = self.size.0.saturating_sub(self.rail_width() + sidebar);
        if replica.minor < SINCE || shown || self.review.id.is_some() || room < wide {
            return Vec::new();
        }
        self.show_source(replica, false)
    }

    pub(super) fn show_source(&mut self, replica: &Replica, history: bool) -> Vec<Out> {
        self.compass.sidebar = false;
        self.tree_hidden = self.source.shown && !self.tree_hidden && !history;
        self.source.shown = true;
        self.project.shown = false;
        self.project.panel.focus = None;
        self.project.target = None;
        self.todos.shown = false;
        self.outline.shown = false;
        self.agent_context.shown = false;
        self.side.focused = false;
        if history {
            self.source.view.show_graph();
        }
        self.lay_out();
        let mut out = self.watch_source(replica);
        out.extend(self.watch_outline(replica));
        out.extend(self.watch_todos(replica));
        out
    }

    pub(super) fn watch_source(&mut self, replica: &Replica) -> Vec<Out> {
        if replica.minor < SINCE {
            return vec![];
        }
        let watch = self.source.shown && !self.tree_hidden && self.layout().tree.is_some();
        if watch == (self.source.generation != 0) {
            return vec![];
        }
        self.source.cancel();
        self.source.revision = 0;
        if !watch {
            self.source.view.focused = false;
        }
        let out = self.act_on(
            replica,
            SHELL,
            Action::WatchSource {
                rows: if watch { MOST_ROWS as u32 } else { 0 },
            },
        );
        self.source.generation = if watch { self.serial } else { 0 };
        out
    }
    pub(super) fn draw_source(
        &mut self,
        grid: &mut Grid,
        area: Rect,
        replica: &Replica,
        look: Look,
    ) {
        let s = &mut self.source;
        if s.revision == 0 {
            grid.fill(area, look.theme.sidebar);
            let text = "Reading Source Control…";
            grid.label(area.x + 1, area.y, text, look.theme.sidebar, area.right());
            return;
        }
        // Only while the panel is Review's list, as on frames: beside a list of its own, that
        // one marks it.
        s.view.shown = self
            .review
            .id
            .filter(|_| self.review.view.beside_panel)
            .and_then(|_| self.review.view.current_path())
            .map(ToOwned::to_owned);
        s.view.draw(
            grid,
            area,
            replica.shell.branch.as_deref(),
            (self.hover, self.foot.desktop),
            look.measure,
            look.theme,
        );
        s.drawn = Some(s.stamp(area, look.measure, self.size));
    }
    pub(super) fn send_source(&mut self, revision: u64, press: Press) -> Vec<Out> {
        if revision != self.source.revision || revision == 0 {
            self.said = Some("Source Control changed. Look again.".into());
            return vec![];
        }
        if matches!(press, Press::Commit(_)) && self.source.committing.is_some() {
            return Vec::new();
        }
        self.serial += 1;
        if matches!(press, Press::Open(_) | Press::File(_) | Press::ShowStash(_)) {
            self.source.beside = true;
        }
        if let Press::Commit(ref msg) = press {
            self.source.committing = Some((self.serial, msg.clone()));
        }
        vec![self.send(SHELL, revision, Action::Source(press))]
    }
    pub(super) fn source_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if let Some(out) = self.card_press(replica, input) {
            return Some(out);
        }
        if !self.source.shown || self.tree_hidden {
            return None;
        }
        let area = self.layout().tree?;
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
            && y.floor() == f32::from(area.y)
            && area.contains(x.max(0.0) as u16, area.y)
            && crate::source::on_branch(area, replica.shell.branch.as_deref(), *x, measure)
        {
            return Some(self.open_branches(replica));
        }
        let s = &mut self.source;
        let stamp = s.stamp(area, measure, self.size);
        let visible = s.visible == Some(stamp);
        let n;
        let hit = match input {
            Input::Text(text) if s.view.focused => {
                s.view.message_insert(text);
                return Some(vec![]);
            }
            Input::Key { key, mods, repeat } if s.view.focused => {
                let event = cellix_wire::key_event(*key, *mods);
                let cmd = self.bindings.command(event);
                match key {
                    Key::Esc => s.view.focused = false,
                    Key::Enter if mods.shift || mods.alt => s.view.message_insert("\n"),
                    Key::Enter if !repeat && visible => {
                        return Some(self.source_press(Hit::Commit, None));
                    }
                    Key::Enter => {}
                    _ if matches!(cmd, Some(Command::Copy | Command::Cut)) => {
                        let text = s.view.message.selected().map(str::to_owned);
                        if cmd == Some(Command::Cut) {
                            s.view.message.delete_selection();
                        }
                        return Some(text.into_iter().map(Out::Clipboard).collect());
                    }
                    _ => {
                        if !s.view.message_key(event, cmd) {
                            return None;
                        }
                    }
                }
                return Some(vec![]);
            }
            Input::Mouse {
                x, y, kind, steps, ..
            } => {
                let at = (*x as u16, *y as u16);
                if *kind == MouseKind::Drag
                    && let Some(anchor) = s.selecting
                {
                    if visible
                        && let Some(place) = s.view.message_place(area, (*x, at.1), measure, true)
                    {
                        s.view.message.select(anchor, place);
                    }
                    return Some(Vec::new());
                }
                if *kind != MouseKind::Move {
                    s.selecting = None;
                }
                if !area.contains(at.0, at.1) {
                    if *kind == MouseKind::Left {
                        s.view.focused = false;
                    }
                    if !matches!(kind, MouseKind::Move) {
                        s.down = None;
                    }
                    return None;
                }
                match kind {
                    MouseKind::ScrollDown | MouseKind::ScrollUp => {
                        let by = isize::from((*steps).max(1));
                        s.view.scroll_by(if *kind == MouseKind::ScrollUp {
                            -by
                        } else {
                            by
                        });
                        s.cancel();
                        return Some(vec![]);
                    }
                    MouseKind::Left if visible => {
                        self.side.focused = false;
                        let hit = s.view.hit(area, at, measure);
                        s.view.focused = hit == Some(Hit::Message);
                        if s.view.focused {
                            s.view.press_message(area, (*x, at.1), measure);
                            s.selecting = Some(s.view.message_caret());
                        }
                        s.down = hit.map(|hit| (stamp, hit, at.1));
                        return Some(vec![]);
                    }
                    MouseKind::Up if visible => {
                        let Some((was, hit, row)) = s.down.take() else {
                            return Some(vec![]);
                        };
                        if stamp != was
                            || row != at.1
                            || s.view.hit(area, at, measure).as_ref() != Some(&hit)
                        {
                            return Some(vec![]);
                        }
                        if hit == Hit::More {
                            self.source_menu((at.0.saturating_sub(1), at.1 + 1), measure);
                            return Some(vec![]);
                        }
                        n = s.view.indices(area, row).map(|i| i as u32);
                        hit
                    }
                    _ => {
                        if *kind != MouseKind::Move {
                            s.down = None;
                        }
                        return Some(vec![]);
                    }
                }
            }
            _ => return None,
        };

        Some(self.source_press(hit, n))
    }

    fn source_press(&mut self, hit: Hit, n: Option<u32>) -> Vec<Out> {
        let s = &mut self.source;
        let revision = s.revision;
        let view = &mut s.view;
        let press = match hit {
            Hit::Message | Hit::More => return vec![],
            Hit::Commit => {
                if view.too_large.is_some() && view.entries.iter().any(|e| e.is_conflicted()) {
                    self.said = Some("Settle all conflicts and Mark Resolved first".into());
                    return vec![];
                }
                if let Some(n) = view.too_large
                    && !view.can_finish
                    && (view.entries.is_empty() || view.underway.is_some())
                {
                    self.said = Some(too_many(n));
                    return vec![];
                }
                if view.message.trim().is_empty()
                    && view.underway.is_none()
                    && !view.entries.is_empty()
                {
                    view.focused = true;
                }
                Press::Commit(view.message.text().into())
            }
            Hit::Sync => Press::Sync,
            Hit::Review => {
                if view.too_large.is_some() {
                    s.beside = false;
                }
                Press::Review
            }
            Hit::Abort => Press::Abort,
            Hit::StageAll => Press::StageAll,
            Hit::UnstageAll => Press::UnstageAll,
            Hit::ToggleGraph => {
                view.graph_folded = !view.graph_folded;
                s.cancel();
                return vec![];
            }
            Hit::ToggleStashes => {
                view.stashes_folded = !view.stashes_folded;
                s.cancel();
                return vec![];
            }
            Hit::OpenCommit(i) => Press::Expand(i as u32),
            Hit::Unnameable => {
                self.said = Some(cellix_wire::review::UNNAMEABLE.into());
                return vec![];
            }
            other => {
                let Some(i) = n else {
                    return vec![];
                };
                match other {
                    Hit::Open(_) | Hit::OpenConflict(_) => Press::Open(i),
                    Hit::Stage(_) => Press::Stage(i),
                    Hit::Unstage(_) => Press::Unstage(i),
                    Hit::Discard(_) => Press::Discard(i),
                    Hit::Resolve(_) => Press::Resolve(i),
                    Hit::CommitFile(..) => Press::File(i),
                    Hit::ShowStash(_) => Press::ShowStash(i),
                    Hit::Stash(action, _) => match action {
                        StashAction::Pop => Press::Pop(i),
                        StashAction::Drop => Press::Drop(i),
                        StashAction::Apply => Press::Apply(i),
                    },
                    _ => unreachable!(),
                }
            }
        };
        self.send_source(revision, press)
    }
    fn source_menu(&mut self, at: (u16, u16), measure: &dyn Measure) {
        let item = |title, cmd| Item::new(title, LinkPick::Source(self.source.revision, cmd));
        let mut items = vec![
            item("Stash", Command::Stash),
            item("Stash, Including Untracked", Command::StashUntracked),
            item("Stash Staged", Command::StashStaged),
        ];
        if !self.source.stashes_omitted {
            items.push(item("Pop Latest Stash", Command::PopStash));
        }
        items.push(item("Show Git History", Command::ShowHistory));
        self.menu = Some(Menu::new(
            at,
            items,
            measure,
            Rect::new(0, 0, self.size.0, self.size.1),
        ));
    }
    pub(super) fn source_menu_pick(&mut self, rev: u64, cmd: Command) -> Vec<Out> {
        if rev != self.source.revision {
            self.said = Some("Source Control changed. Open the menu again.".into());
            return vec![];
        }
        let kind = match cmd {
            Command::ShowHistory => {
                self.source.view.show_graph();
                return vec![];
            }
            Command::PopStash => {
                if self.source.view.stashes.is_empty() {
                    if !self.source.stashes_omitted {
                        self.said = Some("There are no stashes".into());
                    }
                    return vec![];
                }
                return self.send_source(rev, Press::Pop(0));
            }
            Command::Stash => Keep::Tracked,
            Command::StashStaged => Keep::Staged,
            Command::StashUntracked => Keep::Untracked,
            _ => return vec![],
        };
        self.prompt = Some((
            super::go_to_line::Prompt::Stash(rev, kind),
            Default::default(),
        ));
        vec![]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Card {
    pane: usize,
    id: u64,
    revision: u64,
    start: u32,
    choice: cellix_wire::source::Choice,
    button: Rect,
    area: Rect,
    top: u32,
}

impl Panel {
    pub fn present(&mut self) {
        self.visible = self.drawn;
        self.cards.clone_from(&self.new_cards);
    }

    pub fn draw_cards(
        &mut self,
        grid: &mut Grid,
        look: Look,
        doc: &super::Doc,
        pane: (usize, &super::Pane),
        hover: Option<(u16, u16)>,
    ) {
        let (index, pane) = pane;
        let Some(id) = pane.doc else {
            return;
        };
        let (area, gutter) = pane.code_area();
        let top = pane.view().top;
        let lines = doc
            .held()
            .into_iter()
            .flat_map(|r| r.start..r.end)
            .filter_map(|line| Some((line as usize, doc.line(line)?)));
        let list = cellix_wire::source::in_lines(lines);
        if list.is_empty() {
            return;
        }
        let rows = |line: usize| {
            (area.y..area.bottom())
                .filter(|&y| {
                    pane.place_at(area.x + gutter, y)
                        .is_some_and(|(l, _)| l as usize == line)
                })
                .collect::<Vec<_>>()
        };
        let base = |line: usize| {
            doc.line(line as u32)
                .unwrap_or_default()
                .trim_start_matches('|')
                .trim()
                .to_owned()
        };
        // Window draws into a new grid. In cells the chip itself carries
        // the fill and hover colour that pixels put on a painted panel.
        grid.with_cells(look.measure.in_cells(), |grid| {
            crate::conflicts::draw(
                grid,
                crate::conflicts::Cards {
                    list: &list,
                    text: area,
                    gutter,
                    rows: &rows,
                    base: &base,
                    zoomed: false,
                },
                hover,
                look.measure,
                look.theme,
            );
        });
        for c in list {
            if let Some(&y) = rows(c.start).first() {
                for (choice, x, cells, _) in crate::conflicts::buttons(area, look.measure) {
                    self.new_cards.push(Card {
                        pane: index,
                        id,
                        revision: doc.head.revision,
                        start: c.start as u32,
                        choice,
                        button: Rect::new(x, y, cells.len() as u16, 1),
                        area,
                        top,
                    });
                }
            }
        }
    }
}

impl Window {
    fn card_press(&mut self, replica: &Replica, input: &Input) -> Option<Vec<Out>> {
        let Input::Mouse { x, y, kind, .. } = input else {
            return None;
        };
        let down = self.source.card_down.take();
        if *kind == MouseKind::Move {
            self.source.card_down = down;
            return None;
        }
        if *kind != MouseKind::Left && !(*kind == MouseKind::Up && down.is_some()) {
            return None;
        }
        let at = (*x as u16, *y as u16);
        let hit = self
            .source
            .cards
            .iter()
            .find(|c| c.button.contains(at.0, at.1))
            .copied();
        let Some(c) = hit else {
            return down.map(|_| vec![]);
        };
        if self.over().is_some()
            || self.pending() != 0
            || !self.source.new_cards.contains(&c)
            || replica
                .doc(c.id)
                .is_none_or(|d| d.head.revision != c.revision)
            || self.panes.get(c.pane).is_none_or(|p| {
                p.doc != Some(c.id) || p.code_area().0 != c.area || p.view().top != c.top
            })
        {
            return Some(vec![]);
        }
        if *kind == MouseKind::Left {
            self.source.view.focused = false;
            self.source.card_down = Some(c);
        } else if down == Some(c) {
            self.focus = c.pane;
            self.side.focused = false;
            return Some(self.act_on(
                replica,
                c.id,
                Action::Conflict {
                    start: c.start,
                    choice: c.choice,
                },
            ));
        }
        Some(vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{CellMeasure, Style};
    use cellix_wire::source::{Entry, List};
    use cellix_wire::state::{Change, Delta};

    fn rows(generation: u64, revision: u64, names: &[&str]) -> Applied {
        let entries = names
            .iter()
            .map(|name| Entry {
                path: (*name).into(),
                old: None,
                index: ' ',
                worktree: 'M',
                carried: true,
            })
            .collect();
        Applied {
            source: Some(Box::new(List {
                generation,
                revision,
                entries,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    fn panel(width: u16) -> (Window, Replica, Grid) {
        let mut r = Replica::default();
        r.minor = SINCE;
        let mut w = Window::new((width, 30), 1);
        w.show_source(&r, false);
        w.source
            .take(&rows(w.source.generation, 1, &["first.txt", "last.txt"]));
        let mut g = Grid::new(width, 30, Style::default());
        w.draw(&r, &mut g, &CellMeasure);
        w.presented();
        (w, r, g)
    }

    fn mouse(kind: MouseKind, x: u16, y: u16) -> Input {
        Input::Mouse {
            x: x as f32 + 0.5,
            y: y as f32 + 0.5,
            kind,
            steps: 1,
            mods: Default::default(),
        }
    }

    #[test]
    fn source_omitted_rows_are_explained_and_empty_pop_uses_the_frame_words() {
        let (mut w, r, mut g) = panel(88);
        assert!(w.source_menu_pick(1, Command::PopStash).is_empty());
        assert_eq!(w.said.as_deref(), Some("There are no stashes"));
        let mut a = rows(w.source.generation, 2, &["first.txt"]);
        let list = a.source.as_mut().unwrap();
        list.files_omitted = true;
        list.stashes_omitted = true;
        w.take_source(&r, &a);
        assert_eq!(w.said.as_deref(), Some("Too many files to list here"));
        assert!(w.source_menu_pick(2, Command::PopStash).is_empty());
        assert_eq!(w.said.as_deref(), Some("Too many files to list here"));
        for revision in [3, 4] {
            let list = a.source.as_mut().unwrap();
            list.revision = revision;
            list.files_omitted = false;
            list.too_large = Some(5000);
            if revision == 3 {
                list.entries[0].index = 'M';
                list.entries[0].worktree = ' ';
            } else {
                list.entries.clear();
            }
            w.take_source(&r, &a);
            assert_eq!(
                w.said.as_deref(),
                Some("Too many changes to list (5000). Add a .gitignore or use Git.")
            );
            w.draw(&r, &mut g, &CellMeasure);
            w.presented();
            let text = g.text();
            assert!(
                text.contains("Review")
                    && !text.contains("Commit All")
                    && !text.contains("No changes"),
                "{text}"
            );
            if revision == 3 {
                assert!(
                    text.contains("first.txt") && text.contains("Only staged"),
                    "{text}"
                );
            } else {
                assert!(w.source_press(Hit::Commit, None).is_empty());
            }
        }
    }

    #[test]
    fn source_limit_advice_moves_into_the_panel_on_narrow_windows() {
        for width in [80, 120] {
            let (mut w, mut r, mut g) = panel(width);
            r.shell.branch = Some("main".into());
            let mut a = rows(w.source.generation, 2, &[]);
            a.source.as_mut().unwrap().too_large = Some(4098);
            w.take_source(&r, &a);
            w.draw(&r, &mut g, &CellMeasure);
            let status = g.row_text(w.layout().status.y);
            assert!(
                status.contains("Too many changes to list (4098)."),
                "{status}"
            );
            if width == 80 {
                assert!(
                    !status.contains(". Ad") && g.text().contains("Use .gitignore or Git."),
                    "{}",
                    g.text()
                );
            } else {
                assert!(status.contains("Add a .gitignore or use Git."), "{status}");
            }
        }
    }

    #[test]
    fn source_cells_fill_the_whole_field_and_each_active_row() {
        let (mut w, r, mut g) = panel(88);
        let area = w.layout().tree.unwrap();
        let theme = w.theme.on_frame();
        for y in area.y + 2..area.y + 5 {
            for x in area.x + 2..area.right() - 2 {
                assert_eq!(g.cell(x, y).style.bg, theme.text.bg);
            }
        }
        let y = (0..30)
            .find(|&y| g.row_text(y).contains("first.txt"))
            .unwrap();
        w.source.view.entries[0].index = '?';
        w.hover = Some((area.x + 4, y));
        w.draw(&r, &mut g, &CellMeasure);
        let row = g.row_text(y);
        assert!(row.contains('↺') && row.contains('U'), "{row}");
        for x in area.x..area.right() {
            assert_eq!(g.cell(x, y).style.bg, theme.row_hover);
        }
        let view = &mut w.source.view;
        view.shown = Some("last.txt".into());
        view.draw(&mut g, area, None, (None, false), &CellMeasure, &theme);
        for x in area.x..area.right() {
            assert_eq!(g.cell(x, y + 1).style.bg, theme.row_active);
        }
    }

    #[test]
    fn source_unwrapped_lists_draw_with_the_frame_component_at_40_and_88() {
        for width in [40, 88] {
            let (w, r, g) = panel(width);
            let area = w.layout().tree.unwrap();
            let mut frame = Grid::new(width, 30, Style::default());
            assert_eq!(w.source.view.entries[0].path.to_str(), Some("first.txt"));
            w.source.view.draw(
                &mut frame,
                area,
                r.shell.branch.as_deref(),
                (None, false),
                &CellMeasure,
                &w.theme.on_frame(),
            );
            assert!(g.text().contains("first.txt"), "{}", g.text());
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    assert_eq!(frame.cell(x, y).symbol, g.cell(x, y).symbol, "{x},{y}");
                }
            }
        }
    }

    #[test]
    fn source_a_press_before_presentation_or_across_a_scroll_or_resize_cannot_stage() {
        let (mut w, mut r, mut grid) = panel(88);
        let y = (0..30)
            .find(|&y| grid.row_text(y).contains("first.txt"))
            .unwrap();
        let x = w.layout().tree.unwrap().right() - crate::source::STAGE_FROM_RIGHT;
        let act = |w: &mut Window, r: &mut Replica, kind| {
            let out = w.input(r, &mouse(kind, x, y), &CellMeasure);
            assert!(!out.iter().any(|o|matches!(o,Out::Send(cellix_wire::ClientMsg::Act(a)) if matches!(a.action,Action::Source(_)))));
        };
        w.source
            .take(&rows(w.source.generation, 2, &["new.txt", "last.txt"]));
        w.draw(&r, &mut grid, &CellMeasure);
        act(&mut w, &mut r, MouseKind::Left);
        w.presented();
        act(&mut w, &mut r, MouseKind::Up);
        act(&mut w, &mut r, MouseKind::Left);
        act(&mut w, &mut r, MouseKind::ScrollDown);
        act(&mut w, &mut r, MouseKind::ScrollUp);
        w.draw(&r, &mut grid, &CellMeasure);
        w.presented();
        act(&mut w, &mut r, MouseKind::Up);
        act(&mut w, &mut r, MouseKind::Left);
        w.resize(&mut r, (87, 30));
        w.resize(&mut r, (88, 30));
        w.draw(&r, &mut grid, &CellMeasure);
        w.presented();
        act(&mut w, &mut r, MouseKind::Up);
        act(&mut w, &mut r, MouseKind::Left);
        let out = w.input(&mut r, &mouse(MouseKind::Up, x, y), &CellMeasure);
        assert!(out.iter().any(|o|matches!(o,Out::Send(cellix_wire::ClientMsg::Act(a)) if a.revision==2 && a.action==Action::Source(Press::Stage(0)))));
    }

    #[test]
    fn source_history_stops_when_the_last_row_is_visible() {
        let (mut w, r, mut g) = panel(88);
        let mut a = rows(w.source.generation, 2, &["first.txt", "last.txt"]);
        let commits = &mut a.source.as_mut().unwrap().commits;
        commits.push(cellix_wire::review::Commit {
            summary: "First".into(),
            ..Default::default()
        });
        w.take_source(&r, &a);
        w.source.view.show_graph();
        assert_eq!(w.source.view.offset(), 0);
        w.draw(&r, &mut g, &CellMeasure);
        assert!(g.text().contains("first.txt") && g.text().contains("First"));
        let mut a = rows(w.source.generation, 3, &["first.txt", "last.txt"]);
        // The graph heading and its rows fill exactly the space below
        // eight pinned rows.
        let count = usize::from(w.layout().tree.unwrap().h) - 9;
        a.source.as_mut().unwrap().commits = vec![cellix_wire::review::Commit::default(); count];
        w.take_source(&r, &a);
        w.source.view.show_graph();
        let top = w.source.view.offset();
        assert_eq!(top, 4);
        w.source.view.scroll_by(100);
        assert_eq!(w.source.view.offset(), top);
        w.source.take(&rows(w.source.generation, 4, &["first.txt"]));
        assert_eq!(w.source.view.offset(), 0);
    }

    #[test]
    fn source_late_lists_never_fill_a_newer_revision_or_move_the_scroll_anchor() {
        let (mut w, mut r, mut g) = panel(88);
        w.source.view.scroll_by(2);
        assert_eq!(w.source.view.offset(), 0, "the list fits");
        w.resize(&mut r, (88, 10));
        let mut short = Grid::new(88, 10, Style::default());
        w.draw(&r, &mut short, &CellMeasure);
        let s = &mut w.source;
        s.view.scroll_by(2);
        assert_eq!(s.view.offset(), 2);
        s.take(&rows(
            s.generation,
            3,
            &["added", "first.txt", "last.txt", "later"],
        ));
        assert_eq!(s.view.offset(), 3);
        s.take(&rows(s.generation, 2, &["stale"]));
        s.take(&rows(s.generation + 1, 4, &["wrong watch"]));
        assert_eq!(s.view.entries.len(), 4);
        assert_eq!(s.view.entries[2].path.to_str(), Some("last.txt"));
        s.take(&rows(
            s.generation,
            4,
            &["added", "first.txt", "last.txt", "later", "tail"],
        ));
        assert_eq!(s.view.offset(), 3);
        w.resize(&mut r, (88, 30));
        w.draw(&r, &mut g, &CellMeasure);
        assert_eq!(w.source.view.offset(), 0);
        assert!(g.text().contains("added"));
    }

    #[test]
    fn source_only_a_confirmed_commit_of_the_same_draft_clears_the_field() {
        let (mut w, r, _) = panel(88);
        w.source.view.message = "first".into();
        w.send_source(1, Press::Commit("first".into()));
        let sent = w.serial;
        assert!(w.send_source(1, Press::Commit("first".into())).is_empty());
        w.source.view.message = "next".into();
        w.take_source(
            &r,
            &Applied {
                committed: Some(sent),
                ..Default::default()
            },
        );
        assert_eq!(w.source_message().0, "next");
        w.send_source(1, Press::Commit("next".into()));
        w.take_source(
            &r,
            &Applied {
                committed: Some(sent),
                ..Default::default()
            },
        );
        assert_eq!(w.source_message().0, "next");
        w.take_source(
            &r,
            &Applied {
                committed: Some(w.serial),
                ..Default::default()
            },
        );
        assert!(w.source_message().0.is_empty());
    }

    #[test]
    fn source_copy_uses_only_the_local_message_after_list_eviction() {
        let (mut w, mut r, _) = panel(88);
        w.source.view.focused = true;
        w.source.view.message = "one\ntwo".into();
        w.source.view.message.select(0, 7);
        w.source.take(&Applied {
            snapshot: true,
            ..Default::default()
        });
        let key = Input::Key {
            key: Key::Char('c'),
            mods: cellix_wire::Mods {
                ctrl: true,
                ..Default::default()
            },
            repeat: false,
        };
        let out = w.input(&mut r, &key, &CellMeasure);
        assert!(
            out.iter()
                .any(|o| matches!(o,Out::Clipboard(t) if t=="one\ntwo"))
        );
        assert!(!out.iter().any(|o|matches!(o,Out::Send(cellix_wire::ClientMsg::Act(a)) if matches!(a.action,Action::Source(_)))));
    }

    #[test]
    fn source_large_merge_only_enables_finish_for_a_complete_index() {
        use cellix_wire::source::{Operation, Underway};
        let (mut w, r, mut g) = panel(120);
        for can_finish in [false, true] {
            let mut a = rows(w.source.generation, if can_finish { 3 } else { 2 }, &[]);
            let list = a.source.as_mut().unwrap();
            list.too_large = Some(5000);
            list.underway = Some(Underway {
                operation: Operation::Merge,
                incoming: "feature".into(),
            });
            list.can_finish = can_finish;
            assert!(list.cost().is_some());
            w.take_source(&r, &a);
            w.draw(&r, &mut g, &CellMeasure);
            w.presented();
            let text = g.text();
            assert!(
                text.contains("[Abort]") && text.contains("[Commit Merge]"),
                "{text}"
            );
            assert_eq!(
                w.source_press(Hit::Commit, None).len(),
                usize::from(can_finish)
            );
        }
    }

    #[test]
    fn source_large_staged_merge_explains_the_count_and_offers_review_and_commit() {
        use cellix_wire::source::{Operation, Underway};
        let (mut w, r, mut g) = panel(120);
        let mut a = rows(w.source.generation, 2, &[]);
        let list = a.source.as_mut().unwrap();
        list.underway = Some(Underway {
            operation: Operation::Merge,
            incoming: "feature".into(),
        });
        list.too_large = Some(5211);
        list.staged_omitted = Some(5210);
        assert!(list.cost().is_none());
        list.can_finish = true;
        assert!(list.cost().is_some());
        w.take_source(&r, &a);
        w.draw(&r, &mut g, &CellMeasure);
        w.presented();
        let text = g.text();
        for word in [
            "5,210 files staged,",
            "too many to list.",
            "Review shows them.",
            "[Review]",
            "[Commit Merge]",
        ] {
            assert!(text.contains(word), "{word}: {text}");
        }
        assert_eq!(w.source_press(Hit::Commit, None).len(), 1);
    }

    #[test]
    fn source_malformed_or_oversized_lists_refuse_the_whole_batch() {
        let mut r = Replica::default();
        for list in [
            List::default(),
            List {
                generation: 1,
                revision: 1,
                busy: Some("x".repeat(cellix_wire::source::MOST_BYTES)),
                ..List::default()
            },
        ] {
            let delta = Delta {
                epoch: r.epoch,
                base: r.seq,
                seq: 1,
                through: 3,
                changes: vec![Change::TodosDoing(9), Change::Source(Box::new(list))],
            };
            assert!(r.delta(delta).is_err());
            assert_eq!(r.seq, 0);
            assert_eq!(r.todos_doing, None);
        }
    }
}
