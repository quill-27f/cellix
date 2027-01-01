//! The menu at the caret of a page, shared by frames and state windows.

use crate::links::Kind;
use cellix_core::cells::{CellBlock, CellEdit, Shade};
use cellix_core::table::{Align, Edit as TableEdit};
use cellix_input::{Command, Format};

use crate::menu::{Choice, Item};
use crate::toolbar::Tool;

/// Below this width the window is laid out to be docked, as beside Claude Code's chat: the
/// panels' icons move into the pane's header, and long menus fold into submenus.
pub const DOCK_WIDTH: u16 = 80;

pub const HTML_TITLE: &str = "Make this an HTML table?";
pub const HTML_DETAIL: &str = "A Markdown table can't merge or colour cells, so Cellix will write \
    this one as HTML in the file. GitHub shows the merged cells but not the colours.";
pub const HTML_YES: &str = "Write as HTML";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    Run(Command),
    ImageWidth(u32),
    ReplaceImage,
    RemoveImage,
    AddCodeCell,
    Table(TableEdit),
    Cells(CellEdit),
    Tool(Tool),
}

/// What the spell check found at a place on a page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flagged {
    pub word: String,
    pub spelling: bool,
    pub fixes: Vec<String>,
}

/// The rows that come first where the spell check found something: what it could be instead,
/// and for a word spelled wrong the dictionary.
pub fn spelling<A: Choice>(found: &Flagged, fix: impl Fn(usize) -> A, learn: A) -> Vec<Item<A>> {
    let mut items: Vec<_> = (found.fixes.iter().enumerate())
        .map(|(i, words)| {
            let shown = if words.is_empty() { "Remove" } else { words };
            Item::new(shown.to_string(), fix(i))
        })
        .collect();
    if found.spelling {
        items.push(Item::new("Add to Dictionary", learn).after_rule());
    }
    items
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    pub selected: bool,
    pub notebook: bool,
    pub change: bool,
    pub image: bool,
    pub table: bool,
    pub block: Option<CellBlock>,
    pub data: bool,
    pub latex: bool,
}

/// The two rows that come first when the page names a file, an address or a paper's key.
pub fn link<A: Choice>(kind: Kind, open: A, copy: A) -> Vec<Item<A>> {
    let (go, take) = match kind {
        Kind::File => ("Open File", "Copy Path"),
        Kind::Web => ("Open Link", "Copy Link"),
        Kind::Reference => ("Go to Reference", "Copy Key"),
        Kind::Label => ("Go to Label", "Copy Key"),
    };
    vec![Item::new(go, open), Item::new(take, copy)]
}

pub fn before<A: Choice>(mut link: Vec<Item<A>>, mut rest: Vec<Item<A>>) -> Vec<Item<A>> {
    if let Some(first) = rest.first_mut() {
        first.rule = true;
    }
    link.append(&mut rest);
    link
}

