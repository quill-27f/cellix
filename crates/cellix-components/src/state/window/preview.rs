//! A PDF in a file pane or an image in the side pane. Layout, scrolling, zoom and selection are the
//! window's. Only the visible page numbers and picture width are watched.
use super::{Out, Replica, Window, merged, side::Panel};
use crate::preview::{CaretMove, Hit, Picked, Preview, SIDEWAYS};
use crate::state::replica::Applied;
use cellix_render::{Grid, Rect};
use cellix_wire::{
    ClientMsg, Input, Key, Mods, MouseKind,
    preview::{Kind, MOST_VISIBLE, Mark, State},
    state::{Lines, ObjectId},
};
use std::{collections::BTreeMap, rc::Rc};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
struct Place(Option<usize>, ObjectId);

#[derive(Default, Debug)]
pub(super) struct Readers {
    open: BTreeMap<Place, Reader>,
    image: Option<ObjectId>,
    /// The pane can change behind the picture still on the screen.
    tab: Vec<(Rect, super::Hit)>,
    watches: BTreeMap<ObjectId, Wanted>,
    drag: Option<(Place, u64, Drag)>,
    /// Where the press it follows began: a click picks nothing.
    pressed: (f32, u16),
    /// A click on a page of a PDF, which goes to the source of what's there.
    clicked: Option<(ObjectId, cellix_wire::synctex::Press)>,
    /// A comment's place to go to once the page's marks are here.
    pub(super) seek: Option<(ObjectId, Seek)>,
    pub cell: Option<(u32, u32)>,
}

#[derive(Debug, PartialEq, Eq, Default)]
struct Wanted {
    revision: u64,
    ranges: Vec<Lines>,
    width: u16,
}

#[derive(Debug, Clone)]
pub(super) enum Seek {
    /// A comment's, by its number and the page it says it's on.
    Thread(u32, usize),
    /// A page, counting from one.
    Page(usize),
    /// A place on a page, counting from zero, in points from its top.
    Point(usize, f32),
    /// The one just made: the last, once the marks aren't these.
    New(Option<Rc<[Mark]>>),
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    /// A region being marked, from where it began.
    Region(usize, f32, f32),
    Bar(Hit),
    Words(usize, f32, f32),
    Pan(f32, f32),
}

#[derive(Debug)]
struct Reader {
    sheet: Preview,
    revision: u64,
    held: BTreeMap<usize, Option<u64>>,
    area: Rect,
    cells: bool,
    position: Option<(usize, f32)>,
    drawn: Option<Picture>,
    presented: Option<Picture>,
    marks: Option<Rc<[Mark]>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Picture {
    revision: u64,
    area: Rect,
    top: f32,
    left: f32,
    width: u32,
}

impl Reader {
    fn new(name: String, kind: Kind) -> Self {
        let mut sheet = Preview::new(name, kind == Kind::Image);
        sheet.read_only = true;
        Self {
            sheet,
            revision: 0,
            held: BTreeMap::new(),
            area: Rect::new(0, 0, 0, 0),
            cells: true,
            position: None,
            drawn: None,
            presented: None,
            marks: None,
        }
    }

    fn picture(&self) -> Picture {
        Picture {
            revision: self.revision,
            area: self.area,
            top: self.sheet.top,
            left: self.sheet.left,
            width: self.sheet.pixel_width(),
        }
    }

    fn save_position(&mut self) {
        if self.position.is_none() && self.sheet.has_sizes() {
            self.position = Some(self.sheet.position(self.cells));
        }
    }

    fn suspend(&mut self) {
        self.save_position();
        self.sheet.release();
        self.held.clear();
        self.revision = 0;
        self.drawn = None;
        self.presented = None;
    }

    fn fit(&mut self, area: Rect, cell: Option<(u32, u32)>) {
        if self.area == area
            && self.cells == cell.is_none()
            && cell.is_none_or(|c| self.sheet.viewport().1 == c)
        {
            return;
        }
        self.save_position();
        self.area = area;
        self.cells = cell.is_none();
        self.sheet
            .set_viewport(area.w, area.h.saturating_sub(1), cell.unwrap_or((1, 2)));
    }

