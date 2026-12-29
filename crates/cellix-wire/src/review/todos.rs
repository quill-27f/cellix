//! The workspace's to-dos as the list draws them (#115): an item, its state and priority, and
//! the parent's state its children give it. cellix-review keeps the log they're replayed from
//! and re-exports them; nothing here touches a disk.

use serde::{Deserialize, Serialize};

/// Longest item text kept. A pasted log can be megabytes; the start says what it's for. The
/// hook caps an agent's own words with it too.
pub const TEXT_LENGTH: usize = 2000;
/// Longest description kept: Markdown, so room for a few screens of it, and still a bound on
/// what one line of the log can hold.
pub const DESCRIPTION_LENGTH: usize = 20_000;
/// The person's own name, as `owner` and `source`.
pub const YOU: &str = "you";

/// A to-do's state.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Todo,
    Doing,
    Done,
}

impl State {
    /// The state an agent's tool name gives: Claude Code's to-dos are pending, in_progress or
    /// completed; anything else is still to do.
    pub fn from_tool(name: &str) -> Self {
        match name {
            "in_progress" | "doing" => Self::Doing,
            "completed" | "done" => Self::Done,
            _ => Self::Todo,
        }
    }

    /// The state the CLI writes: todo, doing or done.
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "todo" => Some(Self::Todo),
            "doing" => Some(Self::Doing),
            "done" => Some(Self::Done),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Todo => "todo",
            Self::Doing => "doing",
            Self::Done => "done",
        }
    }
}

/// How much a to-do matters, as Linear has it: none, the default, then low to urgent. The
/// list sorts by it within each state, highest first.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum Priority {
    #[default]
    None,
    Low,
    Medium,
    High,
    Urgent,
}

impl Priority {
    /// Every priority, from none to urgent: the dialog's segments in order.
    pub const ALL: [Priority; 5] = [
        Priority::None,
        Priority::Low,
        Priority::Medium,
        Priority::High,
        Priority::Urgent,
    ];

    /// The priority the CLI writes: none, low, medium, high or urgent.
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|priority| priority.name() == name.to_ascii_lowercase())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Urgent => "urgent",
        }
    }

    /// Its word, as the dialog and the tip say it.
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
            Self::Urgent => "Urgent",
        }
    }

    pub fn is_none(&self) -> bool {
        *self == Self::None
    }
}

/// The comment a to-do was made from, so it can open the discussion it came out of: the file
/// it's on and the comment's id in `.cellix/threads.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentLink {
    pub file: String,
    pub comment: u32,
}

/// One to-do after the log is replayed. `cellix todo list --json` prints them in this shape.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Item {
    pub id: String,
    /// Its number in the workspace, `#12`: given when it's made, from one sequence for
    /// to-dos and sub-tasks alike, never changed and never given again, a removed one's
    /// retired with it. The id stays the stable key the log and old references use.
    pub number: u64,
    /// Whether the log itself holds the number. One written by a Cellix before numbers is
    /// numbered as it's read, in the order its items were made, and the number is written
    /// back once (`keep_numbers`).
    #[serde(skip)]
    pub kept: bool,
    pub text: String,
    /// The agent's active form while doing ("Running the tests").
    pub active: String,
    /// The state the log last gave it: for a parent, its own word, which its children's
    /// state overrides in the list, its checkbox and the log's text.
    pub state: State,
    /// What the list shows: its children's state for a parent, so a reader of
    /// `list --json` sees the same as the sidebar's checkbox and `list`'s words.
    pub effective: State,
    /// The tab's name, or "you".
    pub owner: String,
    /// The merge key: "you", or an agent's session ("claude:<session>").
    pub source: String,
    /// One level only.
    pub parent: Option<String>,
    /// What it's about, as Markdown the person wrote in its dialog: empty when none.
    pub description: String,
    /// The comment it was made from, when it was made from one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<CommentLink>,
    /// How much it matters: none until someone says.
    pub priority: Priority,
    /// When it first appeared.
    pub at: u64,
}

