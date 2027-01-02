//! The bar over a page, where frames have it: on the row a file's path is on. The bar, its
//! menus and its pickers are the frame route's own. What they choose is made on the page in
//! this window, so it shows before the server answers (docs/plans/client-drawing.md, section
//! 10).

use cellix_input::{Command, Format};
use cellix_render::{Bounds, Grid, Measure, Rect};
use cellix_wire::notebook::Kernel;
use cellix_wire::{Input, Key, MouseKind};

use super::go_to_line::Prompt;
use super::{LinkPick, Out, Window};
use crate::document::Insert;
use crate::menu::{Item, Menu};
use crate::panels::{MathPanel, TablePicker};
use crate::state::replica::Replica;
use crate::theme::Theme;
use crate::toolbar::{self, Bar, Tool};

/// A picker open under the bar.
#[derive(Clone, Debug)]
pub(super) enum Picker {
    Table(TablePicker),
    Symbols(MathPanel),
}

impl Picker {
    /// What a press at `point` chooses, or Enter with none.
    fn choice(&self, point: Option<(u16, f32)>) -> Option<Insert> {
        match self {
            Self::Table(panel) => {
                let size = match point {
                    Some((x, y)) => panel.size_at(x, y),
                    None => Some(panel.size),
                };
                size.map(|(rows, columns)| Insert::Table(rows, columns))
            }
            Self::Symbols(panel) => {
                let index = match point {
                    Some((x, y)) => panel.symbol_at(x, y),
                    None => Some(panel.selected),
                };
                index.map(Insert::Symbol)
            }
        }
    }
}

/// The path to `file` from the folder `page` is in, both from the project's root.
fn from_page(page: &str, file: &str) -> String {
    let mut folder: Vec<&str> = page.split(['/', '\\']).collect();
    folder.pop();
    let file: Vec<&str> = file.split(['/', '\\']).collect();
    let most = folder.len().min(file.len() - 1);
    let same = (0..most).take_while(|i| folder[*i] == file[*i]).count();
    let mut path = vec![".."; folder.len() - same];
    path.extend(&file[same..]);
    path.join("/")
}

impl Window {
    /// The row the bar is on, over a page there's room for it on.
    pub(super) fn page_tools_row(&self, replica: &Replica) -> Option<Rect> {
        let tabs = self.layout().tabs;
        let room = self.strip_row() != 0
            && self.remote_tab().is_none()
            && self.over().is_none()
            && tabs.w >= toolbar::MIN_WIDTH;
        let id = self.file().filter(|_| room)?;
        // A page that's only read has nothing for them to do, and a plan's has its answers.
        let plan = (replica.shell.plan.as_deref()).is_some_and(|plan| plan.document == id);
        let changes = !self.read_only(replica, id) && !plan;
        (changes && self.as_page(replica, id) && self.writing_page(replica, id))
            .then(|| Rect::new(tabs.x, 1, tabs.w, 1))
    }

    /// The button between a page and its source, where the row under the tabs has no tools: over
    /// a page's source, and over a page too narrow for them.
    pub(super) fn page_switch(&self, replica: &Replica) -> Option<(Rect, &'static str)> {
        let free = self.strip_row() != 0
            && self.remote_tab().is_none()
            && self.over().is_none()
            && self.page_tools_row(replica).is_none()
            && replica.minor >= cellix_wire::state::WRAP_SINCE;
        let id = self.file().filter(|_| free)?;
        let name = match self.page_or_source(replica, id)? {
            true => "Show Source",
            false => "Show Page",
        };
        Some((toolbar::page_switch(self.layout().tabs, name)?, name))
    }