    fn sync(&mut self, replica: &Replica, id: ObjectId, kind: Kind, want: &mut Wanted) {
        if kind == Kind::Unknown {
            self.sheet.error = Some("Update Cellix to see this preview.".into());
            return;
        }
        let Some(book) = replica.preview(id) else {
            want.ranges.push(Lines::new(0, 1));
            return;
        };
        let head = &book.head;
        want.revision = head.revision;
        if self.revision != head.revision {
            self.suspend();
            self.revision = head.revision;
            match head.of.state {
                State::Ready => self.sheet.set_sizes(head.of.sizes.clone()),
                State::Reading => {}
                State::Missing => self.sheet.error = Some("The file is no longer here.".into()),
                State::Failed => self.sheet.error = Some(head.of.detail.clone()),
                State::Unknown => {
                    self.sheet.error = Some("Update Cellix to see this preview.".into())
                }
            }
        }
        if head.of.state != State::Ready {
            want.ranges.push(Lines::new(0, 1));
            return;
        }
        if let Some(position) = self.position.take() {
            self.sheet.restore_position(position, self.cells);
        }
        if let Some(marks) = replica.preview_marks(id)
            && self.marks.as_ref().is_none_or(|m| !Rc::ptr_eq(m, marks))
        {
            let anchor = |m: &Mark| cellix_core::pdf::Anchor {
                id: m.id.clone(),
                page: m.page as usize,
                bounds: m.bounds,
                quote: m.quote.clone(),
                comment: m.comment.clone(),
                at: 0,
                thread: m.thread,
                uncertain: false,
            };
            self.sheet.set_anchors(marks.iter().map(anchor).collect());
            self.marks = Some(marks.clone());
        }
        if self.cells {
            let at = self.sheet.page_shown(true) as u32;
            want.ranges.push(Lines::new(at, at + 1));
        } else {
            let width = self.sheet.pixel_width().clamp(1, u32::from(u16::MAX)) as u16;
            want.width = want.width.max(width);
            for (index, visible) in self.sheet.nearby() {
                if visible {
                    let i = index as u32;
                    want.ranges.push(Lines::new(i, i + 1));
                }
            }
        }
        for index in book.rows.held() {
            let Some((_, row)) = book.rows.row(index) else {
                continue;
            };
            let i = index as usize;
            if row.detail.is_empty() {
                self.sheet.notes.remove(&i);
            } else {
                self.sheet.notes.insert(i, row.detail.clone());
            }
            if !self.held.contains_key(&i) {
                let words = row
                    .words
                    .iter()
                    .map(|w| cellix_core::pdf::Word {
                        text: w.text.clone(),
                        bounds: w.bounds,
                    })
                    .collect();
                self.sheet.set_words(i, words);
            }
            if self.held.insert(i, row.bitmap) != Some(row.bitmap) {
                self.sheet.reference(i, row.bitmap);
            }
        }
    }

    fn keep(&mut self, ranges: &[Lines]) {
        self.held.retain(|&i, _| {
            let keep = ranges.iter().any(|r| r.contains(i as u32));
            if !keep {
                self.sheet.forget_page(i);
            }
            keep
        });
    }
}

impl Window {
    pub(super) fn watch_previews(&mut self, replica: &mut Replica) -> Vec<Out> {
        if self.readers.open.is_empty()
            && self.readers.image.is_none()
            && !replica.shell.tabs.iter().any(|tab| tab.preview.is_some())
        {
            return vec![];
        }
        let mut next = BTreeMap::<ObjectId, Wanted>::new();
        let mut visible = Vec::new();
        if self.over().is_none() {
            let layout = self.layout();
            for (i, pane) in self.panes.iter().enumerate() {
                let Some(id) = pane.doc else { continue };
                let Some(tab) = replica.shell.tabs.iter().find(|t| t.id == id) else {
                    continue;
                };
                let Some(kind) = tab.preview else { continue };
                let Some(&area) = layout.panes.get(i) else {
                    continue;
                };
                if area.w == 0 || area.h == 0 {
                    continue;
                }
                let place = Place(Some(i), id);
                visible.push(place);
                let reader = self
                    .readers
                    .open
                    .entry(place)
                    .or_insert_with(|| Reader::new(tab.label.clone(), kind));
                reader.fit(area, self.readers.cell);
                reader.sync(replica, id, kind, next.entry(id).or_default());
                if let Some((doc, seek)) = &self.readers.seek
                    && *doc == id
                    && reader.seek(seek)
                {
                    // One just written is the one in hand in the Comments pane, as on frames.
                    if matches!(seek, Seek::New(_)) {
                        let new = reader.marks.as_ref().and_then(|marks| marks.last());
                        self.comments.lit = new.and_then(|mark| mark.thread);
                    }
                    self.readers.seek = None;
                }
            }
        }
        if let Some(side) = replica.shell.preview.as_ref()
            && self.visible_image() == Some(side.id)
            && let Some(area) = self.layout().side.map(|s| s.screen())
            && area.w > 0
            && area.h > 0
        {
            let place = Place(None, side.id);
            visible.push(place);
            let reader = self
                .readers
                .open
                .entry(place)
                .or_insert_with(|| Reader::new(side.label.clone(), side.kind));
            reader.fit(area, self.readers.cell);
            reader.sync(
                replica,
                side.id,
                side.kind,
                next.entry(side.id).or_default(),
            );
            if let Some((doc, seek @ Seek::Point(..))) = &self.readers.seek
                && *doc == side.id
                && reader.seek(seek)
            {
                self.readers.seek = None;
            }
        }
        self.readers.open.retain(|place, reader| {
            let keep = match place.0 {
                Some(i) => {
                    i < self.panes.len()
                        && replica
                            .shell
                            .tabs
                            .iter()
                            .any(|t| t.id == place.1 && t.preview.is_some())
                }
                None => self.readers.image == Some(place.1),
            };
            if !keep {
                return false;
            }
            if !visible.contains(place) && reader.revision != 0 {
                reader.suspend();
            }
            true
        });
        if self.readers.drag.is_some_and(|(p, rev, _)| {
            !visible.contains(&p) || self.readers.open.get(&p).is_none_or(|s| s.revision != rev)
        }) {
            self.readers.drag = None;
        }
        let mut out = vec![];
        next.retain(|_, watch| !watch.ranges.is_empty());
        // Release hidden documents before adding their replacements.
        for &id in self.readers.watches.keys() {
            if !next.contains_key(&id) {
                out.push(Out::Send(ClientMsg::Watch(replica.watch_preview(
                    id,
                    vec![],
                    0,
                ))));
            }
        }
        let mut slots = MOST_VISIBLE;
        // A watch that grows may need slots another is releasing.
        let mut smaller = Vec::new();
        let mut larger = Vec::new();
        for (&id, watch) in &mut next {
            let mut ranges = merged(std::mem::take(&mut watch.ranges));
            ranges.retain_mut(|r| {
                let len = slots.min(r.len() as usize);
                slots -= len;
                r.end = r.start + len as u32;
                len > 0
            });
            watch.ranges = ranges;
            for (place, reader) in &mut self.readers.open {
                if place.1 == id {
                    reader.keep(&watch.ranges);
                }
            }
            if self.readers.watches.get(&id) != Some(watch) {
                let count = |w: &Wanted| w.ranges.iter().map(|r| r.len()).sum::<u32>();
                let list = if self
                    .readers
                    .watches
                    .get(&id)
                    .is_some_and(|old| count(old) > count(watch))
                {
                    &mut smaller
                } else {
                    &mut larger
                };
                list.push(Out::Send(ClientMsg::Watch(replica.watch_preview(
                    id,
                    watch.ranges.clone(),
                    watch.width,
                ))));
            }
        }
        out.extend(smaller);
        out.extend(larger);
        self.readers.watches = next;
        out
    }