pub fn items<A: Choice>(about: About, docked: bool, pick: impl Fn(Pick) -> A) -> Vec<Item<A>> {
    let item = |name: &'static str, action| Item::new(name, pick(action));
    let run = |name, command| item(name, Pick::Run(command));
    let selected = about.selected;
    let mut items = Vec::new();
    let edit = [
        run("Cut", Command::Cut).after_rule().when(selected),
        run("Copy", Command::Copy).when(selected),
        run("Paste", Command::Paste),
    ];
    let agent = [
        run("Add Comment", Command::AddComment).after_rule(),
        run("Send Selection to Agent", Command::MentionSelection).when(selected),
    ];
    if about.change {
        items.extend([
            run("Accept Change", Command::AcceptChange),
            run("Reject Change", Command::RejectChange),
            run("Accept All Changes", Command::AcceptAllChanges).after_rule(),
            run("Reject All Changes", Command::RejectAllChanges),
        ]);
        items.extend(agent);
        return items;
    }
    if about.image {
        let size = |name, percent| item(name, Pick::ImageWidth(percent));
        items.extend([
            size("Small", 25),
            size("Medium", 50),
            size("Large", 75),
            size("Full Width", 100),
            item("Replace Image…", Pick::ReplaceImage).after_rule(),
            item("Delete Image", Pick::RemoveImage),
        ]);
        items.extend(agent);
        return items;
    }
    if about.notebook {
        items.extend([
            run("Run Cell", Command::RunCell),
            run("Run All Cells", Command::RunAllCells),
            run("Interrupt Kernel", Command::InterruptKernel),
            run("Restart Kernel", Command::RestartKernel),
            run("Clear All Outputs", Command::ClearOutputs),
            item("Add Code Cell", Pick::AddCodeCell).after_rule(),
        ]);
    }
    items.push(run("Show Source", Command::MarkdownPreview));
    items.extend(edit);
    let format = |name, format| run(name, Command::Format(format));

    if about.data {
        let table = |name, edit| item(name, Pick::Table(edit));
        items.extend([
            table("Insert Row Above", TableEdit::RowAbove).after_rule(),
            table("Insert Row Below", TableEdit::RowBelow),
            table("Insert Column Left", TableEdit::ColumnLeft),
            table("Insert Column Right", TableEdit::ColumnRight),
            table("Delete Row", TableEdit::DeleteRow).after_rule(),
            table("Delete Column", TableEdit::DeleteColumn),
        ]);
        return items;
    }
    if about.table {
        let table = |name, edit| item(name, Pick::Table(edit));
        // Cells merge and take colours where a selection takes them, in a paper's
        // table or a page's, which becomes an HTML table to do it.
        let block = about.block;
        let cells = |name: &'static str, edit| item(name, Pick::Cells(edit));
        let mut colours: Vec<Item<A>> = Shade::ALL
            .iter()
            .map(|shade| cells(shade.name(), CellEdit::Shade(Some(*shade))))
            .collect();
        colours.push(cells("No Colour", CellEdit::Shade(None)).after_rule());
        items.extend([
            table("Insert Row Above", TableEdit::RowAbove).after_rule(),
            table("Insert Row Below", TableEdit::RowBelow),
            table("Insert Column Left", TableEdit::ColumnLeft),
            table("Insert Column Right", TableEdit::ColumnRight),
            cells("Merge Cells", CellEdit::Merge)
                .after_rule()
                .when(block.is_some_and(|b| b.cells > 1)),
            cells("Split Cell", CellEdit::Split).when(block.is_some_and(|b| b.merged)),
            table("Align Left", TableEdit::Align(Align::Left)).after_rule(),
            table("Align Center", TableEdit::Align(Align::Centre)),
            table("Align Right", TableEdit::Align(Align::Right)),
            Item::submenu("Cell Colour", colours).when(block.is_some()),
            table("Delete Row", TableEdit::DeleteRow).after_rule(),
            table("Delete Column", TableEdit::DeleteColumn),
            table("Delete Table", TableEdit::Delete),
        ]);
        items.extend(agent);
        return items;
    }
    // Docked, the menu would reach the whole height of the window, so formatting
    // and inserting fold into submenus, each named once.

    let insert = |name: &'static str, short: &'static str, tool| {
        item(if docked { short } else { name }, Pick::Tool(tool))
    };
    let grouped = |items: &mut Vec<Item<A>>, format: Vec<Item<A>>, inserts| {
        items.push(Item::submenu("Format", format).after_rule());
        items.push(Item::submenu("Insert", inserts));
    };
    // A paper's menu names LaTeX's own things, and builds.
    if about.latex {
        let formats = vec![
            format("Bold", Format::Bold).after_rule(),
            format("Italic", Format::Italic),
            format("Typewriter", Format::Code),
            format("Paragraph", Format::PlainText).after_rule(),
            format("Section", Format::Heading),
            format("Verbatim", Format::CodeBlock),
        ];
        let inserts = vec![
            insert("Insert Citation…", "Citation…", Tool::Cite).after_rule(),
            insert("Insert Formula…", "Formula…", Tool::Math),
            insert("Insert Table…", "Table…", Tool::Table),
            insert("Insert Figure…", "Figure…", Tool::Image),
        ];
        if docked {
            grouped(&mut items, formats, inserts);
        } else {
            items.extend(formats);
            items.extend(inserts);
        }
        items.extend([
            run("Build PDF", Command::BuildPdf).after_rule(),
            run("Show in PDF", Command::ShowInPdf),
        ]);
        items.extend(agent);
        return items;
    }
    let formats = vec![
        format("Bold", Format::Bold).after_rule(),
        format("Italic", Format::Italic),
        format("Strikethrough", Format::Strikethrough),
        format("Code", Format::Code),
        format("Plain Text", Format::PlainText).after_rule(),
        format("Heading", Format::Heading),
        format("Code Block", Format::CodeBlock),
    ];
    let inserts = vec![
        insert("Insert Table…", "Table…", Tool::Table),
        insert("Insert Formula…", "Formula…", Tool::Math),
        insert("Insert Image…", "Image…", Tool::Image),
        insert("Insert Diagram…", "Diagram…", Tool::Diagram),
    ];
    if docked {
        grouped(&mut items, formats, inserts);
    } else {
        items.extend(formats);
        items.extend(inserts);
    }
    items.extend(agent);
    items
}
