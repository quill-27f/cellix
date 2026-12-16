//! The dialog a to-do opens in: its title, its number, what it's about as Markdown in a box
//! with the Markdown page's own toolbar along its top, and how much it matters, picked on a
//! row of its own above the buttons. The same dialog adds one, at the list's end or under the
//! parent whose + was pressed. One that exists has a quiet red Delete at the foot's left, which
//! asks once, in the foot itself, before it removes it as the list's Remove does. Under the
//! priority, its Owner: who answers for it, picked from you and the agents' open tabs, and set
//! to the agent's name once it's given. At the foot's right, Give, the one filled button, saves
//! it and gives it to an agent, with its ▾ for anyone else (to-do #58).

use super::*;
use cellix_review::todos::Priority;

/// The keyboard's places in the dialog. Tab goes through them as they stand: the title, the
/// description, its toolbar, then the priority.
pub const TITLE: u8 = 0;
pub const DESCRIPTION: u8 = 1;
pub const PRIORITY: u8 = 2;
pub const TOOLBAR: u8 = 3;
/// The buttons along the foot, each a stop of its own for Tab, after the priority.
pub const FOOT: u8 = 4;
const FIELDS: [u8; 4] = [TITLE, DESCRIPTION, TOOLBAR, PRIORITY];
/// The trash mark before Delete's words and the question's, as tall as part of a row, and the
/// air between it and the words, in columns.
const TRASH_MARK: f32 = 0.62;
const TRASH_AIR: f32 = 0.6;
/// How far Delete's chip reaches past its mark and its words when pointed at or focused, in
/// columns, and its focus ring a little past that: 8 px either side, so the ring stands out of
/// the fields' edge no further than Keep it's does past theirs (the ui-expert, 6 December).
const GHOST_AIR: f32 = 0.28;
const GHOST_RING: f32 = 0.47;
/// How far the question's Delete's edge is toward the red from the dialog's ground: its words
/// carry the warning, and a full red edge shouted (the ui-expert, 6 December).
const DANGER_EDGE: f32 = 0.55;
/// The priority row's label, and the columns it takes with its air before the segments.
const PRIORITY_LABEL: &str = "Priority";

/// Columns the dialog takes, up to the window's.
const FORM_WIDTH: u16 = 76;
/// The Owner box's columns: a name, and its chevron.
const OWNER_WIDTH: u16 = 21;
/// What the Owner box says beside it.
const OWNER_HINT: &str = "who answers for it; an agent's name once given";
/// Rows of words the description's box shows under its toolbar; it scrolls, by the wheel or
/// with the caret, for the rest.
const DESCRIPTION_ROWS: u16 = 5;
/// The most rows one wheel event moves the description: what the box shows less a row.
pub(super) const DESCRIPTION_STEP: usize = DESCRIPTION_ROWS as usize - 1;
/// The description's box, from the dialog's top: its toolbar's row, then its words.
const DESCRIPTION_TOP: u16 = 5;
/// How far the toolbar is lowered in its row inside the box, in rows.
const TOOLBAR_DROP: f32 = 0.12;
/// How far the priority's track stands inside its row, top and foot, in rows: as tall as the
/// fields and buttons round it, its words centred in it.
const SEGMENT_TOP: f32 = 0.05;

/// The to-do dialog: a new one, or the one `id` names, which `parent` ties to a to-do when
/// the new one is its child. The words as they were opened are kept, so a save writes only
/// what the person changed and can tell a change made meanwhile from their own.
#[derive(Default)]
pub struct TodoForm {
    pub id: Option<String>,
    /// Its number, `#12`, which the header shows: what the list and every agent call it.
    pub number: Option<u64>,
    pub parent: Option<String>,
    pub title: TextBox,
    pub description: TextBox,
    /// The title and description as the dialog opened, to know what was edited.
    pub opened_title: String,
    pub opened_description: String,
    /// How much it matters, as picked, and as it was when the dialog opened.
    pub priority: Priority,
    pub opened_priority: Priority,
    /// Who answers for it: "you", or the agent's name.
    pub owner: String,
    /// When it was made, in milliseconds since the epoch, which the header shows and nothing
    /// changes: none for a new one, or one whose log never said.
    pub created: Option<u64>,
    /// The comment it's made from, when it's made from one: kept through the save so the
    /// to-do can open the discussion it came out of.
    pub comment: Option<cellix_review::todos::CommentLink>,
    /// Which of `TITLE`, `DESCRIPTION`, `TOOLBAR` and `PRIORITY` has the keyboard.
    pub field: u8,
    /// The toolbar's button the keyboard is on, by its place on the bar, while it's there.
    pub tool: usize,
    pub error: Option<String>,
    /// How many of the description's rows are scrolled out of sight over its box. The wheel
    /// moves it alone; a key or a press that moves the caret brings the caret's row back
    /// into view, as an editor does.
    pub description_top: usize,
    /// The caret and the length of the description when the box last followed the caret,
    /// to tell a caret that moved from a wheel that only scrolled.
    pub description_seen: (usize, usize),
    /// For each field — the title, then the description — the value it had elsewhere when
    /// the person was told of a change made meanwhile and pressed Save to keep theirs over:
    /// only that exact value is confirmed. A field changed again since is told of again, and
    /// confirming one never confirms the other, so both can settle in turn.
    pub confirmed: [Option<String>; 2],
    /// Which of the foot's buttons has the keyboard while `field` is `FOOT`, by its place.
    pub button: u8,
    /// Set while the foot asks whether to delete it: how many sub-tasks would go with it.
    pub asking: Option<u16>,
}

/// What a button at the dialog's foot does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Foot {
    /// The quiet red one at the foot's left, on a to-do that exists: it asks first.
    Delete,
    Cancel,
    /// Save, or Add for a new one.
    Save,
    /// Give's words, the primary, and its ▾ beside them.
    Give,
    GiveMenu,
    /// The question's red-outlined Delete, which removes it.
    Remove,
    /// The question's Keep it, which puts the foot back as it was.
    Keep,
}

/// A button at the dialog's foot: what it does, its words, the cells it takes and where.
#[derive(Clone, Debug)]
pub struct FootButton {
    pub foot: Foot,
    pub label: String,
    pub cells: String,
    pub x: u16,
    /// Whether the trash mark stands before its words, which a narrow foot drops.
    pub mark: bool,
}

/// What removing a to-do came to.
pub(super) enum Removed {
    /// It went, by its number, with this many sub-tasks.
    Done {
        number: u64,
        children: usize,
    },
    /// It wasn't in the log any more: someone removed it meanwhile.
    Gone,
    Failed(String),
}

/// The font a button's words are set in.
fn button_font() -> Font {
    Font {
        size: measures::BUTTON_TEXT,
        ..Font::default()
    }
}

/// "its sub-task", "its 3 sub-tasks".
fn its_sub_tasks(children: usize) -> String {
    if children == 1 {
        "its sub-task".to_string()
    } else {
        format!("its {children} sub-tasks")
    }
}

impl App {
    /// Opens the to-do at `at` of the list, its title and description in the dialog.
    pub(super) fn open_todo_form(&mut self, at: usize) {
        let Some(item) = self.todos.items.get(at) else {
            return;
        };
        let mut title = TextBox::new(&item.text);
        // Read from its start: its end is what a box scrolled to the caret would show, and
        // the start is what a long name is read from.
        title.set_caret(0);
        self.view.overlay = Overlay::TodoForm(TodoForm {
            id: Some(item.id.clone()),
            number: Some(item.number),
            parent: None,
            title,
            description: {
                // From the top, as the title is: a description is read from its start, and
                // the caret at its end showed only its last rows.
                let mut description = TextBox::new(&item.description);
                description.set_caret(0);
                description
            },
            opened_title: item.text.clone(),
            opened_description: item.description.clone(),
            priority: item.priority,
            opened_priority: item.priority,
            owner: item.owner.clone(),
            // A time before 2001 is one the log never really said, as a test's 1, 2, 3.
            created: Some(item.at).filter(|at| *at >= 1_000_000_000_000),
            comment: item.comment.clone(),
            field: 0,
            error: None,
            confirmed: [None, None],
            tool: 0,
            // Seen at its start, where it opens: the box follows the caret only once it moves.
            description_seen: (0, item.description.len()),
            ..TodoForm::default()
        });
    }