    pub(super) fn draw_preview_at(
        &mut self,
        index: Option<usize>,
        id: ObjectId,
        grid: &mut Grid,
        area: Rect,
    ) -> bool {
        let Some(reader) = self.readers.open.get_mut(&Place(index, id)) else {
            return false;
        };
        reader.drawn = Some(reader.picture());
        reader.sheet.draw(grid, area, reader.cells, &self.theme);
        true
    }
}

impl Readers {
    pub fn present(&mut self, hits: &[(Rect, super::Hit)]) {
        self.tab.clear();
        if self.image.is_some() {
            self.tab.extend(hits.iter().copied().filter(|(_, hit)| {
                matches!(hit, super::Hit::Preview(_) | super::Hit::PreviewClose(_))
            }));
        }
        for reader in self.open.values_mut() {
            reader.presented = reader.drawn.take();
        }
    }
}

impl Window {
    /// Asks for the source of the place on a PDF a click was on.
    fn clicked_page(&mut self, replica: &Replica) -> Vec<Out> {
        let clicked = self.readers.clicked.take();
        let Some((id, at)) = clicked.filter(|_| replica.minor >= cellix_wire::synctex::SINCE)
        else {
            return Vec::new();
        };
        self.act_on(replica, id, cellix_wire::state::Action::Synctex(at))
    }

    /// Brings the PDF a line of a paper is in to the front, at that line.
    pub(super) fn take_synctex(&mut self, replica: &Replica, applied: &Applied) {
        let Some(shown) = &applied.synctex else {
            return;
        };
        if !self.open_image(replica, shown.id) {
            self.pick(Some(shown.id));
        }
        self.readers.seek = Some((shown.id, Seek::Point(shown.page as usize, shown.y)));
    }

    pub(super) fn take_image(&mut self, replica: &Replica) {
        let next = replica.shell.preview.as_ref().map(|side| side.id);
        if self.readers.image == next {
            return;
        }
        if let Some(old) = self.readers.image {
            self.side
                .close(Panel::Preview(old), &replica.shell.programs);
        }
        self.readers.image = next;
        if let Some(id) = next {
            self.open_image(replica, id);
        }
    }

    pub(super) fn open_image(&mut self, replica: &Replica, id: ObjectId) -> bool {
        if replica
            .shell
            .preview
            .as_ref()
            .is_none_or(|side| side.id != id)
        {
            return false;
        }
        self.show_panel(Panel::Preview(id));
        true
    }

    pub(super) fn visible_image(&self) -> Option<ObjectId> {
        self.readers
            .image
            .filter(|&id| self.side.shows(Panel::Preview(id)))
    }

    pub(super) fn image_input(&mut self, replica: &mut Replica, input: &Input) -> Option<Vec<Out>> {
        let id = self.readers.image?;
        if let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        {
            let point = (*x as u16, *y as u16);
            let now = self.hit(point.0, point.1);
            let shown = self
                .readers
                .tab
                .iter()
                .find(|(area, _)| area.contains(point.0, point.1))
                .map(|(_, hit)| *hit);
            if (shown.is_some()
                || matches!(
                    now,
                    Some(super::Hit::Preview(_) | super::Hit::PreviewClose(_))
                ))
                && shown != now
            {
                self.said = Some("The preview changed. Press again.".into());
                return Some(vec![]);
            }
            match now {
                Some(super::Hit::Preview(shown)) if shown == id => {
                    self.open_image(replica, id);
                    return Some(vec![]);
                }
                Some(super::Hit::PreviewClose(shown)) if shown == id => {
                    return Some(self.act_on(replica, id, cellix_wire::state::Action::Close));
                }
                _ => {}
            }
        }
        if self.visible_image() != Some(id) {
            return None;
        }
        let place = Place(None, id);
        match input {
            Input::Mouse { kind, x, y, .. } => {
                if matches!(kind, MouseKind::Up | MouseKind::Drag) {
                    if !self.readers.drag.is_some_and(|(p, _, _)| p == place) {
                        return None;
                    }
                } else if !self.layout().side?.screen().contains(*x as u16, *y as u16) {
                    return None;
                }
                (self.preview_input(replica, input)).then(|| self.clicked_page(replica))
            }
            Input::Key { key, mods, .. } if self.side.focused => {
                if *key == Key::Esc {
                    self.side.focused = false;
                } else if !mods.ctrl
                    && !mods.cmd
                    && !mods.alt
                    && matches!(
                        key,
                        Key::Up | Key::Down | Key::Left | Key::Right | Key::Home | Key::End
                    )
                    && let Some(reader) = self.readers.open.get_mut(&place)
                {
                    reader.key(*key, *mods, replica, id, &mut self.said);
                } else {
                    return None;
                }
                Some(vec![])
            }
            _ => None,
        }
    }