    /// The kernel of the notebook in use.
    fn kernel<'a>(&self, replica: &'a Replica) -> Option<&'a Kernel> {
        let doc = replica.doc(self.page_in_use(replica)?)?;
        Some(&doc.notebook.as_ref()?.kernel)
    }

    /// Which bar the page in use has.
    pub(super) fn tools_bar(&self, replica: &Replica) -> Bar {
        let doc = self.page_in_use(replica).and_then(|id| replica.doc(id));
        if doc.is_some_and(|doc| doc.paper.is_some()) {
            return Bar::Latex;
        }
        self.kernel(replica).map_or(Bar::Page, |kernel| {
            let width = self.page_measure(|m| toolbar::kernel_words_width(&kernel.name, m));
            Bar::Notebook(width)
        })
    }

    pub(super) fn draw_page_tools(&self, replica: &Replica, grid: &mut Grid, row: Rect) {
        let theme = &self.theme;
        let Some(page) = self.page_shown() else {
            return;
        };
        // Text scrolled under the bar needs a line to go under.
        if page.top() > 0 {
            let edge = f32::from(row.y) + 1.0;
            let line = Bounds::cells(f32::from(row.x), edge, f32::from(row.w), 0.0);
            grid.hairline(line, theme.popup_border);
        }
        let (paragraph, active) = page.formats();
        let state = (paragraph, &active[..], self.tracking(replica));
        let bar = self.tools_bar(replica);
        toolbar::draw(grid, row, state, bar, self.hover, theme);
        if let Some(kernel) = self.kernel(replica) {
            let words = toolbar::kernel_said(&kernel.name, &kernel.doing);
            toolbar::draw_kernel_words(grid, row, bar, &words, theme);
        }
    }

    /// The picker open under the bar.
    pub(super) fn draw_page_picker(&self, grid: &mut Grid, theme: &Theme) {
        let point = self.hover.map(|(x, _)| (x, self.pointer.1));
        match &self.page_picker {
            Some(Picker::Table(panel)) => panel.draw(grid, point, theme),
            Some(Picker::Symbols(panel)) => panel.draw(grid, point, theme),
            None => {}
        }
    }

    /// Input while a picker is open, which has every key and press as on frames, or a press on
    /// the bar. None for what's neither.
    pub(super) fn page_tools_input(
        &mut self,
        replica: &Replica,
        input: &Input,
        measure: &dyn Measure,
    ) -> Option<Vec<Out>> {
        if let Some(mut picker) = self.page_picker.take() {
            // Its page went, or it's shown as its source now.
            self.page_tools_row(replica)?;
            let chosen = match input {
                Input::Key { key: Key::Esc, .. } => None,
                Input::Key {
                    key: Key::Enter,
                    repeat: false,
                    ..
                } => picker.choice(None),
                Input::Mouse {
                    kind: MouseKind::Left,
                    x,
                    y,
                    ..
                } => picker.choice(Some((x.max(0.0) as u16, *y))),
                _ => {
                    if let Input::Key { key, .. } = input {
                        let key = cellix_wire::key_event(*key, Default::default()).key;
                        match &mut picker {
                            Picker::Table(panel) => panel.key(key),
                            Picker::Symbols(panel) => panel.key(key),
                        }
                    }
                    self.page_picker = Some(picker);
                    None
                }
            };
            return Some(chosen.map_or_else(Vec::new, |what| self.page_insert(replica, what)));
        }
        let Input::Mouse {
            kind: MouseKind::Left,
            x,
            y,
            ..
        } = input
        else {
            return None;
        };
        let (x, y) = (x.max(0.0) as u16, y.max(0.0) as u16);
        if (self.page_switch(replica)).is_some_and(|(cell, _)| cell.contains(x, y)) {
            self.side.focused = false;
            let show = cellix_wire::state::Action::Command("markdown_preview".into());
            return Some(self.act(replica, show));
        }
        let row = self.page_tools_row(replica)?;
        if !row.contains(x, y) {
            return None;
        }
        self.side.focused = false;
        let button = toolbar::hit(row, x, self.tools_bar(replica))?;
        Some(self.page_tool(replica, button.tool, button.x, measure))
    }

    pub(super) fn page_insert(&mut self, replica: &Replica, what: Insert) -> Vec<Out> {
        self.page_edit(replica, false, |page, area| page.insert(what, area))
            .unwrap_or_default()
    }

    /// Puts in the project's picture `name`, a path from its root, by its path from the page.
    pub(super) fn page_picture(&mut self, replica: &Replica, name: &str) -> Vec<Out> {
        let page = (self.file())
            .and_then(|id| replica.shell.tabs.iter().find(|t| t.id == id))
            .map(|t| t.path.clone());
        let path = from_page(&page.unwrap_or_default(), name);
        let what = if let Some(target) = self.page.replacing.take() {
            if !self.check_page(replica, &target) {
                return Vec::new();
            }
            Insert::ReplaceImage(path)
        } else {
            Insert::Image(path)
        };
        self.page_insert(replica, what)
    }

    /// Makes the words chosen, or the word at the caret, a link to `address`.
    pub(super) fn page_link(&mut self, replica: &Replica, address: &str) -> Vec<Out> {
        self.page_edit(replica, false, |page, area| page.link(address, area))
            .unwrap_or_default()
    }

    /// Formats as a frame window does, where a page is in use.
    pub(super) fn page_format(&mut self, replica: &Replica, format: Format) -> Option<Vec<Out>> {
        if format == Format::Link {
            self.page_in_use(replica)?;
            self.prompt = Some((Prompt::Link, Default::default()));
            return Some(Vec::new());
        }
        self.page_command(replica, Command::Format(format))
    }

    /// Does what the bar's `tool` does, its menu or picker under column `x`.
    pub(super) fn page_tool(
        &mut self,
        replica: &Replica,
        tool: Tool,
        x: u16,
        measure: &dyn Measure,
    ) -> Vec<Out> {
        let pick = |name: &'static str, tool| Item::new(name, LinkPick::PageTool(tool, x));
        let (below, items) = match tool {
            Tool::Format(format) => {
                return self.page_format(replica, format).unwrap_or_default();
            }
            Tool::Comment => return self.add_comment(replica),
            Tool::AddCode => return self.page_insert(replica, Insert::Cell { code: true }),
            Tool::AddText => return self.page_insert(replica, Insert::Cell { code: false }),
            Tool::RunCell | Tool::RunAll | Tool::Interrupt | Tool::Restart => {
                let command = match tool {
                    Tool::RunCell => Command::RunCell,
                    Tool::RunAll => Command::RunAllCells,
                    Tool::Interrupt => Command::InterruptKernel,
                    _ => Command::RestartKernel,
                };
                return (self.notebook_command(replica, command, false)).unwrap_or_default();
            }
            Tool::Track => {
                let on = self.tracking(replica);
                return super::carets::track_command(Command::ToggleTracking, on)
                    .filter(|_| replica.minor >= cellix_wire::state::TRACKING_SINCE)
                    .map_or_else(Vec::new, |step| self.caret_step(replica, step));
            }
            Tool::Table => {
                let mut panel = TablePicker::new((x, 3), measure);
                panel.fit(self.size);
                self.page_picker = Some(Picker::Table(panel));
                return Vec::new();
            }
            Tool::Math => {
                let pages = self.comments.markdown.unwrap_or(&crate::markdown::Plain);
                let mut panel = MathPanel::new((x, 3), measure, pages);
                panel.fit(self.size);
                self.page_picker = Some(Picker::Symbols(panel));
                return Vec::new();
            }
            Tool::Styles => {
                let level = |name, n| pick(name, Tool::Format(Format::Level(n)));
                let items = vec![
                    level("Text", 0),
                    level("Heading 1", 1),
                    level("Heading 2", 2),
                    level("Heading 3", 3),
                    pick("Code Block", Tool::Format(Format::CodeBlock)).after_rule(),
                ];
                (3, items)
            }
            Tool::Diagram => {
                let templates = cellix_core::diagram::TEMPLATES.iter().enumerate();
                let items = templates
                    .map(|(index, (name, ..))| Item::new(*name, LinkPick::PageDiagram(index)))
                    .collect();
                (3, items)
            }
            Tool::More => {
                let row = self.page_tools_row(replica).unwrap_or_default();
                let bar = self.tools_bar(replica);
                let left = toolbar::overflow(row, bar).into_iter();
                let mut items: Vec<Item<LinkPick>> =
                    left.map(|(name, tool)| pick(name, tool)).collect();
                // The words with no room on the bar lead its menu.
                if let Some(kernel) = self.kernel(replica)
                    && !toolbar::kernel_words_fit(row, bar)
                {
                    if let Some(first) = items.first_mut() {
                        first.rule = true;
                    }
                    let words = toolbar::kernel_said(&kernel.name, &kernel.doing);
                    items.insert(0, Item::words_only(words));
                }
                (2, items)
            }
            Tool::Image => {
                let items = vec![
                    Item::new("From This Project…", LinkPick::PagePicture),
                    Item::new("Paste from Clipboard", LinkPick::PageClipboard)
                        .when(replica.minor >= cellix_wire::PAGE_PICTURE_SINCE),
                    Item::new("Type a Path…", LinkPick::PagePicturePath),
                ];
                (3, items)
            }
            Tool::Cite => return self.open_citations(replica),
            Tool::Build => {
                let id = crate::commands::id_of(Command::BuildPdf);
                return id.map_or_else(Vec::new, |id| {
                    self.act(replica, cellix_wire::state::Action::Command(id.into()))
                });
            }
            // The server has the file, so it makes the export beside it, as for a frame window.
            Tool::Export => {
                let can = replica.minor >= cellix_wire::state::WRAP_SINCE;
                let export = |name, command| Item::new(name, LinkPick::Export(command)).when(can);
                let items = vec![
                    export("Export to PDF", Command::ExportPdf),
                    export("Export to Word", Command::ExportWord),
                    Item::new("Open in Browser", LinkPick::Run(Command::OpenInBrowser)),
                ];
                (3, items)
            }
        };
        let screen = Rect::new(0, 0, self.size.0, self.size.1);
        let mut menu = Menu::new((x, below), items, measure, screen);
        // Its sides stand on neither of the sheet's lines, as on frames.
        if !measure.in_cells() {
            let sheet = self.layout().tabs;
            let lines = [f32::from(sheet.x), f32::from(sheet.right())];
            let by = crate::measures::clear_of_lines(&lines, menu.edges(), measure);
            menu.move_along(by, measure, screen);
        }
        self.menu = Some(menu);
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::from_page;

    #[test]
    fn a_picture_is_named_by_its_path_from_the_page() {
        for (page, file, path) in [
            ("README.md", "docs/a.png", "docs/a.png"),
            ("docs/PLAN.md", "docs/images/a.png", "images/a.png"),
            ("docs/PLAN.md", "a.png", "../a.png"),
            ("docs/one/PLAN.md", "docs/two/a.png", "../two/a.png"),
        ] {
            assert_eq!(from_page(page, file), path);
        }
    }
}