    /// Lists the to-dos to open one: the keyboard's way to a title and its owner the sidebar
    /// cuts short. Typing filters them by title or id, and Enter opens the dialog.
    pub(super) fn open_todo_list(&mut self) {
        use cellix_review::todos as store;
        if self.todos.items.is_empty() {
            self.say("There are no to-dos");
            return;
        }
        let items = self
            .todos
            .ordered()
            .into_iter()
            .filter_map(|at| self.todos.items.get(at))
            .map(|item| {
                let owner = if item.owner.is_empty() || item.owner == store::YOU {
                    "you".to_string()
                } else {
                    item.owner.clone()
                };
                let label = format!(
                    "{} · {}",
                    crate::todos::number_label(item.number),
                    item.text
                );
                Item::Todo(label, item.id.clone(), owner)
            })
            .collect();
        self.view.overlay = Overlay::Palette(Palette::asking(items, "Open a to-do"));
    }

    /// Opens the to-do `id` names in its dialog, as the palette's row for it does; one
    /// removed since the list was read says so.
    pub(super) fn open_todo_form_id(&mut self, id: &str) {
        match self.todos.items.iter().position(|item| item.id == id) {
            Some(at) => self.open_todo_form(at),
            None => self.say("That to-do was removed"),
        }
    }

    /// Opens the dialog for a new to-do, under `parent` when it's a child.
    /// A comment made into a to-do: the dialog opens with the fix named from the comment's
    /// first words, the words it's on quoted, and the link back to the discussion kept.
    pub(super) fn make_todo_from_comment(&mut self, id: u32) {
        let Some(thread) = self.threads.iter().find(|t| t.id == id).cloned() else {
            return;
        };
        let title: String = thread
            .text
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .chars()
            .take(80)
            .collect();
        let quote: String = thread.quote.lines().next().unwrap_or("").trim().to_string();
        let description = if quote.is_empty() {
            String::new()
        } else {
            format!("> {quote}")
        };
        self.open_todo_form_new(None);
        if let Overlay::TodoForm(form) = &mut self.view.overlay {
            let end = title.chars().count();
            form.title = TextBox::new(&title);
            form.title.set_caret(end);
            form.description = TextBox::new(&description);
            form.owner = cellix_review::todos::YOU.to_string();
            form.comment = Some(cellix_review::todos::CommentLink {
                file: thread.file.clone(),
                comment: id,
            });
        }
    }

    pub(super) fn open_todo_form_new(&mut self, parent: Option<String>) {
        if let Some(parent) = &parent {
            self.todos.unfold(parent);
        }
        self.view.overlay = Overlay::TodoForm(TodoForm {
            parent,
            ..TodoForm::default()
        });
    }

    pub(super) fn todo_form_area(&self, form: &TodoForm) -> Rect {
        let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
        let width = FORM_WIDTH.min(screen.w);
        let height = self.todo_form_button_row(form) + self.dialog_foot();
        let y = (screen.h / 5).min(screen.h.saturating_sub(height));
        Rect::new(screen.x + (screen.w - width) / 2, y, width, height)
    }

    /// The priority's label, on the first row under the description's box, as the title's and
    /// the description's labels stand over their boxes.
    fn todo_form_priority_label_row(&self) -> u16 {
        DESCRIPTION_TOP + 1 + DESCRIPTION_ROWS
    }

    /// The priority's segments, under its label: the last control over the buttons. The row
    /// of letter chips that stood under the box went into it as its toolbar.
    pub(super) fn todo_form_priority_row(&self) -> u16 {
        self.todo_form_priority_label_row() + 1
    }

    /// The buttons' row, from the dialog's top: its title, two labelled boxes, the priority's
    /// row, and then the buttons, a row lower where what went wrong is said. The buttons are
    /// raised into their row where a row has room, so the priority's chips and the buttons
    /// keep their air.
    pub(super) fn todo_form_button_row(&self, form: &TodoForm) -> u16 {
        let error = u16::from(form.error.is_some());
        self.todo_form_owner_row() + 1 + error
    }

    /// The Owner's box, under its label, which stands under the priority's segments.
    pub(super) fn todo_form_owner_row(&self) -> u16 {
        self.todo_form_priority_row() + 2
    }

    /// The Owner's box: as wide as a name and its chevron, from the fields' left edge.
    pub(super) fn todo_form_owner(&self, form: &TodoForm) -> Rect {
        let area = self.todo_form_area(form);
        let wide = OWNER_WIDTH.min(area.w.saturating_sub(4));
        Rect::new(area.x + 2, area.y + self.todo_form_owner_row(), wide, 1)
    }

    /// Who the Owner's box offers: you, and each agent's open tab by its name.
    fn owner_items(&self) -> Vec<MenuItem> {
        let mut items = vec![MenuItem::new(
            cellix_review::todos::YOU,
            MenuAction::TodoOwner(cellix_review::todos::YOU.to_string()),
        )];
        for (index, session) in self.dock.sessions.iter().enumerate() {
            if !session.agent() || session.exited || session.browser {
                continue;
            }
            let name = self.dock.session_label(index);
            let icon = session.icon();
            let colour = crate::dock::icon_colour(icon, &self.view.theme);
            items.push(MenuItem::new(name.clone(), MenuAction::TodoOwner(name)).icon(icon, colour));
        }
        items
    }

    /// What Give says in the foot and gives to with one press: the default, or Give alone
    /// where the foot is narrow.
    fn form_give(&self) -> (String, Option<(Icon, Rgb)>) {
        match self.give_default() {
            Some(default) => (default.label, default.icon),
            None => ("Give to…".to_string(), None),
        }
    }

    /// Where each priority's segment stands, from the fields' left edge: none to urgent, all as
    /// wide as the widest's mark and word and the air either side, as a segmented control's
    /// are (the ui-expert, 29 November: unequal ones read as a sentence, not a control).
    pub(super) fn todo_form_priorities(&self, form: &TodoForm) -> Vec<(Rect, Priority)> {
        let area = self.todo_form_area(form);
        let y = area.y + self.todo_form_priority_row();
        let mut x = area.x + 2;
        let right = area.right().saturating_sub(2);
        let widest = Priority::ALL
            .iter()
            .map(|p| p.label().chars().count() as u16 + if p.is_none() { 0 } else { 2 })
            .max()
            .unwrap_or(0);
        // Narrower where the dialog is, all alike still, down to the widest's word with a
        // column either side: at their full width a narrow dialog had room for four, and
        // Urgent couldn't be picked (the ui-expert, 2 December, scene 169).
        let count = Priority::ALL.len() as u16;
        let room = right.saturating_sub(x) / count.max(1);
        let wide = (widest + 4).min(room).max(widest + 2);
        let mut out = Vec::new();
        for priority in Priority::ALL {
            if x + wide > right {
                break;
            }
            out.push((Rect::new(x, y, wide, 1), priority));
            x += wide;
        }
        out
    }

    /// The title's box: its line, and the box itself.
    fn todo_form_title(&self, form: &TodoForm) -> Rect {
        let area = self.todo_form_area(form);
        Rect::new(area.x + 2, area.y + 3, area.w.saturating_sub(4), 1)
    }

    /// The description's box on the dialog, its outline's row span included in the height:
    /// its toolbar's row and its words'.
    pub(super) fn todo_form_description(&self, form: &TodoForm) -> Rect {
        let area = self.todo_form_area(form);
        Rect::new(
            area.x + 2,
            area.y + DESCRIPTION_TOP,
            area.w.saturating_sub(4),
            1 + DESCRIPTION_ROWS,
        )
    }

    /// The toolbar's row, inside the description's box along its top: the page's own bar,
    /// laid out by `toolbar::layout` across the box, a column in from either side.
    pub(super) fn todo_form_toolbar(&self, form: &TodoForm) -> Rect {
        let frame = self.todo_form_description(form);
        Rect::new(frame.x, frame.y, frame.w, 1)
    }

    /// The rows the description's words are written in, under its toolbar.
    pub(super) fn todo_form_text(&self, form: &TodoForm) -> Rect {
        let frame = self.todo_form_description(form);
        Rect::new(frame.x, frame.y + 1, frame.w, DESCRIPTION_ROWS)
    }

    /// A lifted dialog puts the first line of the description across a
    /// row boundary. Start the panel just below that line so it leaves
    /// descenders intact. Keep an upward-opening menu where it fits.
    fn show_todo_tool_menu(&mut self, at: (u16, u16), items: Vec<MenuItem>) {
        self.show_menu(at, items);
        let (lift, _) = self.todo_form_lifts();
        if lift > 0.0
            && let Overlay::Menu(menu) = &mut self.view.overlay
            && menu.top() == at.1
        {
            let screen = Rect::new(0, 0, self.view.size.0, self.view.size.1);
            menu.level(1.0 - lift, &*self.view.measure, screen);
        }
    }