    pub(super) fn preview_tab(&self, id: ObjectId) -> bool {
        self.readers.open.contains_key(&Place(Some(self.focus), id))
    }

    pub(super) fn preview_prompt(&self) -> Option<&'static str> {
        self.focused_preview().map(|_| "Go to page")
    }

    pub(super) fn go_to_page(&mut self, typed: &str) -> bool {
        let Some(place) = self.focused_preview() else {
            return false;
        };
        if let Some(reader) = self.readers.open.get_mut(&place) {
            reader.sheet.jump_to_page(typed);
        }
        true
    }

    pub(super) fn preview_status(&self) -> Option<String> {
        let id = self.file().filter(|id| self.preview_tab(*id))?;
        let reader = self.readers.open.get(&Place(Some(self.focus), id))?;
        let sheet = &reader.sheet;
        sheet.has_sizes().then(|| {
            format!(
                "PDF   Page {} of {}",
                sheet.page_shown(reader.cells) + 1,
                sheet.page_count()
            )
        })
    }

    /// What's picked on the PDF in front, its document and the revision it was drawn at.
    pub(super) fn pdf_picked(&self) -> Option<(ObjectId, u64, Picked)> {
        let place = self.focused_preview()?;
        let reader = self.readers.open.get(&place)?;
        Some((place.1, reader.revision, reader.picked()?.clone()))
    }

    /// The page in view of the PDF in front, whole, for a comment made without a mouse.
    pub(super) fn pdf_page(&self) -> Option<(ObjectId, u64, Picked)> {
        let id = self.file().filter(|id| self.preview_tab(*id))?;
        let reader = self.readers.open.get(&Place(Some(self.focus), id))?;
        let picked = Picked {
            page: reader.sheet.page_shown(reader.cells) + 1,
            bounds: [0.0, 0.0, 1.0, 1.0],
            ..Picked::default()
        };
        reader
            .sheet
            .has_sizes()
            .then_some((id, reader.revision, picked))
    }

    /// Lets go of what's picked, a comment taking its place.
    pub(super) fn drop_pdf_pick(&mut self) {
        if let Some(place) = self.focused_preview()
            && let Some(reader) = self.readers.open.get_mut(&place)
        {
            reader.sheet.cancel_keys();
        }
    }

    pub(super) fn pdf_pick_bar(
        &self,
        layout: &crate::selection::Layout<'_>,
        labels: crate::selection::Labels,
    ) -> Option<crate::selection::Bar> {
        let reader = self.readers.open.get(&self.focused_preview()?)?;
        reader
            .sheet
            .pick_bar(reader.picked()?, reader.area, layout, labels)
    }

    /// Goes to the next or previous comment's place on the PDF in front, and says it.
    pub(super) fn step_mark(&mut self, forward: bool) {
        let id = self.file().filter(|id| self.preview_tab(*id));
        let Some(reader) =
            id.and_then(|id| self.readers.open.get_mut(&Place(Some(self.focus), id)))
        else {
            self.said = Some("There's no PDF in front".into());
            return;
        };
        let cells = reader.cells;
        let said = reader.sheet.step_anchor(forward, cells);
        self.said = Some(said.unwrap_or_else(|| "No comments on this PDF yet".into()));
    }

    fn focused_preview(&self) -> Option<Place> {
        let id = self.file()?;
        (self.preview_tab(id) && !self.side.focused).then_some(Place(Some(self.focus), id))
    }

    pub(super) fn preview_command(
        &mut self,
        replica: &Replica,
        command: cellix_input::Command,
    ) -> Option<Vec<Out>> {
        use cellix_input::Command;
        let place = self.focused_preview()?;
        let r = self.readers.open.get(&place)?;
        match command {
            Command::Copy => {
                if r.sheet.caret.is_some() && r.sheet.caret_anchor.is_none() {
                    return Some(vec![]);
                }
                let mut quote = vec![];
                for picked in r.sheet.selected() {
                    let Some(page) = replica
                        .preview(place.1)
                        .filter(|book| book.head.revision == r.revision)
                        .and_then(|book| book.rows.row((picked.page - 1) as u32))
                    else {
                        self.said = Some(
                            "The selected pages aren't here. Select the text again to copy it."
                                .into(),
                        );
                        return Some(vec![]);
                    };
                    if page.1.words.is_empty() && !page.1.detail.is_empty() {
                        self.said = Some(page.1.detail.clone());
                        return Some(vec![]);
                    }
                    quote.push(picked.quote.as_str());
                }
                if !quote.is_empty() {
                    return Some(vec![Out::Clipboard(quote.join("\n"))]);
                }
                self.said = Some("Select words on the page to copy.".into());
            }
            Command::Save | Command::Cut | Command::Undo | Command::Redo | Command::Complete => {
                self.said = Some("A PDF is read-only, and is never written".into());
            }
            _ => return None,
        }
        Some(vec![])
    }

    fn preview_copy_hint(&self) -> String {
        self.bindings
            .hint(cellix_input::Command::Copy, "Ctrl+C", false)
            .map_or_else(
                || "Text selected.".into(),
                |key| format!("Text selected. Copy it with {key}."),
            )
    }