/// Every item's shown state in one pass: `effective` for each, without looking through the
/// list for its children once per item, which a list of thousands would feel.
pub fn effective_states(items: &[Item]) -> Vec<State> {
    // Each parent's children, counted, how many are done and how many are not still to do, by
    // the parent's id. A child under way makes the parent under way too: the same rule the
    // checkbox reads, found once for the whole list.
    let mut kids: std::collections::HashMap<&str, (usize, usize, usize)> =
        std::collections::HashMap::new();
    for item in items {
        if let Some(parent) = item.parent.as_deref() {
            let entry = kids.entry(parent).or_insert((0, 0, 0));
            entry.0 += 1;
            if item.state == State::Done {
                entry.1 += 1;
            }
            if item.state != State::Todo {
                entry.2 += 1;
            }
        }
    }
    items
        .iter()
        .map(|item| match kids.get(item.id.as_str()) {
            None => item.state,
            Some((total, done, _)) if *done == *total => State::Done,
            Some((_, _, not_todo)) if *not_todo > 0 => State::Doing,
            Some(_) => State::Todo,
        })
        .collect()
}

/// A parent's state as the list shows it: its children's, while it has any.
pub fn effective(item: &Item, items: &[Item]) -> State {
    let children: Vec<&Item> = items
        .iter()
        .filter(|child| child.parent.as_deref() == Some(item.id.as_str()))
        .collect();
    if children.is_empty() {
        return item.state;
    }
    if children.iter().all(|child| child.state == State::Done) {
        State::Done
    } else if children.iter().any(|child| child.state != State::Todo) {
        State::Doing
    } else {
        State::Todo
    }
}

/// The top-level items, in the order they appeared.
pub fn top_level(items: &[Item]) -> impl Iterator<Item = &Item> {
    items.iter().filter(|item| item.parent.is_none())
}

/// The children of `parent`, in the order they appeared.
pub fn children<'a>(items: &'a [Item], parent: &'a str) -> impl Iterator<Item = &'a Item> + 'a {
    items
        .iter()
        .filter(move |item| item.parent.as_deref() == Some(parent))
}

/// A line in the sidebar. Descriptions and linked discussions are fetched
/// separately when opening a task, never as part of this subscription.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub id: String,
    pub version: u64,
    pub number: u64,
    pub text: String,
    pub active: String,
    pub state: State,
    pub owner: String,
    pub parent: Option<String>,
    pub priority: Priority,
}

/// Replace a range in the previous list in creation order. The first
/// response to a subscription, including an empty one, resets the list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Patch {
    pub reset: bool,
    pub first: u32,
    pub remove: u32,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Press {
    Watch(bool),
    Toggle { id: String, version: u64 },
    Clear(Vec<(String, u64)>),
}

/// A window can open a new task or pick an existing row. The server
/// remembers the original values and any acknowledged conflicts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Target {
    New,
    Child { id: String, version: u64 },
    Existing { id: String, version: u64 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edit {
    Open(Target),
    Save {
        serial: u64,
        title: String,
        description: String,
        priority: Priority,
        owner: Option<(u64, String)>,
    },
    Cancel {
        serial: u64,
    },
    RemoveRow {
        id: String,
        version: u64,
    },
    AskDelete {
        serial: u64,
    },
    ConfirmDelete {
        serial: u64,
        asked: u64,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Removal {
    Ask(u16),
    Gone,
    Deleted { number: u64, children: u16 },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dialog {
    pub serial: u64,
    pub detail: Option<Detail>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub id: String,
    pub number: u64,
    pub text: String,
    pub description: String,
    pub priority: Priority,
    pub owner: String,
    pub at: u64,
    pub comment: Option<CommentLink>,
}

impl From<&Item> for Detail {
    fn from(item: &Item) -> Self {
        Self {
            id: item.id.clone(),
            number: item.number,
            text: item.text.clone(),
            description: item.description.clone(),
            priority: item.priority,
            owner: item.owner.clone(),
            at: item.at,
            comment: item.comment.clone(),
        }
    }
}

/// Save and Give are different requests. An owner is a label, never
/// permission to send work. A Give names the recipient actually offered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Give {
    pub from: GiveFrom,
    pub recipient: crate::compass::Giver,
    pub default: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GiveFrom {
    Row {
        id: String,
        version: u64,
    },
    Dialog {
        serial: u64,
        fields: Fields,
    },
    Comment {
        id: u32,
        revision: u64,
        fields: Fields,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fields {
    pub title: String,
    pub description: String,
    pub priority: Priority,
    pub owner: Option<(u64, String)>,
}

impl Give {
    pub fn offered_by(&self, list: &crate::compass::Givers) -> bool {
        if self.default {
            list.default.as_ref() == Some(&self.recipient)
        } else {
            list.groups
                .iter()
                .flat_map(|(_, rows)| rows)
                .any(|g| g == &self.recipient)
        }
    }
}