    /// Uses a tool of the description's toolbar on the description, as the page's toolbar
    /// uses it on a page's source: a mark round the selection or the word at the caret, a
    /// list or a quote on its lines, a rule under its line; and the heading menu, the link's
    /// address, the table and formula pickers, the picture's and the diagram's menus and the
    /// bar's own More over the dialog, which comes back when they close, with what they wrote
    /// in. Comment and Track Changes are a page's review tools, and the bar hasn't them.
    pub(super) fn todo_form_tool(&mut self, mut form: TodoForm, tool: toolbar::Tool) {
        use toolbar::Tool;
        let row = self.todo_form_toolbar(&form);
        let placed = toolbar::layout(row, Bar::Description);
        // A tool in More drops its menu from More, as the page's does.
        let x = placed
            .iter()
            .find(|button| button.tool == tool)
            .or_else(|| placed.iter().find(|button| button.tool == Tool::More))
            .map_or(row.x, |button| button.x);
        let below = (x, row.y + 1);
        form.field = DESCRIPTION;
        match tool {
            Tool::Format(Format::Link) => {
                self.view.todo_under = Some(form);
                self.ask("Link address", PromptAction::Link);
            }
            Tool::Format(Format::Rule) => {
                form.description.insert_block("---", 3);
                self.view.overlay = Overlay::TodoForm(form);
            }
            Tool::Format(format) => {
                form.description.format(format);
                self.view.overlay = Overlay::TodoForm(form);
            }
            Tool::Styles => {
                let level =
                    |name, level| MenuItem::run(name, Command::Format(Format::Level(level)));
                let items = vec![
                    level("Text", 0),
                    level("Heading 1", 1),
                    level("Heading 2", 2),
                    level("Heading 3", 3),
                    MenuItem::run("Code Block", Command::Format(Format::CodeBlock)).after_rule(),
                ];
                self.view.todo_under = Some(form);
                // The first button is inset by a column. Align a cell
                // menu with the field so it covers the Priority label.
                let at = if self.view.measure.in_cells() {
                    (row.x, below.1)
                } else {
                    below
                };
                self.show_todo_tool_menu(at, items);
            }
            Tool::Table => {
                self.view.todo_under = Some(form);
                self.view.overlay =
                    Overlay::TablePicker(TablePicker::new(below, &*self.view.measure));
            }
            Tool::Math => {
                self.view.todo_under = Some(form);
                self.view.overlay = Overlay::Math(MathPanel::new(below, &*self.view.measure));
            }
            // A picture from the project, or a path typed: pasting one would need a document
            // folder to put its file in, which a to-do hasn't.
            Tool::Image => {
                let items = vec![
                    MenuItem::new("From This Project…", MenuAction::ChooseImage),
                    MenuItem::new("Type a Path…", MenuAction::TypeImagePath),
                ];
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            Tool::Diagram => {
                let templates = cellix_doc::diagram::TEMPLATES.iter().enumerate();
                let items = templates
                    .map(|(index, (name, ..))| MenuItem::new(*name, MenuAction::Diagram(index)))
                    .collect();
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            Tool::More => {
                let items = toolbar::overflow(row, Bar::Description)
                    .into_iter()
                    .map(|(name, tool)| MenuItem::new(name, MenuAction::Tool(tool)))
                    .collect();
                self.view.todo_under = Some(form);
                self.show_todo_tool_menu(below, items);
            }
            _ => self.view.overlay = Overlay::TodoForm(form),
        }
    }

    /// The dialog's Cancel and its Save (or Add), the primary at the pair's right as the
    /// app's pairs stand, as (cells, x) from its right edge.
    #[cfg(test)]
    pub(super) fn todo_form_buttons(&self, form: &TodoForm) -> Vec<(String, u16)> {
        self.todo_form_foot(form)
            .into_iter()
            .filter(|button| matches!(button.foot, Foot::Cancel | Foot::Save))
            .map(|button| (button.cells, button.x))
            .collect()
    }

    /// The foot's buttons, left to right. Cancel and Save (or Add) at the right, two cells
    /// apart, and on a to-do that exists a quiet Delete at the left edge of the fields, its
    /// words shortened where the foot is too narrow to hold it whole. While the foot asks,
    /// its Delete and Keep it stand at the right instead.
    pub(super) fn todo_form_foot(&self, form: &TodoForm) -> Vec<FootButton> {
        let area = self.todo_form_area(form);
        let (left, mut x) = (area.x + 2, area.right().saturating_sub(2));
        let pair = if form.asking.is_some() {
            [(Foot::Remove, "Delete"), (Foot::Keep, "Keep it")]
        } else {
            let save = if form.id.is_some() { "Save" } else { "Add" };
            [(Foot::Cancel, "Cancel"), (Foot::Save, save)]
        };
        let mut placed = Vec::new();
        // Give at the right, the one filled: its words, or Give alone where the foot is
        // narrow, and its ▾.
        if form.asking.is_none() {
            let (label, icon) = self.form_give();
            let pair_room: u16 = pair
                .iter()
                .map(|(_, l)| {
                    measures::button_cells(l, &*self.view.measure)
                        .chars()
                        .count() as u16
                })
                .sum::<u16>()
                + 2 * BUTTON_GAP
                + 10;
            // Where not even Give alone fits beside the rest, the list's row has it.
            // Narrower than its own width, the dialog says Give alone, its mark saying who.
            let full = (area.w >= FORM_WIDTH).then_some(label.as_str());
            let label = full.into_iter().chain(["Give"]).find(|label| {
                let (main, arrow) = crate::give::widths(label, icon.is_some(), &*self.view.measure);
                x.saturating_sub(main + arrow) >= left + pair_room
            });
            if let Some(label) = label {
                let label = label.to_string();
                let (main, arrow) =
                    crate::give::widths(&label, icon.is_some(), &*self.view.measure);
                x = x.saturating_sub(arrow);
                placed.push(FootButton {
                    foot: Foot::GiveMenu,
                    label: "▾".into(),
                    cells: " ".repeat(arrow as usize),
                    x,
                    mark: false,
                });
                x = x.saturating_sub(main);
                placed.push(FootButton {
                    foot: Foot::Give,
                    label,
                    cells: " ".repeat(main as usize),
                    x,
                    mark: false,
                });
                x = x.saturating_sub(BUTTON_GAP);
            }
        }
        for (foot, label) in pair.into_iter().rev() {
            let cells = measures::button_cells(label, &*self.view.measure);
            x = x.saturating_sub(cells.chars().count() as u16);
            let mark = false;
            placed.push(FootButton {
                foot,
                label: label.to_string(),
                cells,
                x,
                mark,
            });
            x = x.saturating_sub(BUTTON_GAP);
        }
        placed.reverse();
        if form.id.is_some() && form.asking.is_none() {
            // Its mark and its word, its word alone, then shorter: it always shows.
            let room = x.saturating_sub(left);
            let choices = [("Delete", true), ("Delete", false), ("Del", false)];
            let (label, mark) = choices
                .into_iter()
                .find(|(label, mark)| self.delete_width(label, *mark) <= room)
                .unwrap_or(("Del", false));
            placed.insert(
                0,
                FootButton {
                    foot: Foot::Delete,
                    label: label.to_string(),
                    cells: self.delete_cells(label, mark),
                    x: left,
                    mark,
                },
            );
        }
        placed
    }

    /// The trash mark's width, in columns: square, as tall as `TRASH_MARK` of a row.
    fn trash_columns(&self) -> f32 {
        let (wide, tall) = self.view.measure.cell_pixels().unwrap_or((1, 2));
        TRASH_MARK * tall as f32 / wide.max(1) as f32
    }

    /// The quiet Delete's ink: its mark, the air after it and its words, in columns.
    fn delete_ink(&self, label: &str, mark: bool) -> f32 {
        if self.view.measure.in_cells() {
            return label.chars().count() as f32;
        }
        let words = self.view.measure.width(label, button_font());
        if mark {
            self.trash_columns() + TRASH_AIR + words
        } else {
            words
        }
    }

    fn delete_width(&self, label: &str, mark: bool) -> u16 {
        let ink = self.delete_ink(label, mark).ceil() as u16;
        ink.max(label.chars().count() as u16)
    }

    /// The quiet Delete's cells: its words, from the fields' edge, as wide as its ink.
    fn delete_cells(&self, label: &str, mark: bool) -> String {
        let width = self.delete_width(label, mark) as usize;
        format!("{label:<width$}")
    }

    /// The question the foot asks, as long as `room` columns hold: the number, the sub-tasks
    /// that go with it, and who loses it, shortened from the end where it's narrow.
    pub(super) fn todo_form_question(&self, form: &TodoForm, room: f32) -> String {
        let number = form
            .number
            .map(crate::todos::number_label)
            .unwrap_or_else(|| "this to-do".to_string());
        let children = usize::from(form.asking.unwrap_or(0));
        let choices = if children == 0 {
            vec![
                format!("Delete {number} for you and every agent?"),
                format!("Delete {number} for everyone?"),
                format!("Delete {number}?"),
            ]
        } else {
            let its = its_sub_tasks(children);
            vec![
                format!("Delete {number} and {its} for you and every agent?"),
                format!("Delete {number} and {its} for everyone?"),
                format!("Delete {number} and {its}?"),
                format!("Delete {number} and {children} more?"),
                format!("Delete {number}?"),
            ]
        };
        let wide = |text: &str| {
            if self.view.measure.in_cells() {
                text.chars().count() as f32
            } else {
                self.view.measure.width(text, button_font())
            }
        };
        let last = choices.last().cloned().unwrap_or_default();
        choices
            .into_iter()
            .find(|text| wide(text) <= room)
            .unwrap_or(last)
    }

    /// A press on one of the foot's buttons, or Enter on the one with the keyboard.
    fn todo_form_press(&mut self, mut form: TodoForm, foot: Foot) {
        match foot {
            Foot::Cancel => self.view.overlay = Overlay::None,
            Foot::Save => self.save_todo_form(form),
            Foot::Give => match self.give_default() {
                Some(default) => self.give_from_form(form, default.to),
                None => self.give_menu_from_form(form),
            },
            Foot::GiveMenu => self.give_menu_from_form(form),
            Foot::Delete => {
                // Read afresh, so the question counts the sub-tasks there are now; one an
                // agent removed meanwhile is said so, and nothing else is touched.
                let root = self.workspace.root().to_path_buf();
                let items = cellix_review::todos::list(&root);
                let id = form.id.clone().unwrap_or_default();
                if !items.iter().any(|item| item.id == id) {
                    self.view.overlay = Overlay::None;
                    self.todos.reload(&root);
                    self.say("That to-do was removed meanwhile; nothing was deleted");
                    return;
                }
                let children = items
                    .iter()
                    .filter(|item| item.parent.as_deref() == Some(id.as_str()))
                    .count();
                form.asking = Some(u16::try_from(children).unwrap_or(u16::MAX));
                form.field = FOOT;
                // Keep it, the safe answer, has the keyboard.
                form.button = 1;
                self.view.overlay = Overlay::TodoForm(form);
            }
            Foot::Keep => {
                form.asking = None;
                form.field = FOOT;
                form.button = 0;
                self.view.overlay = Overlay::TodoForm(form);
            }
            Foot::Remove => self.delete_todo_form(form),
        }
    }

    /// Saves what the dialog holds, then gives the to-do to `to`; what went wrong saving keeps
    /// the dialog open, saying so.
    pub(super) fn give_from_form(&mut self, form: TodoForm, to: crate::give::GiveTo) {
        if let Some(id) = self.store_todo_form(form) {
            self.give(crate::give::Giving::Todo(id), to);
        }
    }

    /// Give's ▾ in the foot: the menu of everyone else, under it, over the dialog, which comes
    /// back if nothing's picked.
    fn give_menu_from_form(&mut self, form: TodoForm) {
        let area = self.todo_form_area(&form);
        let y = area.y + self.todo_form_button_row(&form);
        let x = self
            .todo_form_foot(&form)
            .iter()
            .find(|b| b.foot == Foot::GiveMenu)
            .map_or(area.x, |b| b.x);
        let giving = crate::give::Giving::Todo(form.id.clone().unwrap_or_default());
        self.view.todo_under = Some(form);
        self.show_give_menu((x, y + 1), giving);
    }

    /// Removes the to-do the dialog is on, as the list's Remove does, and closes it.
    fn delete_todo_form(&mut self, mut form: TodoForm) {
        let id = form.id.clone().unwrap_or_default();
        match self.remove_todo(&id) {
            Removed::Done { number, children } => {
                self.view.overlay = Overlay::None;
                let number = crate::todos::number_label(number);
                if children == 0 {
                    self.say(format!("Deleted {number}"));
                } else {
                    self.say(format!("Deleted {number} and {}", its_sub_tasks(children)));
                }
            }
            Removed::Gone => {
                self.view.overlay = Overlay::None;
                self.say("That to-do was removed meanwhile; nothing was deleted");
            }
            Removed::Failed(e) => {
                form.asking = None;
                form.error = Some(format!("Could not delete the to-do: {e}"));
                self.view.overlay = Overlay::TodoForm(form);
            }
        }
    }

    /// Removes the to-do `id` names, and its sub-tasks with it, as the log's remove does: by
    /// its id, read afresh from the log, so a list changed under a menu or a dialog never
    /// takes another. The list's Remove and the dialog's Delete both come here.
    pub(super) fn remove_todo(&mut self, id: &str) -> Removed {
        use cellix_review::todos as store;
        let root = self.workspace.root().to_path_buf();
        let items = store::list(&root);
        let Some(item) = items.iter().find(|item| item.id == id) else {
            self.todos.reload(&root);
            return Removed::Gone;
        };
        let number = item.number;
        let children = items
            .iter()
            .filter(|item| item.parent.as_deref() == Some(id))
            .count();
        if let Err(e) = store::remove(&root, id) {
            return Removed::Failed(e.to_string());
        }
        self.todos.reload(&root);
        Removed::Done { number, children }
    }

    /// How far its parts and its buttons are raised in their rows: the priority's segments
    /// are the last control over its buttons, as a card's are.
    pub(super) fn todo_form_lifts(&self) -> (f32, f32) {
        measures::dialog_lifts(measures::DialogLast::Control, &*self.view.measure)
    }

    /// Writes what the dialog holds: a new to-do, or the words and the description of the one
    /// it edits. Nothing is written for what didn't change.
    fn save_todo_form(&mut self, form: TodoForm) {
        let new = form.id.is_none();
        if self.store_todo_form(form).is_some() {
            self.say(if new { "To-do added" } else { "To-do saved" });
        }
    }

    /// Writes what the dialog holds and closes it, giving the to-do's id; what went wrong
    /// keeps it open, saying so, and gives none.
    fn store_todo_form(&mut self, mut form: TodoForm) -> Option<String> {
        use cellix_review::todos as store;
        let title = form.title.text().trim().to_string();
        let description = form.description.text().trim_end().to_string();
        if title.is_empty() {
            form.error = Some("Name the to-do".to_string());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        let root = self.workspace.root().to_path_buf();
        let owner = if form.owner.trim().is_empty() {
            store::YOU.to_string()
        } else {
            form.owner.trim().to_string()
        };
        let Some(id) = form.id.clone() else {
            // A new one, in a line of the log: a create that fails leaves nothing, so a
            // press again writes one and not two.
            let result = store::add_new(
                &root,
                store::New {
                    text: &title,
                    owner: &owner,
                    source: store::YOU,
                    parent: form.parent.as_deref(),
                    active: "",
                    description: &description,
                    comment: form.comment.clone(),
                    priority: form.priority,
                },
            );
            return match result {
                Ok(id) => {
                    self.view.overlay = Overlay::None;
                    self.todos.reload(&root);
                    Some(id)
                }
                Err(e) => {
                    form.error = Some(format!("Could not save the to-do: {e}"));
                    self.view.overlay = Overlay::TodoForm(form);
                    None
                }
            };
        };
        // What the log holds now, read afresh: an agent may have renamed or removed it since
        // the list was drawn. Removed, it says so and keeps these words to copy; changed on
        // a field the person also changed, it says so before overwriting.
        let items = store::list(&root);
        let Some(item) = items.iter().find(|item| item.id == id).cloned() else {
            form.error =
                Some("That to-do was removed meanwhile. Its words are kept here to copy.".into());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        };
        let edited_title = title != form.opened_title;
        let edited_description = description != form.opened_description;
        // A change made meanwhile on a field the person also changed, unless the person has
        // already been told of exactly this value and pressed Save to keep theirs over it.
        let title_changed = edited_title && item.text != form.opened_title && item.text != title;
        let description_changed = edited_description
            && item.description != form.opened_description
            && item.description != description;
        if title_changed && form.confirmed[0].as_deref() != Some(item.text.as_str()) {
            form.error = Some(format!(
                "Its title changed meanwhile to \u{201c}{}\u{201d}. Save again to keep yours.",
                item.text
            ));
            form.confirmed[0] = Some(item.text.clone());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        if description_changed && form.confirmed[1].as_deref() != Some(item.description.as_str()) {
            form.error =
                Some("Its description changed meanwhile. Save again to keep yours.".to_string());
            form.confirmed[1] = Some(item.description.clone());
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        let mut result = Ok(());
        if edited_title {
            result = store::edit(&root, &id, &title);
        }
        if result.is_ok() && edited_description {
            result = store::describe(&root, &id, &description);
        }
        // Its priority, when the person picked another: one picked elsewhere meanwhile stays
        // unless this dialog changed it too, as its words do.
        if result.is_ok() && form.priority != form.opened_priority {
            result = store::prioritize(&root, &id, form.priority);
        }
        // Its owner, where it differs from the log's: the person picked another.
        let logged = if item.owner.trim().is_empty() {
            store::YOU
        } else {
            item.owner.trim()
        };
        if result.is_ok() && owner != logged {
            result = store::own(&root, &id, &owner);
        }
        if let Err(e) = result {
            form.error = Some(format!("Could not save the to-do: {e}"));
            self.view.overlay = Overlay::TodoForm(form);
            return None;
        }
        self.view.overlay = Overlay::None;
        self.todos.reload(&root);
        Some(id)
    }

    /// What the dialog's keys do: typing in the boxes, Tab through the title, the description,
    /// its toolbar, the priority and each of the foot's buttons, Ctrl+B, I and K for the marks
    /// as on a page, the arrows along the toolbar and Enter or Space to use a tool, Enter from
    /// the title to the description, Enter or Space on a button to press it, Ctrl+Enter to
    /// save, and Esc to leave it as it was. While the foot asks whether to delete, the keys
    /// answer it: Tab and the arrows go between its two buttons, and Esc keeps the to-do.
    pub(super) fn todo_form_key(&mut self, mut form: TodoForm, key: KeyEvent) {
        if form.asking.is_some() {
            let pressing = matches!(key.key, Key::Enter | Key::Char(' '));
            match key.key {
                Key::Esc => {
                    self.todo_form_press(form, Foot::Keep);
                    return;
                }
                Key::Tab | Key::BackTab | Key::Left | Key::Right => {
                    form.button = 1 - form.button.min(1)
                }
                Key::Home => form.button = 0,
                Key::End => form.button = 1,
                _ if pressing && !key.mods.ctrl && !key.mods.alt => {
                    let foot = if form.button == 0 {
                        Foot::Remove
                    } else {
                        Foot::Keep
                    };
                    self.todo_form_press(form, foot);
                    return;
                }
                _ => {}
            }
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        if key.key == Key::Esc && !key.mods.ctrl {
            self.view.overlay = Overlay::None;
            return;
        }
        if matches!(key.key, Key::Tab | Key::BackTab) {
            // The fields, then each of the foot's buttons, as a dialog's controls go.
            let foot = self.todo_form_foot(&form).len();
            let mut stops: Vec<(u8, usize)> = FIELDS.iter().map(|field| (*field, 0)).collect();
            stops.extend((0..foot).map(|button| (FOOT, button)));
            let at = stops
                .iter()
                .position(|(field, button)| {
                    *field == form.field && (*field != FOOT || *button == usize::from(form.button))
                })
                .unwrap_or(0);
            let back = key.key == Key::BackTab || key.mods.shift;
            let next = if back { at + stops.len() - 1 } else { at + 1 };
            let (field, button) = stops[next % stops.len()];
            (form.field, form.button) = (field, button as u8);
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        if form.field == FOOT && !key.mods.ctrl && !key.mods.alt {
            // Along the buttons by the arrows, and Enter or Space presses the one it's on.
            let foot = self.todo_form_foot(&form);
            let last = foot.len().saturating_sub(1);
            let at = usize::from(form.button).min(last);
            match key.key {
                Key::Left => form.button = at.saturating_sub(1) as u8,
                Key::Right => form.button = (at + 1).min(last) as u8,
                Key::Home => form.button = 0,
                Key::End => form.button = last as u8,
                Key::Enter | Key::Char(' ') => {
                    if let Some(button) = foot.get(at) {
                        let pressed = button.foot;
                        self.todo_form_press(form, pressed);
                        return;
                    }
                }
                _ => {}
            }
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        if form.field == PRIORITY {
            // The segments by the arrows, as a segmented control's are; Home and End go to
            // either end.
            let at = Priority::ALL
                .iter()
                .position(|p| *p == form.priority)
                .unwrap_or(0);
            let last = Priority::ALL.len() - 1;
            let to = match key.key {
                Key::Left | Key::Up => Some(at.saturating_sub(1)),
                Key::Right | Key::Down => Some((at + 1).min(last)),
                Key::Home => Some(0),
                Key::End => Some(last),
                _ => None,
            };
            if let Some(to) = to {
                form.priority = Priority::ALL[to];
            }
            if key.key == Key::Enter && !key.mods.ctrl && !key.mods.alt {
                self.view.overlay = Overlay::TodoForm(form);
                return;
            }
        }
        if key.key == Key::Enter && (key.mods.ctrl || key.mods.alt) {
            self.save_todo_form(form);
            return;
        }
        if form.field == TOOLBAR {
            // Along the bar as along a toolbar: the arrows, Home and End, and Enter or Space
            // to use the tool the keyboard is on; Down goes back into the words.
            let placed = toolbar::layout(self.todo_form_toolbar(&form), Bar::Description);
            let last = placed.len().saturating_sub(1);
            let at = form.tool.min(last);
            match key.key {
                Key::Left => form.tool = at.saturating_sub(1),
                Key::Right => form.tool = (at + 1).min(last),
                Key::Home => form.tool = 0,
                Key::End => form.tool = last,
                Key::Down => form.field = DESCRIPTION,
                Key::Enter | Key::Char(' ') => {
                    if let Some(button) = placed.get(at) {
                        let tool = button.tool;
                        self.todo_form_tool(form, tool);
                        return;
                    }
                }
                _ => {}
            }
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        if key.key == Key::Enter && form.field == 0 {
            form.field = 1;
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        if key.mods.ctrl && form.field == 1 {
            let format = match key.key {
                Key::Char('b' | 'B') => Some(Format::Bold),
                Key::Char('i' | 'I') => Some(Format::Italic),
                Key::Char('k' | 'K') => Some(Format::Code),
                _ => None,
            };
            if let Some(format) = format {
                form.description.format(format);
                self.view.overlay = Overlay::TodoForm(form);
                return;
            }
        }
        if form.field == 0 && matches!(key.key, Key::Up | Key::Down) {
            form.field = 1;
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        let command = self.workflow.keys.command(key);
        let field = match form.field {
            TITLE => &mut form.title,
            DESCRIPTION => &mut form.description,
            _ => {
                self.view.overlay = Overlay::TodoForm(form);
                return;
            }
        };
        field.key_as(key, command);
        self.view.overlay = Overlay::TodoForm(form);
    }

    /// A press in the dialog: a box takes the caret where it lands, a mark writes its mark,
    /// and the buttons save or leave. A press elsewhere leaves the dialog as it is, so a slip
    /// doesn't lose what was written.
    pub(super) fn todo_form_click(&mut self, mut form: TodoForm, mouse: MouseEvent) {
        let (fine_x, fine_y) = mouse.at();
        let (lift, raise) = self.todo_form_lifts();
        let (x, y) = (fine_x as u16, (fine_y + lift) as u16);
        let area = self.todo_form_area(&form);
        let buttons_y = area.y + self.todo_form_button_row(&form);
        for button in self.todo_form_foot(&form) {
            let width = button.cells.chars().count() as u16;
            if on_large_button((button.x, buttons_y), width, (fine_x, fine_y + raise)) {
                self.todo_form_press(form, button.foot);
                return;
            }
        }
        // A press on the foot's question itself leaves it asking; one anywhere else in the
        // dialog puts the foot back, as Keep it does, and does what it does.
        if form.asking.is_some() {
            if (fine_y + raise) as u16 == buttons_y {
                self.view.overlay = Overlay::TodoForm(form);
                return;
            }
            form.asking = None;
            if form.field == FOOT {
                form.button = 0;
            }
        }
        let title = self.todo_form_title(&form);
        if title.contains(x, y) {
            form.field = 0;
            let shown = Input::of(&form.title, "", true, self.view.theme.popup);
            let at = crate::palette::input_press(title, &shown, fine_x, &*self.view.measure);
            form.title.set_caret(at);
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        // The toolbar along the box's top: a press on a tool uses it, and one between them
        // only takes the keyboard to the words.
        let row = self.todo_form_toolbar(&form);
        if row.contains(x, y) {
            match toolbar::hit(row, x, Bar::Description) {
                Some(button) => self.todo_form_tool(form, button.tool),
                None => {
                    form.field = DESCRIPTION;
                    self.view.overlay = Overlay::TodoForm(form);
                }
            }
            return;
        }
        let text = self.todo_form_text(&form);
        if self.todo_form_description(&form).contains(x, y) {
            form.field = DESCRIPTION;
            if text.contains(x, y)
                && let Some(at) = self.description_place(&form, text, (fine_x, y))
            {
                form.description.set_caret(at);
            }
            self.view.overlay = Overlay::TodoForm(form);
            return;
        }
        let owner = self.todo_form_owner(&form);
        if owner.contains(x, y) {
            let items = self.owner_items();
            self.view.todo_under = Some(form);
            self.show_menu((owner.x, owner.y + 1), items);
            return;
        }
        for (rect, priority) in self.todo_form_priorities(&form) {
            if rect.contains(x, y) {
                form.field = PRIORITY;
                form.priority = priority;
                self.view.overlay = Overlay::TodoForm(form);
                return;
            }
        }
        self.view.overlay = Overlay::TodoForm(form);
    }

    /// The byte of the description a press at `(x, y)` on its box stands at: measured along
    /// the row pressed, in what's scrolled into view.
    fn description_place(
        &self,
        form: &TodoForm,
        box_rect: Rect,
        (x, y): (f32, u16),
    ) -> Option<usize> {
        let (rows, _, top) = self.description_rows(form, box_rect, &*self.view.measure);
        let y = y.max(box_rect.y);
        let (start, end) = *rows.get((y - box_rect.y) as usize + top)?;
        let slice = &form.description.text()[start..end];
        let mut edge = f32::from(box_rect.x + 1);
        let mut letters = 0;
        for advance in self.view.measure.advances(slice, Font::default()).iter() {
            if x < edge + advance / 2.0 {
                break;
            }
            edge += advance;
            letters += 1;
        }
        let at = slice
            .char_indices()
            .nth(letters)
            .map_or(slice.len(), |(at, _)| at);
        Some(start + at)
    }

    /// The description as it wraps in its box, the row the caret is on, and how many rows are
    /// out of sight over it, as scrolled.
    fn description_rows(
        &self,
        form: &TodoForm,
        box_rect: Rect,
        measure: &dyn Measure,
    ) -> (Vec<(usize, usize)>, usize, usize) {
        let inner = box_rect.w.saturating_sub(2).max(1) as f32;
        let rows = crate::threads::wrap_spans(form.description.text(), inner, measure);
        let caret = form.description.caret();
        let on = rows
            .iter()
            .rposition(|(start, _)| *start <= caret)
            .unwrap_or(0);
        let most = rows.len().saturating_sub(DESCRIPTION_ROWS as usize);
        (rows, on, form.description_top.min(most))
    }

    /// Brings the caret's row into the description's view when the caret or the words have
    /// moved since it last looked: the least scroll that shows it, so a press on a row in
    /// view never moves the rows under the pointer.
    pub(super) fn follow_todo_description(&self, form: &mut TodoForm) {
        let now = (form.description.caret(), form.description.text().len());
        if now == form.description_seen {
            return;
        }
        form.description_seen = now;
        let text = self.todo_form_text(form);
        let (_, on, top) = self.description_rows(form, text, &*self.view.measure);
        let shown = DESCRIPTION_ROWS as usize;
        form.description_top = if on < top {
            on
        } else if on >= top + shown {
            on + 1 - shown
        } else {
            top
        };
    }

    /// The wheel over the description's box scrolls its rows as far as it moves a page, and
    /// leaves the caret where it is. True when the pointer was over the box.
    pub(super) fn todo_form_wheel(&mut self, mouse: MouseEvent) -> bool {
        let Overlay::TodoForm(form) = &self.view.overlay else {
            return false;
        };
        let (fine_x, fine_y) = mouse.at();
        let (lift, _) = self.todo_form_lifts();
        let (x, y) = (fine_x as u16, (fine_y + lift) as u16);
        if !self.todo_form_description(form).contains(x, y) {
            return false;
        }
        let text = self.todo_form_text(form);
        let (rows, _, top) = self.description_rows(form, text, &*self.view.measure);
        let most = rows.len().saturating_sub(DESCRIPTION_ROWS as usize);
        let down = match mouse.kind {
            MouseKind::ScrollUp => false,
            MouseKind::ScrollDown => true,
            _ => return false,
        };
        // A page's step: a line an event in a trackpad's flood, gathering speed while a
        // wheel keeps turning. A row a notch whatever the pace, it crawled where a page ran.
        // Never more than the box shows less a row, so a row of what was in view stays in
        // it: a page's fastest step, six, is more than the box's five rows.
        let step = self.wheel_step(down).min(DESCRIPTION_STEP);
        let top = if down {
            (top + step).min(most)
        } else {
            top.saturating_sub(step)
        };
        if let Overlay::TodoForm(form) = &mut self.view.overlay {
            form.description_top = top;
        }
        true
    }

    pub(super) fn draw_todo_form(&self, grid: &mut Grid, form: &TodoForm) {
        let theme = &self.view.theme;
        let area = self.todo_form_area(form);
        // Only a focused field in the dialog may put a caret on this grid.
        grid.cursor = None;
        grid.caret = None;
        popup(grid, area, theme);
        let (lift, raise) = self.todo_form_lifts();
        let words = grid.painted_so_far();
        let base = Style {
            fg: theme.text.fg,
            bg: theme.popup,
            ..theme.bar
        };
        let strong = Style {
            bold: true,
            fg: theme.heading,
            ..base
        };
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        let (left, right) = (area.x + 2, area.right().saturating_sub(2));
        let title = if form.id.is_some() {
            "To-do"
        } else {
            "New To-do"
        };
        grid.label(left, area.y + 1, title, strong, right);
        if form.id.is_some() {
            let id = form
                .number
                .map(crate::todos::number_label)
                .unwrap_or_default();
            let owner = if form.owner.is_empty() || form.owner == cellix_review::todos::YOU {
                "you"
            } else {
                &form.owner
            };
            // When it was made, from the log, for reading only: the person asked to see it.
            let said = match form.created {
                Some(at) => format!(
                    "{owner} · {id} · created {}",
                    crate::agent_task::date_time(at)
                ),
                None => format!("{owner} · {id}"),
            };
            grid.label_right_at(
                right as f32,
                right,
                area.y + 1,
                &said,
                Style {
                    fg: theme.gutter.fg,
                    ..base
                },
                90,
            );
        }
        grid.label(left, area.y + 2, "Title", dim, right);
        let title_box = self.todo_form_title(form);
        let field = Input::of(
            &form.title,
            "What needs doing",
            form.field == 0,
            theme.popup,
        );
        crate::palette::input(grid, title_box, &field, &*self.view.measure, theme);
        grid.label(left, area.y + 4, "Description", dim, right);
        let (px, py) = self.view.pointer;
        let hover = self.view.hover.map(|_| (px as u16, (py + lift) as u16));
        self.draw_description(grid, form, hover);
        self.draw_priorities(grid, form, hover, base);
        self.draw_owner(grid, form, dim, base);
        if let Some(error) = &form.error {
            let style = Style {
                fg: theme.error,
                ..base
            };
            let row = self.todo_form_owner_row() + 1;
            grid.label(left, area.y + row, error, style, right);
        }
        grid.lift_since(words, lift);
        if let Some(own) = grid.caret.as_mut() {
            own.y -= cellix_render::units(lift);
        }
        let buttons = grid.painted_so_far();
        let y = area.y + self.todo_form_button_row(form);
        let foot = self.todo_form_foot(form);
        if form.asking.is_some() {
            let end = foot.first().map_or(right, |button| button.x);
            self.draw_todo_question(grid, form, (left, end, y), base);
        }
        for (index, button) in foot.iter().enumerate() {
            let focused = form.field == FOOT && usize::from(form.button) == index;
            self.draw_foot_button(grid, button, y, (focused, raise), base);
        }
        grid.lift_since(buttons, raise);
    }

    /// The Owner: its label over a box that says who, with a chevron for the menu it opens,
    /// and what it means beside it where there's room.
    fn draw_owner(&self, grid: &mut Grid, form: &TodoForm, dim: Style, base: Style) {
        let theme = &self.view.theme;
        let area = self.todo_form_area(form);
        let (left, right) = (area.x + 2, area.right().saturating_sub(2));
        let field = self.todo_form_owner(form);
        grid.label(left, field.y.saturating_sub(1), "Owner", dim, right);
        let owner = if form.owner.trim().is_empty() {
            cellix_review::todos::YOU
        } else {
            form.owner.trim()
        };
        let text = crate::field::TextBox::new(owner);
        let shown = Input::of(&text, "", false, theme.popup);
        crate::palette::input(grid, field, &shown, &*self.view.measure, theme);
        let chevron = field.right().saturating_sub(2);
        let style = Style {
            fg: theme.popup_dim,
            bg: theme.input,
            ..base
        };
        grid.small_glyph(
            f32::from(chevron),
            field.y,
            Icon::ChevronDown,
            theme.popup_dim,
            "▾",
            style,
        );
        let hint_at = field.right() + 2;
        let font = Font {
            size: 90,
            ..Font::default()
        };
        let wide = if self.view.measure.in_cells() {
            OWNER_HINT.chars().count() as f32
        } else {
            self.view.measure.width(OWNER_HINT, font)
        };
        if f32::from(hint_at) + wide <= f32::from(right) {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..base
            };
            grid.label_at(
                f32::from(hint_at),
                hint_at,
                field.y,
                OWNER_HINT,
                quiet,
                right,
                90,
            );
        }
    }

    /// One of the foot's buttons: the primary filled in the blue, Cancel and Keep it quiet,
    /// Delete's words in red with no chip until pointed at, and the question's Delete ringed
    /// in red. The one with the keyboard has the focus ring round it, or is underlined where
    /// there are only cells.
    fn draw_foot_button(
        &self,
        grid: &mut Grid,
        button: &FootButton,
        y: u16,
        (focused, raise): (bool, f32),
        base: Style,
    ) {
        let theme = &self.view.theme;
        let cells_only = self.view.measure.in_cells();
        let x = button.x;
        let width = button.cells.chars().count() as u16;
        let hovered = self.over_raised_button((x, y), width, raise);
        let quiet = theme.quiet_button(theme.popup);
        let red = theme.error;
        match button.foot {
            Foot::Delete => {
                let ink = self.delete_ink(&button.label, button.mark);
                // A quiet chip when pointed at or focused, so the focused one reads as a quiet
                // button with the keyboard, not as the question's outlined Delete.
                if (hovered || focused) && !cells_only {
                    let chip = Bounds::cells(
                        f32::from(x) - GHOST_AIR,
                        y as f32 + 0.06,
                        ink + 2.0 * GHOST_AIR,
                        0.88,
                    );
                    grid.panel(chip, 22, Some(quiet), None);
                }
                let style = Style {
                    fg: red,
                    bg: theme.popup,
                    underline: focused && cells_only,
                    painted: true,
                    ..base
                };
                let shown = if cells_only {
                    button.label.as_str()
                } else {
                    button.cells.as_str()
                };
                grid.put_str(x, y, shown, style, x + width);
                if !cells_only {
                    let mut words = f32::from(x);
                    if button.mark {
                        self.trash_mark(grid, words, y, red);
                        words += self.trash_columns() + TRASH_AIR;
                    }
                    let wide = self.view.measure.width(&button.label, button_font());
                    grid.button_words(words + wide / 2.0, y, &button.label, red);
                }
                if focused && !cells_only {
                    let ring = Bounds::cells(
                        f32::from(x) - GHOST_RING,
                        f32::from(y),
                        ink + 2.0 * GHOST_RING,
                        1.0,
                    );
                    grid.panel(ring, 26, None, Some(theme.focus));
                }
                return;
            }
            Foot::Remove => {
                let fill = if hovered {
                    theme.quiet_button(theme.popup)
                } else {
                    theme.popup
                };
                let style = Style {
                    fg: red,
                    bg: fill,
                    underline: focused && cells_only,
                    ..base
                };
                grid.large_button(x, y, &button.cells, &button.label, fill, style);
                // Its edge toward the red, over its chip.
                let edge = Bounds::cells(f32::from(x), y as f32 + 0.06, f32::from(width), 0.88);
                let line = crate::theme::mix(theme.popup, red, DANGER_EDGE);
                grid.panel(edge, 22, None, Some(line));
            }
            Foot::Give => {
                let (_, icon) = self.form_give();
                let (_, arrow) =
                    crate::give::widths(&button.label, icon.is_some(), &*self.view.measure);
                let on_arrow = self.over_raised_button((x + width, y), arrow, raise);
                crate::give::draw(
                    grid,
                    (x, y),
                    &crate::give::Look {
                        label: &button.label,
                        icon,
                        primary: true,
                        ground: theme.popup,
                        large: true,
                    },
                    (hovered, on_arrow),
                    (theme, &*self.view.measure),
                );
            }
            // Drawn with Give's words, as one button.
            Foot::GiveMenu => {}
            Foot::Save | Foot::Cancel | Foot::Keep => {
                // Quiet: Give is the dialog's one filled button.
                let on = false;
                let fill = match (on, hovered) {
                    (true, _) => theme.button,
                    (false, true) => theme.quiet_button(quiet),
                    (false, false) => quiet,
                };
                let style = Style {
                    fg: if on { theme.button_text } else { theme.text.fg },
                    bg: fill,
                    underline: focused && cells_only,
                    ..base
                };
                grid.large_button(x, y, &button.cells, &button.label, fill, style);
            }
        }
        if focused && !cells_only {
            let ring = Bounds::cells(
                f32::from(x) - 0.3,
                f32::from(y),
                f32::from(width) + 0.6,
                1.0,
            );
            grid.panel(ring, 26, None, Some(theme.focus));
        }
    }

    /// The foot's question, from the fields' edge to `end`, where its buttons start: the red
    /// trash mark, then what goes and who loses it, as long as the room holds.
    fn draw_todo_question(
        &self,
        grid: &mut Grid,
        form: &TodoForm,
        (left, end, y): (u16, u16, u16),
        base: Style,
    ) {
        let theme = &self.view.theme;
        let limit = end.saturating_sub(BUTTON_GAP);
        let mut x = f32::from(left);
        if !self.view.measure.in_cells() {
            self.trash_mark(grid, x, y, theme.error);
            x += self.trash_columns() + TRASH_AIR;
        }
        let room = f32::from(limit) - x;
        let question = self.todo_form_question(form, room);
        let style = Style {
            fg: theme.text.fg,
            ..base
        };
        let from = grid.painted_so_far();
        let cell = (x.ceil() as u16).min(limit);
        grid.label_at(x, cell, y, &question, style, limit, measures::BUTTON_TEXT);
        grid.centre_span_since(from);
    }

    /// The trash mark, its left edge at `x`, in the middle of row `y`.
    fn trash_mark(&self, grid: &mut Grid, x: f32, y: u16, color: Rgb) {
        let top = y as f32 + (1.0 - TRASH_MARK) / 2.0;
        grid.paint.push(Paint::Icon {
            bounds: Bounds::cells(x, top, self.trash_columns(), TRASH_MARK),
            icon: Icon::Trash,
            color,
        });
    }

    /// The priority's row: its label, and a segmented pick of none to urgent, each segment
    /// its mark and its word, the one picked filled as a pick is, ringed while the keyboard
    /// is on it.
    fn draw_priorities(
        &self,
        grid: &mut Grid,
        form: &TodoForm,
        hover: Option<(u16, u16)>,
        base: Style,
    ) {
        let theme = &self.view.theme;
        let measure = &*self.view.measure;
        let area = self.todo_form_area(form);
        let (left, right) = (area.x + 2, area.right().saturating_sub(2));
        let y = area.y + self.todo_form_priority_row();
        let dim = Style {
            fg: theme.popup_dim,
            ..base
        };
        // Over the segments, as the title's and the description's labels stand over their
        // boxes.
        let label = area.y + self.todo_form_priority_label_row();
        grid.label(left, label, PRIORITY_LABEL, dim, right);
        let segments = self.todo_form_priorities(form);
        let (Some(first), Some(last)) = (segments.first(), segments.last()) else {
            return;
        };
        // The track the segments stand in, quiet, as one control.
        let track = Bounds::cells(
            f32::from(first.0.x),
            y as f32 + SEGMENT_TOP,
            f32::from(last.0.right() - first.0.x),
            1.0 - 2.0 * SEGMENT_TOP,
        );
        let track_fill = theme.quiet_button(theme.popup);
        grid.panel(track, 14, Some(track_fill), None);
        let at = segments.iter().position(|(_, p)| *p == form.priority);
        for (index, (rect, priority)) in segments.iter().copied().enumerate() {
            let picked = priority == form.priority;
            let over = hover.is_some_and(|h| rect.contains(h.0, h.1));
            // The one picked is a raised chip on the track, the dialog's own ground with an
            // edge, as a toggle's is: a pick's tint on the track was 1.05 to 1 in the light
            // theme (the ui-expert, 29 November).
            let fill = if picked {
                theme.popup
            } else if over {
                theme.quiet_button(track_fill)
            } else {
                track_fill
            };
            // A line between two segments neither of which is picked, so they read as parts.
            let beside = at.is_some_and(|at| at == index || at + 1 == index);
            if index > 0 && !beside {
                let x = f32::from(rect.x);
                let line = Bounds::cells(x, y as f32 + 0.3, 0.0, 0.4);
                grid.hairline(line, theme.border);
            }
            if picked || over {
                let edge = if form.field == PRIORITY {
                    theme.focus
                } else {
                    theme.popup_border
                };
                let ring = picked.then_some(edge);
                let chip = Bounds::cells(
                    f32::from(rect.x) + 0.1,
                    y as f32 + SEGMENT_TOP + 0.04,
                    f32::from(rect.w) - 0.2,
                    1.0 - 2.0 * SEGMENT_TOP - 0.08,
                );
                grid.panel(chip, 12, Some(fill), ring);
            }
            // On cells the one picked takes a pick's ground, which is all a cell can say.
            let style = Style {
                fg: if picked || over {
                    theme.text.fg
                } else {
                    theme.tab.fg
                },
                bg: if picked { theme.pick } else { fill },
                ..base
            };
            let blank = " ".repeat(rect.w as usize);
            grid.put_str(rect.x, y, &blank, style, rect.right());
            // Its mark and word centred in it.
            let mark = if priority.is_none() { 0 } else { 2 };
            let content = priority.label().chars().count() as u16 + mark;
            let mut x = rect.x + rect.w.saturating_sub(content) / 2;
            if !priority.is_none() {
                let place = (f32::from(x), x, y);
                crate::todos::priority_mark(grid, place, priority, (theme, measure), style);
                x += 2;
            }
            grid.label_at(
                f32::from(x),
                x,
                y,
                priority.label(),
                style,
                rect.right(),
                90,
            );
        }
    }

    /// The description's box: its outline, the page's toolbar along its top, the rows that
    /// show under it, what's selected on them, and the caret.
    fn draw_description(&self, grid: &mut Grid, form: &TodoForm, hover: Option<(u16, u16)>) {
        let (theme, measure) = (&self.view.theme, &*self.view.measure);
        let frame = self.todo_form_description(form);
        let focused = matches!(form.field, DESCRIPTION | TOOLBAR);
        let edge = if focused {
            theme.focus
        } else {
            theme.field_line()
        };
        // On the same outline a one-line field draws (`Grid::field`): its border sits
        // 0.15 columns in and `FIELD_AIR` down, so the two boxes' edges line up and the
        // label over this one keeps its air.
        let outline = Bounds::inset(frame, 0.15, cellix_render::FIELD_AIR);
        grid.panel(outline, 22, Some(theme.text.bg), Some(edge));
        let writing = Style {
            bg: theme.text.bg,
            ..theme.text
        };
        if measure.in_cells() {
            grid.fill(frame, writing);
        }
        // The bar, on the box's own ground: the caret's paragraph and the marks round it lit
        // as on a page, and the tool the keyboard is on ringed.
        let bar = self.todo_form_toolbar(form);
        let placed = toolbar::layout(bar, Bar::Description);
        let focus = (form.field == TOOLBAR)
            .then(|| placed.get(form.tool.min(placed.len().saturating_sub(1))))
            .flatten()
            .map(|button| button.tool);
        // What's lit says where the caret is, so only while the box or its bar has the
        // keyboard: lit beside a caret in the title, it read as a state of the title's.
        let (paragraph, mut active) = form.description.caret_formats();
        if !focused {
            active.clear();
        }
        let state = (paragraph, active.as_slice(), false);
        let look = (theme, writing);
        // Lowered in its row, its icons clear of the box's top border by the 8 px every line
        // keeps: in the row's middle their ink stood 4 px under it. The words under it start
        // well into their row, so there's room.
        let from = grid.painted_so_far();
        toolbar::draw_on(grid, bar, state, Bar::Description, (hover, focus), look);
        grid.lift_since(from, -TOOLBAR_DROP);
        let frame = self.todo_form_text(form);
        let (rows, on, top) = self.description_rows(form, frame, measure);
        let visible = rows.iter().skip(top).take(DESCRIPTION_ROWS as usize);
        let selected = form.description.selection().filter(|_| focused);
        let text = form.description.text();
        if text.is_empty() {
            let quiet = Style {
                fg: theme.gutter.fg,
                ..writing
            };
            grid.label(
                frame.x + 1,
                frame.y,
                "What it's about, as Markdown",
                quiet,
                frame.right(),
            );
        }
        for (offset, (start, end)) in visible.enumerate() {
            let row = &text[*start..*end];
            let y = frame.y + offset as u16;
            let on_row = selected
                .map(|(a, b)| (a.clamp(*start, *end) - start, b.clamp(*start, *end) - start));
            let mark = |grid: &mut Grid, drawn| {
                if let Some(range) = on_row {
                    let place = (f32::from(frame.x + 1), frame.x + 1, y);
                    let size = (100, frame.right(), crate::palette::ROWS_SELECTION_INSET);
                    let pair = (measure, theme);
                    crate::palette::box_selection(
                        grid, place, row, range, size, writing.bg, pair, drawn,
                    );
                }
            };
            mark(grid, false);
            grid.label(frame.x + 1, y, row, writing, frame.right());
            mark(grid, true);
        }
        if form.field == 1 {
            let start = rows.get(on).map_or(0, |(start, _)| *start);
            let end = rows.get(on).map_or(start, |(_, end)| *end);
            let caret = form.description.caret().min(end);
            let across = measure.width(&text[start..caret], Font::default());
            let edge = f32::from(frame.x + 1) + across;
            let advances = measure.advances(&text[start..end], Font::default());
            let before = text[start..caret].chars().count();
            let selected = form.description.selection().is_some();
            let x = match crate::palette::caret_nudge_in(
                &text[start..end],
                &advances,
                before,
                selected,
            ) {
                Some(nudge) if !measure.in_cells() => (edge + nudge).max(f32::from(frame.x + 1)),
                _ => edge,
            };
            // A caret scrolled out of sight by the wheel isn't drawn on another row.
            if (top..top + DESCRIPTION_ROWS as usize).contains(&on) {
                let row = (on - top) as u16;
                grid.set_caret(x, frame.y + row, 0.62);
            }
        }
        self.draw_description_thumb(grid, frame, (rows.len(), top));
    }

    /// A thumb in the box's last column, which the words wrap short of, when there's more
    /// than the box shows: as much of its height as the rows in view are of all of them, and
    /// as far down it as they are.
    fn draw_description_thumb(&self, grid: &mut Grid, frame: Rect, (all, top): (usize, usize)) {
        let shown = f32::from(DESCRIPTION_ROWS);
        let all = all as f32;
        if all <= shown {
            return;
        }
        let theme = &self.view.theme;
        let tall = (shown * shown / all).max(1.2);
        let down = (shown - tall) * top as f32 / (all - shown);
        let top = f32::from(frame.y) + down;
        let x = frame.right().saturating_sub(1);
        if self.view.measure.in_cells() {
            let style = Style {
                fg: theme.popup_thumb(),
                bg: theme.text.bg,
                painted: true,
                ..theme.bar
            };
            let cells = top.round() as u16..(top + tall).round().max(top.round() + 1.0) as u16;
            for y in cells {
                grid.put_str(x, y, "▐", style, frame.right());
            }
            return;
        }
        let left = f32::from(x) + 0.5 - 0.25 / 2.0;
        let thumb = Bounds::cells(left, top + 0.1, 0.25, tall - 0.2);
        grid.panel(thumb, 12, Some(theme.popup_thumb()), None);
    }
}