    /// Only the sheet actually presented takes the press. The server
    /// might already have replaced the paper while the client drew it.
    pub(super) fn preview_input(&mut self, replica: &Replica, input: &Input) -> bool {
        // Whoever moves the page themselves isn't taken back to a comment still looked for.
        if matches!(self.readers.seek, Some((_, Seek::Thread(..)))) {
            self.readers.seek = None;
        }
        match input {
            Input::Key { key, mods, .. } => {
                let Some(place) = self.focused_preview() else {
                    return false;
                };
                if marks_region(*key, *mods) {
                    let r = self.readers.open.get_mut(&place).unwrap();
                    let page = r.sheet.page_shown(r.cells);
                    if r.sheet.start_region(page) {
                        self.said = Some(format!(
                            "Marking a region on page {}: arrows move it, Shift+arrows resize, Enter marks it, Esc cancels",
                            page + 1
                        ));
                    }
                    return true;
                }
                if mods.cmd || mods.ctrl || mods.alt || matches!(key, Key::F(_)) {
                    return false;
                }
                let r = self.readers.open.get_mut(&place).unwrap();
                r.key(*key, *mods, replica, place.1, &mut self.said);
                if r.sheet.caret_anchor.is_some() && !r.cells {
                    self.said = Some(self.preview_copy_hint());
                }
                true
            }
            Input::Text(_) => self.focused_preview().is_some(),
            Input::Mouse {
                kind,
                x,
                y,
                steps,
                mods,
            } => {
                if *kind == MouseKind::Move {
                    return false;
                }
                let (x, y) = (*x, *y as u16);
                if matches!(kind, MouseKind::Up | MouseKind::Drag) {
                    let Some((place, revision, drag)) = self.readers.drag else {
                        return false;
                    };
                    if *kind == MouseKind::Up {
                        self.readers.drag = None;
                    }
                    if let Some(reader) = self
                        .readers
                        .open
                        .get_mut(&place)
                        .filter(|r| r.revision == revision)
                    {
                        let (from, row) = self.readers.pressed;
                        let still = (x - from).abs() < 0.5 && y == row;
                        if *kind == MouseKind::Up
                            && still
                            && matches!(drag, Drag::Words(..) | Drag::Pan(..))
                            && !reader.sheet.is_image()
                            && let Some(Hit::Page(page, x, y)) =
                                reader.sheet.hit(reader.area, x as u16, y)
                        {
                            let page = page as u32;
                            let at = cellix_wire::synctex::Press::At { page, x, y };
                            self.readers.clicked = Some((place.1, at));
                        }
                        if matches!(drag, Drag::Words(..) | Drag::Region(..)) && still {
                            if *kind == MouseKind::Up {
                                reader.sheet.marking = None;
                            }
                            return true;
                        }
                        reader.drag(drag, x, y, &mut self.said);
                        if *kind == MouseKind::Up && matches!(drag, Drag::Region(..)) {
                            reader.sheet.highlight = reader.sheet.confirm_region();
                        }
                        if *kind == MouseKind::Up
                            && matches!(drag, Drag::Words(..))
                            && reader.sheet.highlight.is_some()
                        {
                            self.said = Some(self.preview_copy_hint());
                        }
                    }
                    return true;
                }
                let layout = self.layout();
                let place = if let Some(id) = self.visible_image()
                    && layout
                        .side
                        .is_some_and(|s| s.screen().contains(x as u16, y))
                {
                    Place(None, id)
                } else if self.over().is_none()
                    && let Some(i) = layout.panes.iter().position(|p| p.contains(x as u16, y))
                    && let Some(id) = self.panes[i].doc
                {
                    Place(Some(i), id)
                } else {
                    return false;
                };
                let Some(reader) = self.readers.open.get_mut(&place) else {
                    return false;
                };
                let sheet = &mut reader.sheet;
                match kind {
                    MouseKind::ScrollUp
                    | MouseKind::ScrollDown
                    | MouseKind::ScrollLeft
                    | MouseKind::ScrollRight => {
                        let by = f32::from((*steps).max(1))
                            * if matches!(kind, MouseKind::ScrollUp | MouseKind::ScrollLeft) {
                                -1.
                            } else {
                                1.
                            };
                        if reader.cells {
                            sheet.scroll_text((3. * by) as isize);
                        } else if mods.shift
                            || matches!(kind, MouseKind::ScrollLeft | MouseKind::ScrollRight)
                        {
                            sheet.pan(SIDEWAYS * by, 0.);
                        } else {
                            sheet.pan(0., 3. * by);
                        }
                    }
                    MouseKind::Left => {
                        if let Some(i) = place.0 {
                            self.focus = i;
                            self.side.focused = false;
                        } else {
                            self.side.focused = true;
                        }
                        self.readers.drag = None;
                        if reader.presented != Some(reader.picture()) {
                            self.said = Some("The preview changed. Press again.".into());
                            return true;
                        }
                        self.readers.pressed = (x, y);
                        if let Some(drag) = reader.press(x, y, mods.alt) {
                            self.readers.drag = Some((place, reader.revision, drag));
                        }
                    }
                    _ => {}
                }
                true
            }
        }
    }
}

/// Alt+R, which marks a region on a page by keys.
fn marks_region(key: Key, mods: Mods) -> bool {
    mods.alt && !mods.cmd && !mods.ctrl && !mods.shift && key == Key::Char('r')
}

impl Reader {
    /// Goes to a comment's place, once it's known where that is.
    fn seek(&mut self, seek: &Seek) -> bool {
        if let Seek::Page(page) = seek {
            if self.sheet.has_sizes() {
                self.sheet.show_page(*page);
            }
            return self.sheet.has_sizes();
        }
        if let Seek::Point(page, y) = seek {
            if self.sheet.has_sizes() {
                self.sheet.show_point(*page, *y);
            }
            return self.sheet.has_sizes();
        }
        let Some(marks) = self.marks.clone().filter(|_| self.sheet.has_sizes()) else {
            // None are sent of a PDF that has none: its page is all there is to go to.
            if let Seek::Thread(_, page) = seek
                && self.sheet.has_sizes()
            {
                self.sheet.show_page(*page);
            }
            return false;
        };
        let found = match seek {
            Seek::Thread(id, page) => {
                let found = self.sheet.anchor_for_thread(*id);
                if found.is_none() {
                    self.sheet.show_page(*page);
                    return true;
                }
                found
            }
            Seek::Page(_) | Seek::Point(..) => return true,
            Seek::New(before) => {
                if before.as_ref().is_some_and(|b| Rc::ptr_eq(b, &marks)) {
                    return false;
                }
                self.sheet.anchors().last().cloned()
            }
        };
        if let Some(anchor) = found {
            self.sheet.show_anchor(&anchor);
        }
        true
    }

    /// What's picked on one page, for the buttons beside it; a caret on a word picks nothing.
    fn picked(&self) -> Option<&Picked> {
        let sheet = &self.sheet;
        let bare = sheet.caret.is_some() && sheet.caret_anchor.is_none();
        if self.revision == 0 || bare || sheet.region_keys || sheet.marking.is_some() {
            return None;
        }
        let mut picked = sheet.selected();
        picked.next().filter(|_| picked.next().is_none())
    }

    fn press(&mut self, x: f32, y: u16, region: bool) -> Option<Drag> {
        let sheet = &mut self.sheet;
        sheet.cancel_keys();
        if self.cells || self.revision == 0 || sheet.error.is_some() {
            return None;
        }
        match sheet.hit(self.area, x as u16, y) {
            Some(control @ (Hit::ZoomOut | Hit::ZoomIn | Hit::Fit)) => {
                sheet.zoom(control);
                sheet.pan(0., 0.);
                None
            }
            Some(bar @ (Hit::Sideways | Hit::Upright)) => {
                sheet.follow_bar(bar, self.area, x, y);
                Some(Drag::Bar(bar))
            }
            Some(Hit::Page(page, a, b)) if region => {
                sheet.marking = Some((page, a, b, a, b));
                Some(Drag::Region(page, a, b))
            }
            Some(Hit::Page(page, a, b)) if sheet.word_at(page, a, b).is_some() => {
                Some(Drag::Words(page, a, b))
            }
            _ if y > self.area.y => Some(Drag::Pan(sheet.left + x, sheet.top + f32::from(y))),
            _ => None,
        }
    }

    fn drag(&mut self, drag: Drag, x: f32, y: u16, said: &mut Option<String>) {
        let sheet = &mut self.sheet;
        match drag {
            Drag::Bar(bar) => sheet.follow_bar(bar, self.area, x, y),
            Drag::Pan(left, top) => sheet.place(left - x, top - f32::from(y)),
            Drag::Region(page, a, b) => {
                if let Some((c, d)) = sheet.point_on(page, self.area, x, y) {
                    sheet.marking = Some((page, a, b, c, d));
                }
            }
            Drag::Words(page, a, b) => {
                let to = match sheet.hit(self.area, x as u16, y) {
                    Some(Hit::Page(i, _, _)) => i,
                    _ => page,
                };
                if let Some((c, d)) = sheet.point_on(to, self.area, x, y)
                    && !sheet.select((page, a, b), (to, c, d))
                {
                    *said = Some("Wait for the pages to load, then select the text again.".into());
                }
            }
        }
    }

    fn key(
        &mut self,
        key: Key,
        mods: Mods,
        replica: &Replica,
        id: ObjectId,
        said: &mut Option<String>,
    ) {
        let sheet = &mut self.sheet;
        if key == Key::Esc {
            sheet.cancel_keys();
            *said = None;
            return;
        }
        if sheet.region_keys {
            let (across, down) = match key {
                Key::Enter => {
                    if let Some(picked) = sheet.confirm_region() {
                        *said = Some(format!(
                            "Region marked on page {}. Alt+C comments, Alt+A asks",
                            picked.page
                        ));
                    }
                    return;
                }
                Key::Left => (-1.0, 0.0),
                Key::Right => (1.0, 0.0),
                Key::Up => (0.0, -1.0),
                Key::Down => (0.0, 1.0),
                _ => (0.0, 0.0),
            };
            if (across, down) != (0.0, 0.0) {
                sheet.region_step(across, down, mods.shift);
                return;
            }
        }
        if sheet.caret.is_some() {
            let motion = match key {
                Key::Left => Some(CaretMove::Left),
                Key::Right => Some(CaretMove::Right),
                Key::Up => Some(CaretMove::Up),
                Key::Down => Some(CaretMove::Down),
                Key::Home => Some(CaretMove::Home),
                Key::End => Some(CaretMove::End),
                _ => None,
            };
            if let Some(motion) = motion {
                sheet.caret_move(motion, mods.shift);
                return;
            }
        }
        let page = sheet.page_shown(self.cells);
        match key {
            Key::Enter => {
                sheet.cancel_keys();
                if !sheet.has_sizes() {
                    *said = sheet.error.clone();
                    return;
                }
                *said = Some(if sheet.start_caret(page) {
                    format!(
                        "Word caret on page {} of {}: arrows move, Shift+arrows select, Alt+R marks a region, Esc leaves",
                        page + 1,
                        sheet.page_count()
                    )
                } else if let Some(detail) = replica
                    .preview(id)
                    .and_then(|b| b.rows.row(page as u32))
                    .map(|(_, r)| &r.detail)
                    .filter(|s| !s.is_empty())
                {
                    detail.clone()
                } else if !sheet.text_ready(page) {
                    "Reading this page's words…".into()
                } else {
                    "This page has no text layer. Alt+R marks a region".into()
                });
            }
            Key::PageUp | Key::PageDown => {
                sheet.move_by_view(self.area, self.cells, key == Key::PageDown)
            }
            Key::Left | Key::Right if self.cells => {
                sheet.turn(if key == Key::Left { -1 } else { 1 })
            }
            Key::Up | Key::Down if self.cells => {
                sheet.scroll_text(if key == Key::Up { -3 } else { 3 })
            }
            Key::Left => sheet.pan(-SIDEWAYS, 0.),
            Key::Right => sheet.pan(SIDEWAYS, 0.),
            Key::Up => sheet.pan(0., -3.),
            Key::Down => sheet.pan(0., 3.),
            Key::Home | Key::End => {
                let target = if key == Key::Home {
                    1
                } else {
                    sheet.page_count()
                };
                sheet.cancel_keys();
                sheet.show_page(target);
            }
            _ => {}
        }
    }
}

impl Readers {
    pub fn unseen(&mut self) {
        self.tab.clear();
        self.drag = None;
        for reader in self.open.values_mut() {
            reader.drawn = None;
            reader.presented = None;
        }
    }

    pub fn reset(&mut self) {
        self.unseen();
        self.watches.clear();
        for reader in self.open.values_mut() {
            reader.suspend();
        }
    }
}

impl Window {
    pub fn preview_cell(&mut self, cell: Option<(u32, u32)>) -> bool {
        let cell = cell.filter(|(w, h)| *w > 0 && *h > 0);
        if self.readers.cell == cell {
            return false;
        }
        self.readers.cell = cell;
        self.readers.unseen();
        true
    }

    pub(in crate::state) fn picture_cell(&self) -> Option<(u32, u32)> {
        self.readers.cell
    }

    pub(super) fn reader_input(
        &mut self,
        replica: &mut Replica,
        input: &Input,
    ) -> Option<Vec<Out>> {
        if let Input::Key { key, mods, .. } = input
            && self.focused_preview().is_some()
            && (mods.ctrl || mods.cmd || mods.alt || matches!(key, Key::F(_)))
            && !marks_region(*key, *mods)
        {
            let event = cellix_wire::key_event(*key, *mods);
            let command = self.bindings.command(event);
            let out = command.and_then(|cmd| self.key_command(replica, cmd));
            return Some(out.unwrap_or_default());
        }
        (self.preview_input(replica, input)).then(|| self.clicked_page(replica))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cellix_render::{CellMeasure, Paint, Rgb, UNIT};
    use cellix_wire::preview::{self, Book, Fill, Head, Page, Word};
    use cellix_wire::state::{
        Change, Delta, FIRST_DOCUMENT, Object, Shell, Snapshot, Start, Tab, VERSION,
    };

    const ID: u64 = FIRST_DOCUMENT;

    fn start(kind: Kind, state: State) -> (Window, Replica, Grid, Option<u32>) {
        let mut replica = Replica::new(&Start {
            epoch: 1,
            version: VERSION,
            minor: cellix_wire::MINOR,
            kinds: vec!["Preview".into()],
        });
        let mut window = Window::new((80, 32), 1);
        window.preview_cell(Some((20, 40)));
        let sizes = if state == State::Ready {
            vec![(600., 180.); 4]
        } else {
            vec![]
        };
        let applied = replica
            .snapshot(Snapshot {
                epoch: 1,
                seq: 1,
                through: 0,
                objects: vec![
                    Object::Shell(Box::new(Shell {
                        revision: 1,
                        active: Some(ID),
                        tabs: vec![Tab {
                            id: ID,
                            label: "Notes.pdf".into(),
                            path: "Notes.pdf".into(),
                            preview: Some(kind),
                            ..Tab::default()
                        }],
                        ..Shell::default()
                    })),
                    Object::Preview {
                        head: Box::new(Head {
                            id: ID,
                            revision: 7,
                            rows: sizes.len() as u32,
                            of: Book {
                                state,
                                sizes,
                                detail: if state == State::Failed {
                                    "The file is damaged".into()
                                } else {
                                    String::new()
                                },
                            },
                        }),
                        fills: vec![],
                    },
                ],
            })
            .unwrap();
        let out = window.applied(&mut replica, &applied);
        let generation = out.iter().find_map(|o| match o {
            Out::Send(ClientMsg::Watch(w)) if w.id == ID => Some(w.generation),
            _ => None,
        });
        let mut grid = Grid::new(1, 1, window.theme.text);
        window.draw(&replica, &mut grid, &CellMeasure);
        window.presented();
        (window, replica, grid, generation)
    }

    fn send(window: &mut Window, r: &mut Replica, grid: &mut Grid, changes: Vec<Change>) {
        let applied = r
            .delta(Delta {
                epoch: 1,
                base: r.seq,
                seq: r.seq + 1,
                through: 0,
                changes,
            })
            .unwrap()
            .unwrap();
        window.applied(r, &applied);
        window.draw(r, grid, &CellMeasure);
        window.presented();
    }

    #[test]
    fn enter_on_an_unavailable_pdf_never_promises_words() {
        for (state, expected) in [
            (State::Reading, None),
            (State::Failed, Some("The file is damaged")),
            (State::Missing, Some("The file is no longer here.")),
        ] {
            let (mut w, mut r, mut grid, _) = start(Kind::Pdf, state);
            let enter = Input::Key {
                key: Key::Enter,
                mods: Mods::default(),
                repeat: false,
            };
            w.input(&mut r, &enter, &CellMeasure);
            w.draw(&r, &mut grid, &CellMeasure);
            assert!(
                !grid.text().contains("Reading this page's words"),
                "{}",
                grid.text()
            );
            assert_eq!(w.said.as_deref(), expected);
        }
    }

    #[test]
    fn enter_before_the_first_pdf_head_does_not_report_a_text_read() {
        let (mut w, mut r, mut grid, _) = start(Kind::Pdf, State::Ready);
        let applied = r
            .snapshot(Snapshot {
                epoch: 1,
                seq: 2,
                through: 0,
                objects: vec![Object::Shell(Box::new(r.shell.clone()))],
            })
            .unwrap();
        w.applied(&mut r, &applied);
        assert!(r.preview(ID).is_none());
        let enter = Input::Key {
            key: Key::Enter,
            mods: Mods::default(),
            repeat: false,
        };
        w.input(&mut r, &enter, &CellMeasure);
        w.draw(&r, &mut grid, &CellMeasure);
        assert!(grid.text().contains("Reading the PDF"), "{}", grid.text());
        assert!(
            !grid.text().contains("Reading this page's words"),
            "{}",
            grid.text()
        );
    }

    /// The page in view, whole, where nothing's picked: the draft opens in the pane.
    #[test]
    fn a_comment_on_a_pdf_with_nothing_picked_is_on_its_page() {
        let (mut w, mut r, mut grid, _) = start(Kind::Pdf, State::Ready);
        w.command(&mut r, cellix_input::Command::AddComment, &CellMeasure)
            .unwrap();
        w.draw(&r, &mut grid, &CellMeasure);
        assert_eq!(w.said, None);
        assert!(grid.text().contains("Page 1 of"), "{}", grid.text());
    }

    #[test]
    fn preview_future_kinds_and_states_explain_why_the_tab_cannot_be_shown() {
        for (kind, state) in [(Kind::Unknown, State::Ready), (Kind::Pdf, State::Unknown)] {
            let (_, _, grid, _) = start(kind, state);
            assert!(
                grid.text().contains("Update Cellix to see this preview."),
                "{}",
                grid.text()
            );
        }
    }

    #[test]
    fn preview_on_a_slow_link_keeps_the_sheet_in_place_and_never_copies_a_partial_quote() {
        let (mut w, mut r, mut grid, generation) = start(Kind::Pdf, State::Ready);
        let generation = generation.unwrap();
        let panels: Vec<_> = grid
            .paint
            .iter()
            .filter_map(|p| match p {
                Paint::Panel {
                    bounds,
                    fill: Some(Rgb(255, 255, 255)),
                    ..
                } if bounds.w > 40 * UNIT => Some(*bounds),
                _ => None,
            })
            .collect();
        assert!(panels.len() >= 2, "{panels:?}");
        let fill = Fill {
            id: ID,
            revision: 7,
            generation,
            reset: 1,
            first: 0,
            rows: (0..2)
                .map(|p| {
                    (
                        preview::row_id(7, p),
                        Page {
                            bitmap: None,
                            detail: String::new(),
                            words: vec![Word {
                                text: if p == 0 {
                                    "First".into()
                                } else {
                                    "Next".into()
                                },
                                bounds: [50., 50., 140., 110.],
                            }],
                        },
                    )
                })
                .collect(),
        };
        send(&mut w, &mut r, &mut grid, vec![Change::PreviewRows(fill)]);
        for bitmap in [71, 72] {
            send(
                &mut w,
                &mut r,
                &mut grid,
                vec![Change::PreviewBitmap(preview::Bitmap {
                    id: ID,
                    revision: 7,
                    generation,
                    reset: 1,
                    index: 0,
                    bitmap,
                })],
            );
            assert!(grid.paint.iter().any(|p|matches!(p,Paint::Image{bounds,bitmap:b,..} if b.id==bitmap && *bounds==panels[0])));
        }
        let mouse = |kind, i: usize| Input::Mouse {
            kind,
            x: (panels[i].x + panels[i].w / 6) as f32 / UNIT as f32,
            y: (panels[i].y + panels[i].h / 2) as f32 / UNIT as f32,
            steps: 1,
            mods: Mods::default(),
        };
        for event in [
            mouse(MouseKind::Left, 0),
            mouse(MouseKind::Drag, 1),
            mouse(MouseKind::Up, 1),
        ] {
            w.input(&mut r, &event, &CellMeasure);
        }
        let copy = Input::Key {
            key: Key::Char('c'),
            mods: Mods {
                ctrl: true,
                ..Mods::default()
            },
            repeat: false,
        };
        assert!(
            w.input(&mut r, &copy, &CellMeasure)
                .contains(&Out::Clipboard("First\nNext".into()))
        );
        // Scroll the first selected sheet out of the watch, then copy.
        let mut down = mouse(MouseKind::ScrollDown, 1);
        if let Input::Mouse { steps, .. } = &mut down {
            *steps = 5;
        }
        w.input(&mut r, &down, &CellMeasure);
        assert!(r.preview(ID).unwrap().rows.row(0).is_none());
        assert!(
            !w.input(&mut r, &copy, &CellMeasure)
                .iter()
                .any(|o| matches!(o, Out::Clipboard(_)))
        );
        assert!(
            w.said
                .as_deref()
                .is_some_and(|s| s.contains("selected pages")),
            "{:?}",
            w.said
        );
    }
}
